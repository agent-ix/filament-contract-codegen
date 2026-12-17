// SPDX-License-Identifier: AGPL-3.0-or-later
//! Private, read-only snapshots of Rust library packages (FR-017).

#![forbid(unsafe_code)]

mod manifest;
mod tree;

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use ix_trace_rs::implements;
use sha2::{Digest, Sha256};

pub use tree::{PrivateTree, verify_files};

use manifest::LibraryPackage;
use tree::{Entry, MAX_BYTES, walk};

/// The stable reason staging or checking a snapshot failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotCode {
    /// The requested Cargo manifest is missing, unavailable, or malformed.
    Manifest,
    /// The package has no usable Rust library target.
    LibraryTarget,
    /// The package needs workspace metadata or a local input outside the copy.
    ExternalInput,
    /// The tree contains a symbolic link or another unsupported entry.
    UnsafeEntry,
    /// The copy exceeds a staging bound.
    Limit,
    /// The temporary staging location lies inside the package.
    StagingInsideSource,
    /// The copy changed after staging.
    Changed,
    /// A filesystem operation failed.
    Io,
}

impl SnapshotCode {
    /// Stable machine-readable spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::LibraryTarget => "library_target",
            Self::ExternalInput => "external_input",
            Self::UnsafeEntry => "unsafe_entry",
            Self::Limit => "limit",
            Self::StagingInsideSource => "staging_inside_source",
            Self::Changed => "changed",
            Self::Io => "io",
        }
    }

    /// Every stable refusal code.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Manifest,
            Self::LibraryTarget,
            Self::ExternalInput,
            Self::UnsafeEntry,
            Self::Limit,
            Self::StagingInsideSource,
            Self::Changed,
            Self::Io,
        ]
    }

    /// Read a stable spelling if recognized.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::all()
            .iter()
            .copied()
            .find(|item| item.as_str() == code)
    }
}

/// A staging or integrity refusal with the relevant path and underlying filesystem error.
#[derive(Debug, thiserror::Error)]
#[error("{} at {}: {detail}", .code.as_str(), .path.display())]
pub struct SnapshotError {
    /// Stable machine-readable reason.
    pub code: SnapshotCode,
    /// The path associated with the failure.
    pub path: PathBuf,
    detail: &'static str,
    #[source]
    source: Option<io::Error>,
}

impl SnapshotError {
    fn new(code: SnapshotCode, path: &Path, detail: &'static str) -> Self {
        Self {
            code,
            path: path.to_owned(),
            detail,
            source: None,
        }
    }

    fn with_source(mut self, source: impl Into<io::Error>) -> Self {
        self.source = Some(source.into());
        self
    }

    fn io(path: &Path, detail: &'static str, error: impl Into<io::Error>) -> Self {
        Self::new(SnapshotCode::Io, path, detail).with_source(error)
    }
}

/// SHA-256 of the staged paths and file data.
///
/// The input starts with `filament-user-source-v1` followed by a NUL. Entries follow in raw
/// relative path byte order. Each entry contributes its eight-byte big-endian path length,
/// its path bytes and a kind byte (`0` for a directory, `1` for a regular file). A regular
/// file adds its eight-byte big-endian length and the SHA-256 digest of its exact bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotDigest([u8; 32]);

impl SnapshotDigest {
    /// SHA-256 bytes in conventional order.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// An owned, sealed copy of a user library package.
#[derive(Debug)]
pub struct UserSourceSnapshot {
    tree: PrivateTree,
    package: LibraryPackage,
    lockfile: Option<Vec<u8>>,
    digest: SnapshotDigest,
}

impl UserSourceSnapshot {
    /// Copy and seal the package selected by `Cargo.toml`, without writing into the original.
    #[implements("FR-017-AC-72", "FR-017-AC-73")]
    pub fn capture(manifest_path: &Path) -> Result<Self, SnapshotError> {
        let original = manifest::package_directory(manifest_path)?;
        let staging = env::temp_dir();
        let staging = staging.canonicalize().map_err(|error| {
            SnapshotError::io(&staging, "cannot resolve temporary directory", error)
        })?;
        if staging.starts_with(&original) {
            return Err(SnapshotError::new(
                SnapshotCode::StagingInsideSource,
                &staging,
                "temporary directory is inside the original package",
            ));
        }
        let tree = PrivateTree::create_in(&staging)?;
        copy_package(&original, tree.path())?;
        let package = manifest::read(tree.path())?;
        let lock_path = tree.path().join("Cargo.lock");
        let lockfile = match fs::read(&lock_path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(SnapshotError::io(
                    &lock_path,
                    "cannot read copied lock",
                    error,
                ));
            }
        };
        tree.seal()?;
        let digest = digest(tree.path())?;
        Ok(Self {
            tree,
            package,
            lockfile,
            digest,
        })
    }

