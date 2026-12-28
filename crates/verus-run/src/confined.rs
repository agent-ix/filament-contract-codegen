// SPDX-License-Identifier: AGPL-3.0-or-later
//! The installed Verus path inside one already authenticated proof worker.

use filament_codegen_routed::routed::feasibility::{
    apply_feasibility, Feasibility, FeasibilityDisposition,
};
use filament_codegen_verus_gen::{
    render_unvalidated_verus_at_entry, VerusEntryWitness, VerusGenerationError,
    VerusGenerationRequest,
};
use filament_exact::{StopRecord, ValueLimits};
use filament_proof_budget::{
    confined_phase::{
        ConfinedPhaseError, ConfinedPhaseLimits, ConfinedPhaseRun, ConfinedPhaseRunner,
        ConfinedSealedSource, RootWorkerDeadline,
    },
    process::ProcessOutcome,
};

use super::{
    run_source_until, ArtifactSource, Instant, NonZeroUsize, PathBuf, PhaseCompletion, RunLimits,
    VerusExecutor, VerusRunOutcome, VerusRunResult, VerusStopCause,
};

pub struct ConfinedVerusRequest<'source> {
    pub original: VerusGenerationRequest<'source>,
    pub executable: PathBuf,
    /// The supervisor must have included wall clock and memory in its hard
    /// root admission before starting this worker. Phase output is retained
    /// under their original worker workspace.
    pub limits: RunLimits,
    pub value_limits: ValueLimits,
    /// The authenticated supervisor's absolute deadline after applying this tool's
    /// duration at the original proof intake using `ProofBudget::tighten_from_intake`.
    pub intake_anchored_deadline: RootWorkerDeadline,
}

/// The original checked premise and the worker's existing evaluation controls.
pub struct VerusPremise<'source, 'phase, 'root> {
    pub original: &'phase VerusGenerationRequest<'source>,
    pub owner: &'phase ConfinedPhaseRunner<'root>,
}

#[derive(Debug)]
pub enum ConfinedVerusFailure<Evidence> {
    Feasibility(FeasibilityDisposition<ConfinedPhaseError, Evidence>),
    Generation(VerusGenerationError),
    Phase(ConfinedPhaseError),
}

/// Validate feasibility, render its native-accepted entry witness and run the
/// matching installed verifier inside the original proof worker. The worker
/// supplies no tool-success callback. The parent still owns terminal admission.
///
/// # Errors
/// Returns the reached feasibility disposition, generation refusal or the
/// worker's authoritative phase failure.
pub fn run_confined_verus<'source, 'root, Evidence>(
    request: ConfinedVerusRequest<'source>,
    worker: &mut ConfinedPhaseRunner<'root>,
    probe: impl FnOnce(
        &VerusPremise<'source, '_, 'root>,
    ) -> Result<Feasibility<VerusEntryWitness, Evidence>, StopRecord>,
    validate_witness: impl FnOnce(
        &VerusPremise<'source, '_, 'root>,
        &VerusEntryWitness,
    ) -> Result<bool, StopRecord>,
    validate_unsat: impl FnOnce(
        &VerusPremise<'source, '_, 'root>,
        &Evidence,
    ) -> Result<bool, StopRecord>,
) -> Result<VerusRunResult, ConfinedVerusFailure<Evidence>> {
    worker.poll().map_err(ConfinedVerusFailure::Phase)?;
    if !allows_physical_cap(worker.confirmed_hard_cap(), request.limits.memory_bytes) {
        return Ok(super::refused(
            "Verus requires a confirmed root cap within the requested memory ceiling",
        ));
    }
    worker
        .tighten_deadline(request.intake_anchored_deadline)
        .map_err(ConfinedVerusFailure::Phase)?;
    if worker.deadline().saturating_duration_since(Instant::now()) > request.limits.wall_clock {
        return Ok(super::refused(
            "Verus requires its requested duration applied at proof intake",
        ));
    }
    let premise = VerusPremise {
        original: &request.original,
        owner: &*worker,
    };
    let artifact = apply_feasibility(
        &premise,
        || premise.owner.poll(),
        |stop| ConfinedPhaseError::Stopped(premise.owner.record_stop(stop)),
        probe,
        validate_witness,
        validate_unsat,
        |selected, witness| {
            let result = render_unvalidated_verus_at_entry(
                *selected.original,
                witness,
                &selected.owner.scoped_bounds(request.value_limits),
                selected.owner.memory(),
            );
            match result {
                Err(VerusGenerationError::Stopped(stop)) => {
                    match StopRecord::from_kernel(stop.clone(), "storage.workspace_bytes") {
                        Ok(record) => Err(record),
                        Err(_) => Ok(Err(VerusGenerationError::Stopped(stop))),
                    }
                }
                other => Ok(other),
            }
        },
    )
    .map_err(ConfinedVerusFailure::Feasibility)?
    .map_err(ConfinedVerusFailure::Generation)?;

    let mut phase_failure = None;
    let result = run_source_until(
        request.executable,
        ArtifactSource {
            source_path: artifact.library_root(),
            source_sha256: artifact.source_sha256(),
            function: artifact.function(),
            generated_source: &artifact.rust().contents,
        },
        request.limits,
        worker.cancel().clone(),
        worker.deadline(),
        WorkerExecutor {
            worker,
            failure: &mut phase_failure,
        },
        Instant::now,
    );
    if let Some(failure) = phase_failure {
        return Err(ConfinedVerusFailure::Phase(failure));
    }
    worker.poll().map_err(ConfinedVerusFailure::Phase)?;
    Ok(result)
}

