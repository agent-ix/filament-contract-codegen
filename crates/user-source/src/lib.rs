// SPDX-License-Identifier: AGPL-3.0-or-later
//! Private, read-only snapshots of Rust library packages (FR-017).

#![forbid(unsafe_code)]

mod manifest;
mod tree;

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};

use ix_trace_rs::implements;
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
use std::{
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    process::Stdio,
};

pub use tree::{verify_files, PrivateTree};
pub use ConfinedLauncherCode as UserProofBoundaryCode;
pub use ConfinedLauncherError as UserProofBoundaryError;

use manifest::LibraryPackage;
use tree::{walk, Entry, MAX_BYTES};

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

/// Stable reason a confined proof launcher could not be prepared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfinedLauncherCode {
    /// Confined user-library proofs are supported only on Linux.
    UnsupportedPlatform,
    /// The required boundary executable was not available.
    BoundaryUnavailable,
    /// The host could not establish the requested filesystem and network boundary.
    BoundaryRejected,
    /// A staging path or launcher could not be prepared.
    Io,
}

impl ConfinedLauncherCode {
    /// Stable machine-readable spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPlatform => "unsupported_platform",
            Self::BoundaryUnavailable => "boundary_unavailable",
            Self::BoundaryRejected => "boundary_rejected",
            Self::Io => "io",
        }
    }
}

/// A typed refusal to create the confined launcher for a user-library proof.
#[derive(Debug, thiserror::Error)]
#[error("{}: {detail}", .code.as_str())]
pub struct ConfinedLauncherError {
    /// Stable machine-readable reason.
    pub code: ConfinedLauncherCode,
    detail: String,
    #[source]
    source: Option<io::Error>,
}

impl ConfinedLauncherError {
    /// Report that the host could not start or supervise the boundary preflight.
    pub fn boundary_unavailable(detail: impl Into<String>) -> Self {
        Self::new(ConfinedLauncherCode::BoundaryUnavailable, detail)
    }

    /// Report that the bounded preflight ran and the host rejected the boundary.
    pub fn boundary_rejected(detail: impl Into<String>) -> Self {
        Self::new(ConfinedLauncherCode::BoundaryRejected, detail)
    }

    fn new(code: ConfinedLauncherCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            source: None,
        }
    }

    fn io(detail: &'static str, error: io::Error) -> Self {
        Self {
            code: ConfinedLauncherCode::Io,
            detail: detail.to_owned(),
            source: Some(error),
        }
    }
}

/// Prepare a launcher that confines generated user-proof builds to `proof` and `target`.
///
/// On Linux, other visible paths are read-only and network access is disabled. The host is
/// checked before returning the executable wrapper; callers must refuse the proof when this
/// function returns an error.
#[implements("FR-017-AC-75")]
pub fn create_confined_launcher(
    proof: &Path,
    target: &Path,
    launcher: &Path,
) -> Result<PathBuf, ConfinedLauncherError> {
    create_confined_launcher_inner(proof, target, launcher, None, |mut check| {
        let available = check.status().map_err(|error| {
            ConfinedLauncherError::boundary_unavailable(format!(
                "required launcher could not start: {error}"
            ))
        })?;
        if !available.success() {
            return Err(ConfinedLauncherError::boundary_rejected(format!(
                "host rejected boundary preflight ({available})"
            )));
        }
        Ok(())
    })
}

/// Prepare the existing confined launcher after the caller supervises its preflight.
///
/// `preflight` must run the supplied check and report any failed or unconfirmed
/// completion. Keep `host_directory` alive for the lifetime of the launcher.
/// It must be outside the writable proof tree.
///
/// # Errors
/// Returns a preparation or confinement refusal, or the caller's preflight error.
#[implements("FR-017-AC-75", "FSpec-FR-833-AC-27", "FSpec-FR-833-AC-28")]
pub fn create_confined_launcher_with_preflight<E: From<ConfinedLauncherError>>(
    proof: &Path,
    target: &Path,
    launcher: &Path,
    host_directory: &PrivateTree,
    preflight: impl FnOnce(Command) -> Result<(), E>,
) -> Result<PathBuf, E> {
    create_confined_launcher_inner(proof, target, launcher, Some(host_directory), preflight)
}