    /// Private location of the sealed package, valid for the lifetime of this owner.
    pub fn directory(&self) -> &Path {
        self.tree.path()
    }

    /// Create private writable staging beside the snapshot for an isolated proof package.
    pub fn create_proof_tree(&self) -> Result<PrivateTree, SnapshotError> {
        let directory = self.directory();
        let parent = directory.parent().ok_or_else(|| {
            SnapshotError::new(SnapshotCode::Io, directory, "staging has no parent")
        })?;
        PrivateTree::create_in(parent)
    }

    /// Cargo package name used to declare a renamed dependency on this snapshot.
    pub fn package_name(&self) -> &str {
        &self.package.name
    }

    /// The copied manifest's Rust edition, including Cargo's 2015 default.
    pub fn edition(&self) -> &str {
        &self.package.edition
    }

    /// Original lockfile bytes, when the user supplied a lockfile.
    pub fn lockfile(&self) -> Option<&[u8]> {
        self.lockfile.as_deref()
    }

    /// The digest captured when sealing the snapshot.
    pub fn digest(&self) -> SnapshotDigest {
        self.digest
    }

    /// Refuse if the staged paths or bytes have changed since capture.
    #[implements("FR-017-AC-74")]
    pub fn verify(&self) -> Result<(), SnapshotError> {
        if digest(self.directory())? != self.digest {
            return Err(SnapshotError::new(
                SnapshotCode::Changed,
                self.directory(),
                "staged paths or bytes changed",
            ));
        }
        Ok(())
    }
}

fn copy_package(original: &Path, copy: &Path) -> Result<(), SnapshotError> {
    let mut remaining = MAX_BYTES;
    walk(original, true, |relative, entry| {
        let destination = copy.join(relative);
        let Entry::File(file) = entry else {
            return fs::create_dir(&destination).map_err(|error| {
                SnapshotError::io(&destination, "cannot create copied directory", error)
            });
        };
        let oversized =
            || SnapshotError::new(SnapshotCode::Limit, relative, "snapshot exceeds 128 MiB");
        if file
            .metadata()
            .map_err(|error| SnapshotError::io(relative, "cannot inspect file", error))?
            .len()
            > remaining
        {
            return Err(oversized());
        }
        let mut output = fs::File::create(&destination)
            .map_err(|error| SnapshotError::io(&destination, "cannot create copied file", error))?;
        let bytes = io::copy(&mut file.take(remaining + 1), &mut output)
            .map_err(|error| SnapshotError::io(relative, "cannot copy file", error))?;
        remaining = remaining.checked_sub(bytes).ok_or_else(oversized)?;
        Ok(())
    })
}

fn digest(root: &Path) -> Result<SnapshotDigest, SnapshotError> {
    let mut recorded = std::collections::BTreeMap::new();
    let mut remaining = MAX_BYTES;
    walk(root, false, |path, entry| {
        let measurement = match entry {
            Entry::Directory => None,
            Entry::File(file) => {
                let mut sha = Sha256::new();
                let bytes = io::copy(&mut file.take(remaining + 1), &mut sha)
                    .map_err(|error| SnapshotError::io(path, "cannot measure file", error))?;
                remaining = remaining.checked_sub(bytes).ok_or_else(|| {
                    SnapshotError::new(SnapshotCode::Limit, path, "snapshot exceeds 128 MiB")
                })?;
                Some((bytes, sha.finalize()))
            }
        };
        recorded.insert(path.as_os_str().as_encoded_bytes().to_vec(), measurement);
        Ok(())
    })?;

    let mut sha = Sha256::new();
    sha.update(b"filament-user-source-v1\0");
    for (path, measurement) in recorded {
        sha.update((path.len() as u64).to_be_bytes());
        sha.update(path);
        match measurement {
            None => sha.update([0]),
            Some((length, contents)) => {
                sha.update([1]);
                sha.update(length.to_be_bytes());
                sha.update(contents);
            }
        }
    }
    Ok(SnapshotDigest(sha.finalize().into()))
}

#[cfg(test)]
mod tests;
