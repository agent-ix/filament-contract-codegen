// SPDX-License-Identifier: AGPL-3.0-or-later
//! Run a generated Kani harness in a private crate that depends on the copied user library.

use std::{fs, io, path::Path};

use filament_codegen_user_source::{
    create_confined_launcher, SnapshotDigest, SnapshotError, UserProofBoundaryError,
    UserSourceSnapshot,
};
use filament_exact::Cancel;
use ix_trace_rs::implements;

use super::{
    execute::{
        execute_kani_obligation_library, KaniExecutionEvidence, KaniExecutionRefusal,
        KaniExecutionRequest,
    },
    harness::KaniExecutableHarness,
    tool::KaniInstallation,
};

pub use filament_codegen_kani_gen::kani::abi::USER_CRATE_ALIAS;

/// Inputs to a proof of a user library using an already generated harness.
pub struct KaniUserProofRequest<'a> {
    /// Cargo.toml of the user's library package.
    pub manifest_path: &'a Path,
    /// The generated harness. User references use the absolute USER_CRATE_ALIAS path.
    pub harness: KaniExecutableHarness<'a>,
    /// The bounded Kani installation to invoke.
    pub installation: &'a KaniInstallation,
    /// Caller-owned cancellation signal.
    pub cancel: &'a Cancel,
    /// The caller's known home directory, used for existing diagnostic redaction.
    pub home_directory: Option<&'a Path>,
}

/// Existing Kani execution evidence and the exact user snapshot it ran against.
#[derive(Debug)]
pub struct KaniUserProofEvidence {
    /// Digest of the user library copy used as the proof dependency.
    pub user_source: SnapshotDigest,
    /// The ordinary bounded Kani launch evidence and outcome.
    pub execution: KaniExecutionEvidence,
    /// The same sealed source owner, retained for a later concrete user-function replay.
    user_snapshot: UserSourceSnapshot,
}

impl KaniUserProofEvidence {
    /// Borrow the exact sealed source snapshot used by this proof.
    ///
    /// The snapshot remains alive for as long as this evidence value is retained.
    pub fn user_source_snapshot(&self) -> &UserSourceSnapshot {
        &self.user_snapshot
    }
}

/// Why the generated harness could not return user-proof evidence.
#[derive(Debug, thiserror::Error)]
pub enum KaniUserProofError {
    /// The user's package could not be snapshotted or the snapshot failed its integrity check.
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    /// Files for the isolated proof package could not be prepared.
    #[error("could not stage the Kani proof package: {0}")]
    Stage(#[from] io::Error),
    /// The host could not establish the required user-proof boundary.
    #[error(transparent)]
    Boundary(#[from] UserProofBoundaryError),
    /// The existing bounded Kani runner refused the proof.
    #[error(transparent)]
    Execution(#[from] KaniExecutionRefusal),
}

/// Prove a generated harness from a private package with a dependency on the copied user library.
///
/// The ordinary Kani execution route remains the authority for harness admission and verdicts.
#[implements("FR-017-AC-74", "FR-017-AC-75")]
pub fn execute_kani_user_proof(
    request: &KaniUserProofRequest<'_>,
) -> Result<KaniUserProofEvidence, KaniUserProofError> {
    execute_with(request, execute_kani_obligation_library)
}

#[implements("FR-017-AC-74", "FR-017-AC-75")]
fn execute_with(
    request: &KaniUserProofRequest<'_>,
    execute: impl FnOnce(
        &KaniExecutionRequest<'_>,
    ) -> Result<KaniExecutionEvidence, KaniExecutionRefusal>,
) -> Result<KaniUserProofEvidence, KaniUserProofError> {
    let user = UserSourceSnapshot::capture(request.manifest_path)?;
    let proof = user.create_proof_tree()?;
    prepare(proof.path(), &user, &request.harness.view().rust.contents)?;
    let target = proof.path().join("target");
    fs::create_dir_all(&target)?;
    let launcher = create_confined_launcher(proof.path(), &target, &request.installation.launcher)?;
    let installation = request.installation.with_launcher(launcher);
    let outcome = execute(&KaniExecutionRequest {
        cancel: request.cancel,
        installation: &installation,
        harness: request.harness,
        crate_directory: proof.path(),
        target_directory: &target,
        home_directory: request.home_directory,
    });
    user.verify()?;
    Ok(KaniUserProofEvidence {
        user_source: user.digest(),
        execution: outcome?,
        user_snapshot: user,
    })
}

#[implements("FR-017-AC-74")]
fn prepare(directory: &Path, user: &UserSourceSnapshot, rust: &str) -> io::Result<()> {
    let package = user.package_name();
    let name = if package == "filament-kani-proof" {
        "filament-kani-harness"
    } else {
        "filament-kani-proof"
    };
    let peer = user
        .directory()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "staged dependency name is not UTF-8",
            )
        })?;
    // The peer name comes from the shared tree's fixed prefix and random ASCII suffix.
    // The package name was checked as a Cargo identifier when creating the snapshot.
    let manifest = format!(
        "[package]\nname = '{name}'\nversion = '0.0.0'\nedition = '2021'\npublish = false\n\
         [workspace]\n\
         [dependencies]\n{USER_CRATE_ALIAS} = {{ package = '{package}', path = '../{peer}' }}\n"
    );
    fs::write(directory.join("Cargo.toml"), manifest)?;
    if let Some(lock) = user.lockfile() {
        fs::write(directory.join("Cargo.lock"), lock)?;
    }
    fs::create_dir(directory.join("src"))?;
    fs::write(directory.join("src/lib.rs"), rust)
}

#[cfg(test)]
mod tests;
