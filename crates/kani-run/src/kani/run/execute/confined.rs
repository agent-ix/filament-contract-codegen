// SPDX-License-Identifier: AGPL-3.0-or-later
//! Installed Kani phases inside the existing private proof root.

use filament_codegen_core::feasibility::{apply_feasibility, Feasibility, FeasibilityDisposition};
use filament_exact::{StopCause, StopRecord, StopUnit, StorageLease};
use filament_process_runner::version::{
    confirm_selected_version, select_supported_version, ToolVersionSet, VersionCheckError,
};
use filament_proof_budget::{
    confined_phase::{
        ConfinedPhaseError, ConfinedPhaseLimits, ConfinedPhaseRun, ConfinedPhaseRunner,
        RootWorkerDeadline,
    },
    process::ProcessOutcome,
};

use super::super::{
    report_file::REPORT_LIMIT,
    versions::{installed_version_command, parse_version_set, supported_versions, PROBE_BUDGET},
};
use super::*;

#[derive(Debug)]
pub enum ConfinedKaniFailure {
    Phase(ConfinedPhaseError),
    Execution(KaniExecutionRefusal),
    Version(VersionCheckError<Box<ConfinedKaniFailure>>),
    MalformedVersion(Option<i32>),
    MissingTool,
    CaptureIncomplete,
    LegacyCaptureObserver,
    RootDeadlineMismatch,
    RootMemoryMismatch,
    CancellationMismatch,
    Witness {
        failure: Box<ConfinedKaniFailure>,
        proof: Box<ConfinedKaniReport>,
    },
}

#[derive(Debug)]
pub enum ConfinedKaniAdmissionFailure<Evidence> {
    Entry(ConfinedKaniFailure),
    Feasibility(FeasibilityDisposition<ConfinedPhaseError, Evidence>),
}

/// A one-use authorization for the same original harness, request and worker.
pub struct AdmittedConfinedKani<'request, 'source, 'root> {
    request: &'request KaniExecutionRequest<'source>,
    worker: &'request mut ConfinedPhaseRunner<'root>,
}

/// The original checked harness request and its read-only worker evaluation controls.
pub struct ConfinedKaniPremise<'request, 'source, 'root> {
    pub original: &'request KaniExecutionRequest<'source>,
    pub owner: &'request ConfinedPhaseRunner<'root>,
}

/// Validate the original premise before granting a proof or playback invocation.
/// The supervisor supplies its authenticated deadline after applying the harness duration
/// to the original proof intake. The callbacks must check the same original premise.
pub fn authorize_confined_kani<'request, 'source, 'root, Witness, Evidence>(
    request: &'request KaniExecutionRequest<'source>,
    worker: &'request mut ConfinedPhaseRunner<'root>,
    intake_anchored_deadline: RootWorkerDeadline,
    probe: impl FnOnce(
        &ConfinedKaniPremise<'_, 'source, 'root>,
    ) -> Result<Feasibility<Witness, Evidence>, StopRecord>,
    validate_witness: impl FnOnce(
        &ConfinedKaniPremise<'_, 'source, 'root>,
        &Witness,
    ) -> Result<bool, StopRecord>,
    validate_unsat: impl FnOnce(
        &ConfinedKaniPremise<'_, 'source, 'root>,
        &Evidence,
    ) -> Result<bool, StopRecord>,
) -> Result<AdmittedConfinedKani<'request, 'source, 'root>, ConfinedKaniAdmissionFailure<Evidence>>
{
    check_cancellation(request, worker).map_err(ConfinedKaniAdmissionFailure::Entry)?;
    worker
        .tighten_deadline(intake_anchored_deadline)
        .map_err(|error| ConfinedKaniAdmissionFailure::Entry(ConfinedKaniFailure::Phase(error)))?;
    check_entry(request, worker).map_err(ConfinedKaniAdmissionFailure::Entry)?;
    if matches!(request.harness, KaniExecutableHarness::Constrained(_)) {
        return Err(ConfinedKaniAdmissionFailure::Entry(
            KaniExecutionRefusal::WrongMethodExecutionRoute.into(),
        ));
    }
    if !request.harness.has_valid_provenance() {
        return Err(ConfinedKaniAdmissionFailure::Entry(
            KaniExecutionRefusal::HarnessProvenanceMismatch {
                harness_path: request.harness.view().rust.path.clone(),
            }
            .into(),
        ));
    }
    let premise = ConfinedKaniPremise {
        original: request,
        owner: &*worker,
    };
    apply_feasibility(
        &premise,
        || premise.owner.poll(),
        |stop| ConfinedPhaseError::Stopped(premise.owner.record_stop(stop)),
        probe,
        validate_witness,
        validate_unsat,
        |_, _| Ok(()),
    )
    .map_err(ConfinedKaniAdmissionFailure::Feasibility)?;
    Ok(AdmittedConfinedKani { request, worker })
}

