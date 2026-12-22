// SPDX-License-Identifier: AGPL-3.0-or-later
//! Ownership, sealing, and integrity checks for private proof trees.

use std::{
    env,
    ffi::OsStr,
    fs::{self, File, Permissions},
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::Path,
};

use ix_trace_rs::implements;
use rustix::{
    fs::{fstat, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags},
    io::Errno,
};
use tempfile::{Builder, TempDir};

use crate::{SnapshotCode, SnapshotError};

const MAX_DEPTH: usize = 64;
const MAX_ENTRIES: usize = 16_384;
pub(crate) const MAX_BYTES: u64 = 128 * 1024 * 1024;

/// Owns a temporary staging directory, including cleanup after sealing it.
#[derive(Debug)]
pub struct PrivateTree(TempDir);

impl PrivateTree {
    /// Create an empty staging tree accessible to the current user.
    pub fn create() -> Result<Self, SnapshotError> {
        Self::create_in(&env::temp_dir())
    }

    pub(crate) fn create_in(parent: &Path) -> Result<Self, SnapshotError> {
        Builder::new()
            .prefix("cg-proof-")
            .permissions(Permissions::from_mode(0o700))
            .disable_cleanup(true)
            .tempdir_in(parent)
            .map(Self)
            .map_err(|error| SnapshotError::io(parent, "cannot create private staging tree", error))
    }

    /// Path of the private directory, valid until cleanup.
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    /// Remove write permission from staged regular files and directories.
    #[implements("FR-017-AC-46", "FR-017-AC-72")]
    pub fn seal(&self) -> Result<(), SnapshotError> {
        let root = self.path();
        walk(root, false, |path, entry| {
            let full = root.join(path);
            let result = match entry {
                Entry::Directory => fs::set_permissions(&full, Permissions::from_mode(0o500)),
                Entry::File(file) => file.set_permissions(Permissions::from_mode(0o400)),
            };
            result.map_err(|error| SnapshotError::io(&full, "cannot seal entry", error))
        })?;
        fs::set_permissions(root, Permissions::from_mode(0o500))
            .map_err(|error| SnapshotError::io(root, "cannot seal root", error))
    }

    /// Reopen the staged directories for deletion and run the supplied removal operation.
    pub fn cleanup_with(&self, remove: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        make_removable(self.path());
        remove(self.path())
    }

    /// Delete the staged tree early, reporting any removal failure.
    pub fn cleanup(&self) -> io::Result<()> {
        self.cleanup_with(|path| fs::remove_dir_all(path))
    }
}

impl Drop for PrivateTree {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

/// Compare the exact regular-file paths and bytes of a staged tree to the retained entries.
#[implements("FR-017-AC-48")]
pub fn verify_files(root: &Path, expected: &[(String, Vec<u8>)]) -> Result<(), SnapshotError> {
    let mut paths: std::collections::BTreeMap<_, _> = expected
        .iter()
        .map(|(path, bytes)| (OsStr::new(path), bytes))
        .collect();
    let changed = |path: &Path| {
        SnapshotError::new(
            SnapshotCode::Changed,
            path,
            "staged file set or bytes changed",
        )
    };
    if paths.len() != expected.len() {
        return Err(changed(root));
    }
    walk(root, false, |path, entry| {
        if let Entry::File(file) = entry {
            let bytes = paths
                .remove(path.as_os_str())
                .ok_or_else(|| changed(path))?;
            let mut actual = Vec::new();
            file.take(bytes.len() as u64 + 1)
                .read_to_end(&mut actual)
                .map_err(|error| SnapshotError::io(path, "cannot verify file", error))?;
            if &actual != bytes {
                return Err(changed(path));
            }
        }
        Ok(())
    })?;
    if let Some((missing, _)) = paths.first_key_value() {
        return Err(changed(Path::new(missing)));
    }
    Ok(())
}

fn make_removable(path: &Path) {
    let Ok(directory) = open(path, read_flags() | OFlags::DIRECTORY, Mode::empty()) else {
        return;
    };
    let _ = rustix::fs::fchmod(&directory, Mode::from_bits_truncate(0o700));
    if let Ok(children) = fs::read_dir(path) {
        for child in children.flatten() {
            if child.file_type().is_ok_and(|kind| kind.is_dir()) {
                make_removable(&child.path());
            }
        }
    }
}

pub(crate) enum Entry {
    Directory,
    File(File),
}

fn read_flags() -> OFlags {
    OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

pub(crate) fn walk(
    root: &Path,
    skip_outputs: bool,
    mut visit: impl FnMut(&Path, Entry) -> Result<(), SnapshotError>,
) -> Result<(), SnapshotError> {
    let directory = open(root, read_flags() | OFlags::DIRECTORY, Mode::empty())
        .map(File::from)
        .map_err(|error| SnapshotError::io(root, "cannot open tree root", error))?;
    let mut entries = 0;
    walk_directory(
        &directory,
        Path::new(""),
        0,
        skip_outputs,
        &mut entries,
        &mut visit,
    )
}

fn walk_directory(
    directory: &File,
    parent: &Path,
    depth: usize,
    skip_outputs: bool,
    entries: &mut usize,
    visit: &mut impl FnMut(&Path, Entry) -> Result<(), SnapshotError>,
) -> Result<(), SnapshotError> {
    let children = Dir::read_from(directory)
        .map_err(|error| SnapshotError::io(parent, "cannot list directory", error))?;
    for child in children {
        let child = child.map_err(|error| SnapshotError::io(parent, "cannot list entry", error))?;
        let name = child.file_name();
        match name.to_bytes() {
            b"." | b".." => continue,
            b".git" | b"target" if skip_outputs && depth == 0 => continue,
            _ => {}
        }
        let relative = parent.join(std::ffi::OsStr::from_bytes(name.to_bytes()));
        *entries += 1;
        if *entries > MAX_ENTRIES || depth >= MAX_DEPTH {
            return Err(SnapshotError::new(
                SnapshotCode::Limit,
                &relative,
                "too many entries or directory levels",
            ));
        }
        let unsafe_entry = || {
            SnapshotError::new(
                SnapshotCode::UnsafeEntry,
                &relative,
                "expected a regular file or directory",
            )
        };
        let stat = statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| SnapshotError::io(&relative, "cannot inspect entry", error))?;
        let kind = FileType::from_raw_mode(stat.st_mode);
        let flags = match kind {
            FileType::Directory => read_flags() | OFlags::DIRECTORY,
            FileType::RegularFile => read_flags(),
            _ => return Err(unsafe_entry()),
        };
        let file = openat(directory, name, flags, Mode::empty())
            .map(File::from)
            .map_err(|error| match error {
                Errno::LOOP => unsafe_entry(),
                _ => SnapshotError::io(&relative, "cannot open entry", error),
            })?;
        let stat = fstat(&file)
            .map_err(|error| SnapshotError::io(&relative, "cannot inspect opened entry", error))?;
        if FileType::from_raw_mode(stat.st_mode) != kind {
            return Err(unsafe_entry());
        }
        if kind == FileType::Directory {
            visit(&relative, Entry::Directory)?;
            walk_directory(&file, &relative, depth + 1, skip_outputs, entries, visit)?;
        } else {
            visit(&relative, Entry::File(file))?;
        }
    }
    Ok(())
}