fn create_confined_launcher_inner<E: From<ConfinedLauncherError>>(
    proof: &Path,
    target: &Path,
    launcher: &Path,
    host_directory: Option<&PrivateTree>,
    preflight: impl FnOnce(Command) -> Result<(), E>,
) -> Result<PathBuf, E> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (proof, target, launcher, host_directory, preflight);
        return Err(ConfinedLauncherError::new(
            ConfinedLauncherCode::UnsupportedPlatform,
            "user-library proofs require Linux",
        )
        .into());
    }

    #[cfg(target_os = "linux")]
    {
        let proof = proof
            .canonicalize()
            .map_err(|error| ConfinedLauncherError::io("cannot resolve proof directory", error))?;
        let target = target
            .canonicalize()
            .map_err(|error| ConfinedLauncherError::io("cannot resolve target directory", error))?;
        if !target.starts_with(&proof) {
            return Err(ConfinedLauncherError::boundary_rejected(
                "target directory is outside the proof package",
            )
            .into());
        }
        let wrapper = if let Some(directory) = host_directory {
            let path = directory.path().canonicalize().map_err(|error| {
                ConfinedLauncherError::io("cannot resolve host launcher directory", error)
            })?;
            if path.starts_with(&proof) {
                return Err(ConfinedLauncherError::boundary_rejected(
                    "host launcher directory is inside the writable proof package",
                )
                .into());
            }
            path.join(".proof-launcher")
        } else {
            proof.join(".proof-launcher")
        };
        let launcher = if launcher.is_absolute() || launcher.components().count() == 1 {
            launcher.to_owned()
        } else {
            env::current_dir()
                .map_err(|error| {
                    ConfinedLauncherError::io("cannot resolve working directory", error)
                })?
                .join(launcher)
        };

        let mut check = Command::new("bwrap");
        check
            .args([
                "--die-with-parent",
                "--unshare-net",
                "--ro-bind",
                "/",
                "/",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--remount-ro",
                "/proc",
                "--remount-ro",
                "/dev",
                "--tmpfs",
                "/run",
                "--remount-ro",
                "/run",
                "--bind",
            ])
            .arg(&proof)
            .arg(&proof)
            .arg("--bind")
            .arg(&target)
            .arg(&target)
            .args(["--", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        preflight(check)?;

        let script = format!(
            "#!/bin/sh\nexport CARGO_NET_OFFLINE=true TMPDIR={target} TMP={target} TEMP={target}\nexec \\
             bwrap --die-with-parent --unshare-net --ro-bind / / --proc /proc --dev /dev \\
             --remount-ro /proc --remount-ro /dev --tmpfs /run --remount-ro /run \\
             --bind {proof} {proof} \\
             --bind {target} {target} --chdir {proof} {launcher} \"$@\"\n",
            proof = shell_quote(&proof),
            target = shell_quote(&target),
            launcher = shell_quote(&launcher),
        );
        if host_directory.is_some() {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .open(&wrapper)
                .map_err(|error| ConfinedLauncherError::io("cannot create host launcher", error))?;
            file.write_all(script.as_bytes())
                .map_err(|error| ConfinedLauncherError::io("cannot write launcher", error))?;
            file.set_permissions(fs::Permissions::from_mode(0o700))
                .map_err(|error| ConfinedLauncherError::io("cannot enable launcher", error))?;
        } else {
            fs::write(&wrapper, script)
                .map_err(|error| ConfinedLauncherError::io("cannot write launcher", error))?;
            fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700))
                .map_err(|error| ConfinedLauncherError::io("cannot enable launcher", error))?;
        }
        Ok(wrapper)
    }
}

#[cfg(target_os = "linux")]
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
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
