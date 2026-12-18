// SPDX-License-Identifier: AGPL-3.0-or-later
//! Run a generated Kani harness in a private crate that depends on the copied user library.

use std::{fs, io, path::Path, process::Command, sync::Arc};

use filament_codegen_core::core::profile::{EXACT_DEPENDENCY_SOURCE, seed_exact_lockfile};
use filament_codegen_kani_gen::kani::{
    generate::{checked_rule::CheckedRuleHarness, outcome::KaniObligationOutcome},
    identity::InvariantPreservationOperation,
};
use filament_codegen_user_source::{
    create_confined_launcher, SnapshotDigest, SnapshotError, UserProofBoundaryError,
    UserSourceSnapshot,
};
use filament_exact::Cancel;
use ix_trace_rs::implements;

use crate::kani::classify::{KaniInconclusiveReason, KaniRunOutcome};

use super::{
    execute::{
        execute_kani_obligation_library, KaniExecutionEvidence, KaniExecutionRefusal,
        KaniExecutionRequest,
    },
    harness::KaniExecutableHarness,
    tool::KaniInstallation,
};

pub use filament_codegen_kani_gen::kani::abi::USER_CRATE_ALIAS;

mod invariant_replay;
use invariant_replay::RetainedPreservationFailure;
pub use invariant_replay::{
    prepare_kani_invariant_playback, prepare_kani_invariant_playback_with_typed_values,
    KaniInvariantReplayError, KaniPreservationFailure, KaniPreservationInputValue,
    KaniPreservationNamedInput, PreparedInvariantPlayback,
};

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
    user_snapshot: Arc<UserSourceSnapshot>,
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
    /// The generated item at the selected position has no preservation proof.
    #[error("generated item {item_index} has no invariant preservation harnesses")]
    InvariantItem { item_index: usize },
    /// One of the selected invariant's operation proofs could not be executed.
    #[error("could not prove invariant preservation for operation {operation}: {source}")]
    InvariantOperation {
        /// The operation whose proof did not run.
        operation: String,
        /// The ordinary user-proof failure.
        source: Box<KaniUserProofError>,
    },
}

/// Run the complete preservation obligation retained at one generated request index.
pub struct KaniInvariantProofRequest<'a> {
    /// Negotiated items and their original harnesses.
    pub generated: &'a KaniObligationOutcome,
    /// Request index of the retained invariant item.
    pub item_index: usize,
    /// Cargo.toml of the user's library package.
    pub manifest_path: &'a Path,
    /// The bounded Kani installation to invoke.
    pub installation: &'a KaniInstallation,
    /// Caller-owned cancellation signal shared by all operations.
    pub cancel: &'a Cancel,
    /// The caller's known home directory for existing diagnostic redaction.
    pub home_directory: Option<&'a Path>,
}

/// Evidence for one operation within a retained invariant proof.
#[derive(Debug)]
pub struct KaniInvariantOperationEvidence {
    /// Identity of the operation that ran.
    pub operation: InvariantPreservationOperation,
    /// Bounded execution and snapshot for that operation.
    pub proof: KaniUserProofEvidence,
}

/// Settlement of one invariant item across its complete, ordered operation set.
#[derive(Debug)]
pub struct KaniInvariantProofEvidence {
    /// Verified only when every operation was verified.
    pub outcome: KaniRunOutcome,
    /// Operation responsible for an item refusal or refutation, if any.
    pub operation: Option<InvariantPreservationOperation>,
    /// The operations that ran, in checked model order.
    pub operations: Vec<KaniInvariantOperationEvidence>,
    retained_failure: Option<RetainedPreservationFailure>,
    user_source: Arc<UserSourceSnapshot>,
}

/// Prove one retained invariant item using the same staged user snapshot for every operation.
pub fn execute_kani_invariant_proof(
    request: &KaniInvariantProofRequest<'_>,
) -> Result<KaniInvariantProofEvidence, KaniUserProofError> {
    let item_error = || KaniUserProofError::InvariantItem {
        item_index: request.item_index,
    };
    let Some(CheckedRuleHarness::Invariant(harnesses)) =
        request.generated.checked_rule_harness(request.item_index)
    else {
        return Err(item_error());
    };
    let Some(first) = harnesses.first() else {
        return Err(item_error());
    };
    if harnesses.iter().any(|harness| {
        !harness.has_valid_provenance()
            || harness.obligation != first.obligation
            || harness.identity.preservation_operation.is_none()
            || harness.preservation_link().is_none()
    }) {
        return Err(item_error());
    }
    let user = Arc::new(UserSourceSnapshot::capture(request.manifest_path)?);
    let mut evidence = KaniInvariantProofEvidence {
        outcome: KaniRunOutcome::Verified,
        operation: None,
        operations: Vec::with_capacity(harnesses.len()),
        retained_failure: None,
        user_source: user,
    };
    for harness in harnesses {
        let operation = harness
            .identity
            .preservation_operation
            .as_ref()
            .ok_or_else(item_error)?;
        let proof = execute_snapshot(
            &KaniUserProofRequest {
                manifest_path: request.manifest_path,
                harness: harness.into(),
                installation: request.installation,
                cancel: request.cancel,
                home_directory: request.home_directory,
            },
            Arc::clone(&evidence.user_source),
            execute_kani_obligation_library,
        )
        .map_err(|source| KaniUserProofError::InvariantOperation {
            operation: operation.name.clone(),
            source: Box::new(source),
        })?;
        let outcome = &proof.execution.outcome;
        if let KaniRunOutcome::Falsified { counterexample } = outcome {
            evidence.retained_failure = Some(RetainedPreservationFailure {
                item_index: request.item_index,
                harness: harness.clone(),
                playback: counterexample.clone(),
            });
        }
        let stop = matches!(
            outcome,
            KaniRunOutcome::Falsified { .. } | KaniRunOutcome::Cancelled { .. }
        );
        if stop {
            evidence.operation = Some(operation.clone());
            evidence.outcome = outcome.clone();
        }
        evidence.operations.push(KaniInvariantOperationEvidence {
            operation: operation.clone(),
            proof,
        });
        if stop {
            break;
        }
    }
    if evidence.operation.is_none() {
        let outcomes = evidence
            .operations
            .iter()
            .map(|entry| entry.proof.execution.outcome.clone())
            .collect::<Vec<_>>();
        let (operation_index, outcome) = aggregate_invariant_operation_outcomes(&outcomes);
        evidence.operation =
            operation_index.map(|index| evidence.operations[index].operation.clone());
        evidence.outcome = outcome;
    }
    Ok(evidence)
}