impl From<KaniExecutionRefusal> for ConfinedKaniFailure {
    fn from(refusal: KaniExecutionRefusal) -> Self {
        Self::Execution(refusal)
    }
}

/// The worker's provisional result. Hard-cap and peak observations belong to
/// the supervisor's receipt and are absent from this type.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfinedKaniReport {
    #[serde(flatten)]
    report: ReportedExecution,
    tool_versions: KaniToolVersions,
    #[serde(skip_serializing_if = "Option::is_none")]
    proof_phase: Option<Box<Self>>,
    #[serde(skip)]
    _storage: StorageLease,
}

impl ConfinedKaniReport {
    pub fn outcome(&self) -> &KaniRunOutcome {
        &self.report.outcome
    }

    pub fn success_checks(&self) -> u32 {
        self.report.success_checks
    }
}

/// Run one admitted proof harness and at most its original witness phase.
/// The one-use admission carries validated feasibility of this exact request.
pub fn execute_confined_kani(
    admitted: AdmittedConfinedKani<'_, '_, '_>,
) -> Result<ConfinedKaniReport, ConfinedKaniFailure> {
    let AdmittedConfinedKani { request, worker } = admitted;
    check_entry(request, worker)?;
    let checks = require_in_crate(request)?;
    let proof = proof_phase(request, worker, Phase::Proof, &checks)?;
    if !needs_witness(&proof.report.outcome, &proof.report.checks) {
        return Ok(proof);
    }
    let mut witness = match proof_phase(request, worker, Phase::Witness, &checks) {
        Ok(witness) => witness,
        Err(failure) => {
            return Err(ConfinedKaniFailure::Witness {
                failure: Box::new(failure),
                proof: Box::new(proof),
            });
        }
    };
    if !witness_agrees(
        &proof.report.checks,
        &witness.report.checks,
        &witness.report.outcome,
        witness.report.failure_cause.as_ref(),
    ) {
        witness.report.outcome = KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::WitnessDisagreed,
        };
        witness.report.diagnostics = None;
        witness.report.failure_cause = None;
    }
    witness.proof_phase = Some(Box::new(proof));
    Ok(witness)
}

/// Authenticated worker capture of one selected libtest playback. Stream
/// access borrows the actual phase reservation.
pub struct ConfinedPlayback(ConfinedPhaseRun);

impl ConfinedPlayback {
    pub fn process(&self) -> &filament_proof_budget::process::ProcessRun {
        self.0.process()
    }
}

/// Replay the exact appended test with the same installation and worker.
pub fn execute_confined_playback(
    admitted: AdmittedConfinedKani<'_, '_, '_>,
    playback: &KaniConcretePlayback<'_>,
) -> Result<ConfinedPlayback, ConfinedKaniFailure> {
    let AdmittedConfinedKani { request, worker } = admitted;
    check_entry(request, worker)?;
    require_concrete_playback_in_crate(request, playback)?;
    let clock = request.harness.view().ceilings.wall_clock;
    confirm_installed(request, worker, clock)?;
    let capture = run_phase(
        request,
        worker,
        concrete_playback_command(request, playback),
        clock,
    )?;
    let (successful, _, streams) = completion(worker, &capture)?;
    check_concrete_playback_completion(successful, streams.stdout, playback)?;
    check_cancellation(request, worker)?;
    Ok(ConfinedPlayback(capture))
}