fn allows_physical_cap(cap: Option<std::num::NonZeroU64>, requested: std::num::NonZeroU64) -> bool {
    cap.is_some_and(|cap| cap <= requested)
}

struct WorkerExecutor<'phase, 'root> {
    worker: &'phase mut ConfinedPhaseRunner<'root>,
    failure: &'phase mut Option<ConfinedPhaseError>,
}

impl VerusExecutor for WorkerExecutor<'_, '_> {
    type Source = ConfinedSealedSource;
    type Completion = WorkerCapture;

    fn stage(&mut self, bytes: &[u8]) -> Result<Self::Source, VerusRunOutcome> {
        self.worker
            .seal_source(bytes)
            .map_err(|failure| self.refuse_phase(failure))
    }

    fn source_arguments(&self, source: &Self::Source) -> Vec<std::ffi::OsString> {
        vec![
            source.command_path().into(),
            "--crate-name".into(),
            "filament_verus_proof".into(),
        ]
    }

    fn execute(
        &mut self,
        program: &std::path::Path,
        args: Vec<std::ffi::OsString>,
        limits: RunLimits,
        _: filament_exact::Cancel,
        source: Option<&ConfinedSealedSource>,
    ) -> Result<Self::Completion, VerusRunOutcome> {
        let mut command = std::process::Command::new(program);
        command.args(args).env_remove("RUSTUP_TOOLCHAIN");
        let limits = ConfinedPhaseLimits {
            wall_clock: limits.wall_clock,
            input_bytes: NonZeroUsize::MIN,
            output_bytes: limits.output_bytes,
        };
        let run = match source {
            Some(source) => self
                .worker
                .run_with_source(source, Vec::new(), limits, |_| command),
            None => self.worker.run(command, Vec::new(), limits),
        };
        run.map(WorkerCapture)
            .map_err(|failure| self.refuse_phase(failure))
    }
}

impl WorkerExecutor<'_, '_> {
    fn refuse_phase(&mut self, failure: ConfinedPhaseError) -> VerusRunOutcome {
        *self.failure = Some(failure);
        VerusRunOutcome::Refused {
            reason: "confined phase could not conclude".to_owned(),
        }
    }
}

#[cfg(test)]
#[test]
fn verus_requires_a_confirmed_cap_within_the_requested_ceiling() {
    use std::num::NonZeroU64;
    let requested = NonZeroU64::new(4096).unwrap();
    assert!(!allows_physical_cap(None, requested));
    assert!(!allows_physical_cap(NonZeroU64::new(8192), requested));
    assert!(allows_physical_cap(Some(requested), requested));
    assert!(allows_physical_cap(NonZeroU64::new(2048), requested));
}

struct WorkerCapture(ConfinedPhaseRun);

impl PhaseCompletion for WorkerCapture {
    fn streams(&self) -> Result<(Option<i32>, &[u8], &[u8]), VerusRunOutcome> {
        let process = self.0.process();
        let outcome = match &process.outcome {
            ProcessOutcome::Completed { exit_code, .. } => {
                if let (Some(stdout), Some(stderr)) = (&process.stdout, &process.stderr) {
                    return Ok((*exit_code, stdout, stderr));
                }
                VerusRunOutcome::Stopped {
                    cause: VerusStopCause::OutputUnread {
                        detail: "stdout or stderr was unread".into(),
                    },
                }
            }
            ProcessOutcome::MissingTool => VerusRunOutcome::MissingTool,
            ProcessOutcome::TimedOut => VerusRunOutcome::TimedOut,
            ProcessOutcome::Cancelled { source } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::Cancelled { source: *source },
            },
            ProcessOutcome::OutputOverLimit { .. } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputOverLimit,
            },
            ProcessOutcome::OutputUnread { detail, .. } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputUnread {
                    detail: detail.clone(),
                },
            },
            ProcessOutcome::InputOverLimit => VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputOverLimit,
            },
            ProcessOutcome::InputUnread { detail } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputUnread {
                    detail: detail.clone(),
                },
            },
            ProcessOutcome::MemoryLimitExceeded => VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryLimitExceeded,
            },
            ProcessOutcome::MemoryEnforcementUnavailable { detail } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryEnforcementUnavailable {
                    detail: detail.clone(),
                },
            },
            ProcessOutcome::MemoryObservationFailed { detail } => VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryObservationFailed {
                    detail: detail.clone(),
                },
            },
        };
        Err(outcome)
    }
}