fn aggregate_invariant_operation_outcomes(
    outcomes: &[KaniRunOutcome],
) -> (Option<usize>, KaniRunOutcome) {
    if let Some((index, outcome)) = outcomes.iter().enumerate().find(|(_, outcome)| {
        matches!(
            outcome,
            KaniRunOutcome::Falsified { .. } | KaniRunOutcome::Cancelled { .. }
        )
    }) {
        return (Some(index), outcome.clone());
    }
    if let Some((index, outcome)) = outcomes.iter().enumerate().find(|(_, outcome)| {
        !matches!(
            outcome,
            KaniRunOutcome::Verified | KaniRunOutcome::CoverUnsatisfied { .. }
        )
    }) {
        return (Some(index), outcome.clone());
    }
    if outcomes
        .iter()
        .any(|outcome| *outcome == KaniRunOutcome::Verified)
    {
        return (None, KaniRunOutcome::Verified);
    }
    if let Some((index, _)) = outcomes
        .iter()
        .enumerate()
        .find(|(_, outcome)| matches!(outcome, KaniRunOutcome::CoverUnsatisfied { .. }))
    {
        return (
            Some(index),
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof,
            },
        );
    }
    (None, KaniRunOutcome::Verified)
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
    let user = Arc::new(UserSourceSnapshot::capture(request.manifest_path)?);
    execute_snapshot(request, user, execute)
}

fn execute_snapshot(
    request: &KaniUserProofRequest<'_>,
    user: Arc<UserSourceSnapshot>,
    execute: impl FnOnce(
        &KaniExecutionRequest<'_>,
    ) -> Result<KaniExecutionEvidence, KaniExecutionRefusal>,
) -> Result<KaniUserProofEvidence, KaniUserProofError> {
    let proof = user.create_proof_tree()?;
    prepare(
        proof.path(),
        &user,
        &request.harness.view().rust.contents,
    )?;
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

#[implements("FR-017-AC-74", "FR-017-AC-48", "FR-015-AC-189")]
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
    let exact_dependency = if rust_uses_filament_exact(rust) {
        format!("filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}\n")
    } else {
        String::new()
    };
    let manifest = format!(
        "[package]\nname = '{name}'\nversion = '0.0.0'\nedition = '2021'\npublish = false\n\
         [workspace]\n\
         [dependencies]\n{USER_CRATE_ALIAS} = {{ package = '{package}', path = '../{peer}' }}\n\
         {exact_dependency}"
    );
    fs::write(directory.join("Cargo.toml"), &manifest)?;
    let stages_exact = !exact_dependency.is_empty();
    if exact_dependency.is_empty() {
        if let Some(lock) = user.lockfile() {
            fs::write(directory.join("Cargo.lock"), lock)?;
        }
    } else {
        let lock = user
            .lockfile()
            .map(std::str::from_utf8)
            .transpose()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let seeded = seed_exact_lockfile(lock, &manifest, Some(package))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        fs::write(directory.join("Cargo.lock"), seeded)?;
    }
    fs::create_dir(directory.join("src"))?;
    fs::write(directory.join("src/lib.rs"), rust)?;
    if stages_exact {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(&cargo)
            .args(["metadata", "--offline", "--format-version", "1"])
            .env("CARGO_NET_OFFLINE", "true")
            .current_dir(directory)
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "offline generated Exact lock resolution failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let output = Command::new(&cargo)
            .args(["metadata", "--offline", "--locked", "--format-version", "1"])
            .env("CARGO_NET_OFFLINE", "true")
            .current_dir(directory)
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "offline generated Exact lock verification failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )));
        }
    }
    Ok(())
}

fn rust_uses_filament_exact(rust: &str) -> bool {
    struct ExactDependency(bool);

    impl<'ast> syn::visit::Visit<'ast> for ExactDependency {
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            self.0 |= ident == "filament_exact";
            syn::visit::visit_ident(self, ident);
        }
    }

    let Ok(file) = syn::parse_file(rust) else {
        // Invalid generated Rust is rejected by the compiler. Be conservative while staging so
        // an exact path cannot turn into a missing-dependency compiler error first.
        return true;
    };
    let mut dependency = ExactDependency(false);
    syn::visit::Visit::visit_file(&mut dependency, &file);
    dependency.0
}

#[cfg(test)]
mod tests;