fn check_entry(
    request: &KaniExecutionRequest<'_>,
    worker: &ConfinedPhaseRunner<'_>,
) -> Result<(), ConfinedKaniFailure> {
    check_cancellation(request, worker)?;
    let ceilings = request.harness.view().ceilings;
    if !allows_physical_cap(
        worker.confirmed_hard_cap(),
        ceilings.memory_bytes.min(KANI_MEMORY_LIMIT).get(),
    ) {
        return Err(ConfinedKaniFailure::RootMemoryMismatch);
    }
    if worker.deadline().saturating_duration_since(Instant::now()) > ceilings.wall_clock
        || request
            .installation
            .deadline()
            .is_some_and(|deadline| deadline < worker.deadline())
    {
        return Err(ConfinedKaniFailure::RootDeadlineMismatch);
    }
    // A legacy observer requires a separately managed launcher scope. The
    // supervisor must install capture at the root instead.
    if request.installation.has_launch_observer() {
        return Err(ConfinedKaniFailure::LegacyCaptureObserver);
    }
    refuse_overlong_cargo_lib_name(request.crate_directory)?;
    Ok(())
}

fn allows_physical_cap(cap: Option<NonZeroU64>, maximum: u64) -> bool {
    cap.is_some_and(|cap| cap.get() <= maximum)
}

#[cfg(test)]
#[test]
fn confined_kani_requires_controller_memory_within_the_harness_limit() {
    assert!(!allows_physical_cap(None, 4096));
    assert!(!allows_physical_cap(NonZeroU64::new(8192), 4096));
    assert!(allows_physical_cap(NonZeroU64::new(4096), 4096));
}

fn check_cancellation(
    request: &KaniExecutionRequest<'_>,
    worker: &ConfinedPhaseRunner<'_>,
) -> Result<(), ConfinedKaniFailure> {
    worker.poll().map_err(ConfinedKaniFailure::Phase)?;
    if request.cancel != worker.cancel() {
        return Err(ConfinedKaniFailure::CancellationMismatch);
    }
    if let Some(cause) = request.cancel.cause() {
        return Err(ConfinedKaniFailure::Phase(ConfinedPhaseError::Stopped(
            worker.record_stop(StopRecord::interruption(cause)),
        )));
    }
    Ok(())
}

fn confirm_installed(
    request: &KaniExecutionRequest<'_>,
    worker: &mut ConfinedPhaseRunner<'_>,
    clock: Duration,
) -> Result<KaniToolVersions, ConfinedKaniFailure> {
    let mut observe = || -> Result<ToolVersionSet, Box<ConfinedKaniFailure>> {
        let capture = run_phase(
            request,
            worker,
            installed_version_command(request.installation),
            clock.min(PROBE_BUDGET),
        )
        .map_err(Box::new)?;
        let (success, exit_code, streams) = completion(worker, &capture).map_err(Box::new)?;
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(streams.stdout),
            String::from_utf8_lossy(streams.stderr)
        );
        if !success {
            return Err(Box::new(ConfinedKaniFailure::MalformedVersion(exit_code)));
        }
        parse_version_set(&text)
            .ok_or_else(|| Box::new(ConfinedKaniFailure::MalformedVersion(exit_code)))
    };
    let selection = select_supported_version(&supported_versions(), observe())
        .map_err(ConfinedKaniFailure::Version)?;
    let confirmed =
        confirm_selected_version(selection, observe()).map_err(ConfinedKaniFailure::Version)?;
    Ok(KaniToolVersions::from_version_set(&confirmed))
}

fn run_phase(
    request: &KaniExecutionRequest<'_>,
    worker: &mut ConfinedPhaseRunner<'_>,
    command: Command,
    clock: Duration,
) -> Result<ConfinedPhaseRun, ConfinedKaniFailure> {
    check_cancellation(request, worker)?;
    let clock = request.installation.deadline().map_or(clock, |deadline| {
        clock.min(deadline.saturating_duration_since(Instant::now()))
    });
    worker
        .run(
            command,
            Vec::new(),
            ConfinedPhaseLimits {
                wall_clock: clock,
                input_bytes: NonZeroUsize::MIN,
                output_bytes: NonZeroUsize::new(2 * super::super::launch::CAPTURE_LIMIT).unwrap(),
            },
        )
        .map_err(ConfinedKaniFailure::Phase)
}

