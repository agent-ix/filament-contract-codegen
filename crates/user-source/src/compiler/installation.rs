// SPDX-License-Identifier: AGPL-3.0-or-later
//! Native capture exposes only the selected compiler and its pinned runtime files.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{check_limits, run_bwrap, CaptureError, CaptureLimits, SOURCE, TARGET};
use crate::UserSourceSnapshot;

const SYSTEM_LIBS: &str = "/lib/x86_64-linux-gnu";
const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";
const RUNTIME: &[&str] = &[
    "libc.so.6",
    "libdl.so.2",
    "libgcc_s.so.1",
    "libm.so.6",
    "libpthread.so.0",
    "librt.so.1",
    "libz.so.1",
];

pub(super) struct Installation(BTreeMap<PathBuf, PathBuf>);

impl Installation {
    pub(super) fn read(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let mut mounts = BTreeMap::new();
        for binary in ["bin/cargo", "bin/rustc"] {
            record(
                &mut mounts,
                &root.join(binary),
                &Path::new("/toolchain").join(binary),
            )?;
        }
        for entry in fs::read_dir(root.join("lib"))? {
            let entry = entry?;
            if entry.path().extension() == Some(OsStr::new("so"))
                || entry.file_name().to_string_lossy().contains(".so.")
            {
                record(
                    &mut mounts,
                    &entry.path(),
                    &Path::new("/toolchain/lib").join(entry.file_name()),
                )?;
            }
        }
        let relative = Path::new("lib/rustlib").join(TARGET).join("lib");
        let library = root.join(&relative);
        let destination = Path::new("/toolchain").join(relative);
        for entry in fs::read_dir(&library)? {
            let entry = entry?;
            if entry.path().extension() == Some(OsStr::new("rlib")) {
                record(
                    &mut mounts,
                    &entry.path(),
                    &destination.join(entry.file_name()),
                )?;
                let metadata = entry.path().with_extension("rmeta");
                if metadata.is_file() {
                    record(
                        &mut mounts,
                        &metadata,
                        &destination.join(
                            metadata
                                .file_name()
                                .ok_or_else(|| io::Error::other("invalid sysroot metadata path"))?,
                        ),
                    )?;
                }
            }
        }
        for library in RUNTIME {
            record(
                &mut mounts,
                &Path::new(SYSTEM_LIBS).join(library),
                &Path::new("/runtime").join(library),
            )?;
        }
        record(&mut mounts, Path::new(LOADER), Path::new(LOADER))?;
        record(
            &mut mounts,
            Path::new("/usr/bin/bwrap"),
            Path::new("/usr/bin/bwrap"),
        )?;
        Ok(Self(mounts))
    }

    pub(super) fn fingerprint(&self, limits: CaptureLimits<'_>) -> Result<[u8; 32], CaptureError> {
        let mut digest = Sha256::new();
        digest.update(b"filament-compiler-installation-v1\0");
        let mut buffer = vec![0; 64 * 1024];
        for (destination, source) in &self.0 {
            let path = destination.as_os_str().as_encoded_bytes();
            digest.update((path.len() as u64).to_be_bytes());
            digest.update(path);
            let mut input = File::open(source).map_err(CaptureError::Installation)?;
            let mut file_hash = Sha256::new();
            loop {
                check_limits(limits, "compiler installation integrity")?;
                let bytes = input
                    .read(&mut buffer)
                    .map_err(CaptureError::Installation)?;
                if bytes == 0 {
                    break;
                }
                file_hash.update(&buffer[..bytes]);
            }
            digest.update(file_hash.finalize());
        }
        Ok(digest.finalize().into())
    }

    pub(super) fn run(
        &self,
        source: &UserSourceSnapshot,
        limits: CaptureLimits<'_>,
        phase: &'static str,
        executable: &str,
        args: &[&str],
        bootstrap: bool,
    ) -> Result<String, CaptureError> {
        let mut arguments: Vec<OsString> = [
            "--die-with-parent",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--clearenv",
            "--dev",
            "/dev",
            "--remount-ro",
            "/dev",
            "--proc",
            "/proc",
            "--remount-ro",
            "/proc",
            "--size",
            "536870912",
            "--tmpfs",
            "/work",
            "--chdir",
            SOURCE,
            "--setenv",
            "HOME",
            "/work",
            "--setenv",
            "TMPDIR",
            "/work",
            "--setenv",
            "PATH",
            "/toolchain/bin",
            "--setenv",
            "LD_LIBRARY_PATH",
            "/toolchain/lib:/runtime",
            "--setenv",
            "CARGO_HOME",
            "/work/cargo",
            "--setenv",
            "CARGO_TARGET_DIR",
            "/work/target",
            "--setenv",
            "RUSTC",
            "/toolchain/bin/rustc",
            "--setenv",
            "CARGO_INCREMENTAL",
            "0",
            "--setenv",
            "RUSTC_COLOR",
            "never",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        arguments.extend([
            "--ro-bind".into(),
            source.directory().as_os_str().to_owned(),
            SOURCE.into(),
        ]);
        for (destination, original) in &self.0 {
            arguments.extend([
                "--ro-bind".into(),
                original.as_os_str().to_owned(),
                destination.as_os_str().to_owned(),
            ]);
        }
        if bootstrap {
            arguments.extend(["--setenv", "RUSTC_BOOTSTRAP", "1"].map(Into::into));
        }
        arguments.extend(["--", executable].map(Into::into));
        arguments.extend(args.iter().map(OsString::from));
        run_bwrap(arguments, limits, phase)
    }
}

fn record(
    mounts: &mut BTreeMap<PathBuf, PathBuf>,
    source: &Path,
    destination: &Path,
) -> io::Result<()> {
    let source = source.canonicalize()?;
    if !source.is_file() {
        return Err(io::Error::other(format!(
            "{} is not a regular toolchain file",
            source.display()
        )));
    }
    mounts.insert(destination.to_owned(), source);
    Ok(())
}
