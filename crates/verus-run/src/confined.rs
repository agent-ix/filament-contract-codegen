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
    },
    process::ProcessOutcome,
};

use super::{
    run_source_until, ArtifactSource, Instant, NonZeroUsize, PathBuf, PhaseCompletion, RunLimits,
    VerusRunOutcome, VerusRunResult, VerusStopCause,
};

pub struct ConfinedVerusRequest<'source> {
    pub original: VerusGenerationRequest<'source>,
    pub executable: PathBuf,
    /// The supervisor must have included wall clock and memory in its hard
    /// root admission before starting this worker. Phase output is retained
    /// under their original worker workspace.
    pub limits: RunLimits,
    pub value_limits: ValueLimits,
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
        |program, args, limits, _| {
            let mut command = std::process::Command::new(program);
            command.args(args).env_remove("RUSTUP_TOOLCHAIN");
            worker
                .run(
                    command,
                    Vec::new(),
                    ConfinedPhaseLimits {
                        wall_clock: limits.wall_clock,
                        input_bytes: NonZeroUsize::MIN,
                        output_bytes: limits.output_bytes,
                    },
                )
                .map(WorkerCapture)
                .map_err(|failure| {
                    phase_failure = Some(failure);
                    VerusRunOutcome::Refused {
                        reason: "confined phase could not conclude".to_owned(),
                    }
                })
        },
        Instant::now,
    );
    if let Some(failure) = phase_failure {
        return Err(ConfinedVerusFailure::Phase(failure));
    }
    worker.poll().map_err(ConfinedVerusFailure::Phase)?;
    Ok(result)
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