fn completion<'a>(
    worker: &ConfinedPhaseRunner<'_>,
    capture: &'a ConfinedPhaseRun,
) -> Result<(bool, Option<i32>, StreamView<'a>), ConfinedKaniFailure> {
    let process = capture.process();
    let (success, exit_code) = match &process.outcome {
        ProcessOutcome::Completed {
            success, exit_code, ..
        } => (*success, *exit_code),
        ProcessOutcome::MissingTool => return Err(ConfinedKaniFailure::MissingTool),
        _ => return Err(ConfinedKaniFailure::CaptureIncomplete),
    };
    let (Some(stdout), Some(stderr)) = (process.stdout.as_deref(), process.stderr.as_deref())
    else {
        return Err(ConfinedKaniFailure::CaptureIncomplete);
    };
    // The worker transport admits both streams together. Keep the legacy
    // maximum on each stream before consulting report or playback evidence.
    let limit = super::super::launch::CAPTURE_LIMIT;
    let reached = stdout.len().max(stderr.len());
    if reached > limit {
        let stop = StopRecord::named_limit(
            StopCause::StorageLimit,
            "proof.output_bytes",
            limit as u64,
            reached as u128,
            StopUnit::Bytes,
        )
        .expect("a named byte ceiling is representable");
        return Err(ConfinedKaniFailure::Phase(ConfinedPhaseError::Stopped(
            worker.record_stop(stop),
        )));
    }
    Ok((success, exit_code, StreamView { stdout, stderr }))
}

fn proof_phase(
    request: &KaniExecutionRequest<'_>,
    worker: &mut ConfinedPhaseRunner<'_>,
    phase: Phase,
    check_sites: &BoundCheckSites,
) -> Result<ConfinedKaniReport, ConfinedKaniFailure> {
    let harness = request.harness.view();
    let clock = harness.ceilings.wall_clock;
    let tool_versions = confirm_installed(request, worker, clock)?;
    let path = fresh_report_path(request.target_directory);
    remove_stale_report(&path).map_err(KaniExecutionRefusal::from)?;
    let (arguments, command) = launch_command(request, phase, &path, false);
    let result = (|| {
        let capture = run_phase(request, worker, command, clock)?;
        let (success, exit_code, streams) = completion(worker, &capture)?;
        // The exported report, parsing workspace and retained checks are
        // separate from stdout/stderr. Fund them before opening the report.
        let mut storage = worker
            .memory()
            .reserve((REPORT_LIMIT as u64) * 16)
            .map_err(|stop| {
                let record = StopRecord::from_kernel(stop, "storage.workspace_bytes")
                    .expect("an exhausted workspace has a stop record");
                ConfinedKaniFailure::Phase(ConfinedPhaseError::Stopped(worker.record_stop(record)))
            })?;
        let report = read_report(&path).map_err(KaniExecutionRefusal::from)?;
        let report_bytes = report.as_ref().map_or(0, Vec::len) as u64;
        check_report_members(&harness, report.as_deref(), check_sites)?;
        let run = classify_single_completion(
            success,
            report.as_deref(),
            streams,
            harness.kind,
            request
                .harness
                .preservation_assertion()
                .map(|assertion| (harness.selection.as_str(), assertion)),
        )?;
        let reported = finish_reported_single(
            request,
            arguments,
            run,
            exit_code,
            Some(streams),
            report.as_deref(),
            check_sites,
        )?;
        drop(report);
        check_cancellation(request, worker)?;
        // Scratch for the maximum report stays funded through classification.
        // Shrink only after the raw report and parser temporaries are gone.
        let retained = (report_bytes.saturating_mul(8)).saturating_add(1024 * 1024);
        if retained < storage.bytes() {
            storage
                .resize(retained)
                .expect("shrinking a live reservation cannot fail");
        }
        Ok(ConfinedKaniReport {
            report: reported,
            tool_versions,
            proof_phase: None,
            _storage: storage,
        })
    })();
    let _ = fs::remove_file(&path);
    result
}
