//! Shared production launch policy for the linked SMT provider.

use std::{
    ffi::OsString,
    io,
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use filament_exact::{Cancel, CancelCause, StopCause, StopRecord, StorageLease};
use filament_process_runner::{
    process::{ProcessError, ProcessFailurePhase, ProcessOutcome, ProcessRequest, ProcessRun},
    proof::{ProofBudget, ProofCeilings, PROOF_MEMORY_BYTES},
    version::{
        confirm_selected_version, select_supported_version, ToolVersion, ToolVersionSet,
        VersionCheckError,
    },
};
use fsl_replay_base::limits::SmtRunLimits;
use ix_trace_rs::implements;

use super::{
    parse_solver_status, run_query_bytes_with, ProcessLimits, SolverRunError, SolverStatus,
};

#[cfg(test)]
type TestLauncher = Box<dyn FnMut(ProcessRequest, Instant) -> Result<ProcessRun, ProcessError>>;

#[cfg(test)]
thread_local! {
    static TEST_LAUNCHER: std::cell::RefCell<Option<TestLauncher>> = const {
        std::cell::RefCell::new(None)
    };
}

#[cfg(test)]
pub(super) fn with_test_launcher<T>(launcher: TestLauncher, test: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_LAUNCHER.with(|slot| *slot.borrow_mut() = None);
        }
    }
    TEST_LAUNCHER.with(|slot| {
        let mut slot = slot.borrow_mut();
        assert!(
            slot.is_none(),
            "only one solver launcher may be installed per test thread"
        );
        *slot = Some(launcher);
    });
    let _reset = Reset;
    test()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SolverTool {
    Cvc5,
    Z3,
}

impl SolverTool {
    fn name(self) -> &'static str {
        match self {
            Self::Cvc5 => "cvc5",
            Self::Z3 => "z3",
        }
    }

    fn tested(self) -> [ToolVersionSet; 1] {
        let release = match self {
            Self::Cvc5 => "1.4.2",
            Self::Z3 => "4.16.0",
        };
        [self.version(release)]
    }

    fn version(self, release: &str) -> ToolVersionSet {
        ToolVersionSet::new([ToolVersion::new(self.name(), release)])
    }

    fn version_switch(self) -> &'static str {
        match self {
            Self::Cvc5 => "--version",
            Self::Z3 => "-version",
        }
    }

    fn observed_version(self, stdout: &[u8]) -> Option<ToolVersionSet> {
        let first_line = stdout.split(|byte| *byte == b'\n').next()?;
        let first_line = std::str::from_utf8(first_line).ok()?;
        let release = first_line.strip_prefix(match self {
            Self::Cvc5 => "cvc5 ",
            Self::Z3 => "Z3 version ",
        })?;
        let release = release.split_ascii_whitespace().next()?;
        Some(self.version(release))
    }
}

/// Why one bounded solver probe could not supply its version observation.
#[derive(Debug)]
pub enum SolverProbeError {
    /// The process runner did not produce a trustworthy process record.
    Process(ProcessError),
    /// The recorded invocation failed or its output did not identify the tool.
    Response(Box<ProcessRun>),
    /// Earlier bounded probes consumed all capture allowance for the invocation.
    OutputLimit,
}

/// The existing solver limits resolved with the caller's absolute deadline.
#[derive(Clone, Copy)]
pub(super) struct SolverRunLimits {
    pub(super) process: ProcessLimits,
    pub(super) deadline: Option<Instant>,
    pub(super) query: SmtRunLimits,
}

/// Cumulative SMT transport allowances under the original item's proof account.
pub(super) struct ItemBudget {
    proof: ProofBudget,
    input: usize,
    output: usize,
    query_limits: SmtRunLimits,
    query_timed_out: bool,
    captures: StorageLease,
}

impl ItemBudget {
    pub(super) fn new(limits: SolverRunLimits, cancel: &Cancel) -> Self {
        Self::under(limits, cancel, None)
    }

    pub(super) fn under(
        limits: SolverRunLimits,
        cancel: &Cancel,
        enclosing_memory: Option<u64>,
    ) -> Self {
        let initial = limits.process;
        let proof = ProofBudget::new(
            Instant::now(),
            ProofCeilings {
                memory_bytes: initial.memory_bytes.unwrap_or(PROOF_MEMORY_BYTES),
                wall_clock: initial.wall_clock,
            },
            limits.deadline,
            enclosing_memory,
            cancel,
        );
        let captures = proof
            .memory()
            .reserve(0)
            .expect("an empty capture reserves no bytes");
        Self {
            proof,
            input: initial.input_bytes.get(),
            output: initial.output_bytes.get(),
            query_limits: limits.query,
            query_timed_out: false,
            captures,
        }
    }

    pub(super) fn proof(&self) -> &ProofBudget {
        &self.proof
    }

    pub(super) fn capture_exhausted(&self) -> bool {
        self.output == 0
    }

    pub(super) fn shared_stop(&self) -> Option<SolverStatus> {
        let stop = self.proof.poll().err()?;
        Some(match stop.cause {
            StopCause::Deadline if self.proof.timed_out() && self.query_timed_out => {
                SolverStatus::StoppedAtQueryTimeLimit {
                    bound: self.query_limits.max_solver_time,
                }
            }
            StopCause::Deadline if self.proof.timed_out() => SolverStatus::StoppedAtWallClockLimit,
            StopCause::Deadline | StopCause::Cancelled => SolverStatus::Cancelled,
            StopCause::StorageLimit if stop.setting == Some("proof.output_bytes") => {
                SolverStatus::StoppedAtOutputLimit
            }
            StopCause::StorageLimit => SolverStatus::StoppedAtMemoryLimit,
            StopCause::InputLimit => SolverStatus::StoppedAtInputLimit,
            StopCause::SearchLimit | StopCause::ValueLimit | StopCause::LiveFrames => {
                SolverStatus::ProcessFailed
            }
        })
    }

    pub(super) fn cancellation(&self) -> Option<CancelCause> {
        let stop = self.proof.poll().err()?;
        match stop.cause {
            StopCause::Deadline if !self.proof.timed_out() => Some(CancelCause::Deadline),
            StopCause::Cancelled => Some(CancelCause::Requested),
            _ => None,
        }
    }

    pub(super) fn check_time(&self) -> Result<(), SolverStatus> {
        self.shared_stop().map_or(Ok(()), Err)
    }

    #[implements("FR-045-AC-3")]
    fn bounded_process(
        &self,
        input_bytes: NonZeroUsize,
        output_bytes: NonZeroUsize,
        deadline: Instant,
    ) -> ProcessLimits {
        ProcessLimits {
            input_bytes,
            output_bytes,
            wall_clock: deadline.saturating_duration_since(Instant::now()),
            memory_bytes: NonZeroU64::new(self.proof.memory().bound()),
        }
    }

    fn query_deadline(&self) -> (Instant, bool) {
        let deadline = self.proof.deadline();
        match Instant::now().checked_add(Duration::from_secs(self.query_limits.max_solver_time)) {
            Some(query) if query < deadline => (query, true),
            _ => (deadline, false),
        }
    }

    #[implements("FR-058-AC-10")]
    fn charge_output(&mut self, run: &mut ProcessRun) -> bool {
        let captured = captured_bytes(run);
        let mut within_allowance = captured <= self.output;
        if matches!(run.outcome, ProcessOutcome::OutputOverLimit { .. }) {
            self.output = 0;
        } else {
            self.output = self.output.saturating_sub(captured);
        }
        if within_allowance {
            let retained = self
                .captures
                .bytes()
                .saturating_add(filament_exact::length_amount(captured));
            if let Err(stop) = self.captures.resize(retained) {
                let Ok(stop) = StopRecord::from_kernel(stop, "storage.workspace_bytes") else {
                    unreachable!("capture retention charges workspace bytes")
                };
                self.proof.stop(stop);
                within_allowance = false;
            }
        }
        if !within_allowance {
            run.stdout = None;
            run.stderr = None;
        }
        within_allowance
    }

    fn charge_unrecorded_capture(&mut self, error: &ProcessError) {
        // Selection and spawn failures have no child capture. A later mechanism
        // failure cannot establish how much of the assigned capture was spent.
        if matches!(
            error,
            ProcessError::Io {
                phase: ProcessFailurePhase::CaptureSetup
                    | ProcessFailurePhase::Wait
                    | ProcessFailurePhase::Other,
                ..
            }
        ) {
            self.output = 0;
        }
    }
}

/// The captured child and its authenticated version. The checked version is absent
/// when query admission stopped before a probe.
pub(super) struct CheckedSolverRun {
    pub(super) process: Option<ProcessRun>,
    pub(super) status: SolverStatus,
    pub(super) version: Option<ToolVersionSet>,
    pub(super) process_error: Option<SolverRunError>,
}

impl CheckedSolverRun {
    pub(super) fn stopped(status: SolverStatus) -> Self {
        Self {
            process: None,
            status,
            version: None,
            process_error: None,
        }
    }

    pub(super) fn refused(error: SolverRunError, cancel: &Cancel) -> Self {
        let mut run = Self::stopped(if cancel.cause().is_some() {
            SolverStatus::Cancelled
        } else {
            error.query_status()
        });
        run.process_error = Some(error);
        run
    }

    pub(super) fn unrecorded_query_error(self) -> SolverRunError {
        match self.process_error {
            Some(error @ SolverRunError::Version(_)) if error.query_status() == self.status => {
                error
            }
            cause => SolverRunError::Query {
                status: self.status,
                version: self.version,
                cause: cause.map(Box::new),
            },
        }
    }
}

/// The executable and authenticated version for one routed group of queries.
pub(super) struct CheckedSolver<'a> {
    tool: SolverTool,
    executable: &'a Path,
    version: Option<ToolVersionSet>,
}

impl<'a> CheckedSolver<'a> {
    pub(super) fn new(tool: SolverTool, executable: &'a Path) -> Self {
        Self {
            tool,
            executable,
            version: None,
        }
    }

    #[implements("FR-045-AC-3", "FR-045-AC-8", "FR-058-AC-10", "FR-058-AC-11")]
    pub(super) fn run_query(
        &mut self,
        arguments: Vec<OsString>,
        query: &[u8],
        budget: &mut ItemBudget,
        cancel: Cancel,
    ) -> Result<CheckedSolverRun, SolverRunError> {
        #[cfg(test)]
        if TEST_LAUNCHER.with(|slot| slot.borrow().is_some()) {
            return self.run_query_with(arguments, query, budget, cancel, |request, deadline| {
                TEST_LAUNCHER.with(|slot| slot.borrow_mut().as_mut().unwrap()(request, deadline))
            });
        }
        self.run_query_with_proof(arguments, query, budget, cancel, launch_proof_query)
    }

    #[cfg(test)]
    fn run_query_with(
        &mut self,
        arguments: Vec<OsString>,
        query: &[u8],
        budget: &mut ItemBudget,
        cancel: Cancel,
        mut launch: impl FnMut(ProcessRequest, Instant) -> Result<ProcessRun, ProcessError>,
    ) -> Result<CheckedSolverRun, SolverRunError> {
        self.run_query_with_proof(arguments, query, budget, cancel, |request, deadline, _| {
            launch(request, deadline)
        })
    }

    #[implements("FR-045-AC-3", "FR-045-AC-8")]
    fn run_query_with_proof(
        &mut self,
        mut arguments: Vec<OsString>,
        query: &[u8],
        budget: &mut ItemBudget,
        cancel: Cancel,
        mut launch: impl FnMut(
            ProcessRequest,
            Instant,
            &ProofBudget,
        ) -> Result<ProcessRun, ProcessError>,
    ) -> Result<CheckedSolverRun, SolverRunError> {
        if let Some(status) = budget.shared_stop() {
            return Ok(CheckedSolverRun::stopped(status));
        }
        let Some(input_bytes) = NonZeroUsize::new(budget.input) else {
            return Ok(CheckedSolverRun::stopped(SolverStatus::StoppedAtInputLimit));
        };
        let excess_input = query.len() > input_bytes.get();
        if budget.capture_exhausted() {
            let status = if excess_input {
                SolverStatus::StoppedAtInputLimit
            } else {
                SolverStatus::StoppedAtOutputLimit
            };
            return Ok(CheckedSolverRun::stopped(status));
        }
        if !excess_input {
            budget.input -= query.len();
        }
        let steps = if self.tool == SolverTool::Cvc5 {
            Some(
                NonZeroU64::new(budget.query_limits.max_solver_steps).ok_or_else(|| {
                    ProcessError::Io {
                        phase: ProcessFailurePhase::Selection,
                        source: io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "solver step limit must be positive",
                        ),
                    }
                })?,
            )
        } else {
            None
        };
        if self.version.is_none() && !excess_input {
            match check_version(
                self.tool,
                self.executable,
                budget,
                input_bytes,
                &cancel,
                &mut launch,
            ) {
                Ok(version) => self.version = Some(version),
                Err(failure) => {
                    let mut refused = CheckedSolverRun::refused(
                        SolverRunError::Version(Box::new(failure)),
                        &cancel,
                    );
                    if let Some(status) = budget.shared_stop() {
                        refused.status = status;
                    }
                    return Ok(refused);
                }
            }
        }
        let version = self.version.clone();
        if let Some(status) = budget.shared_stop().or_else(|| {
            budget
                .capture_exhausted()
                .then_some(SolverStatus::StoppedAtOutputLimit)
        }) {
            let mut run = CheckedSolverRun::stopped(status);
            run.version = version;
            return Ok(run);
        }
        if let Some(steps) = steps {
            arguments.extend([
                format!("--rlimit-per={steps}").into(),
                "-o".into(),
                "incomplete".into(),
            ]);
        }
        let (deadline, query_deadline) = budget.query_deadline();
        let output_bytes = NonZeroUsize::new(budget.output).expect("capture admission was checked");
        let result = run_query_bytes_with(
            query,
            self.executable.to_owned(),
            arguments,
            budget.bounded_process(input_bytes, output_bytes, deadline),
            cancel.clone(),
            |request| launch(request, deadline, &budget.proof),
        );
        if let Err(SolverRunError::Process(error)) = &result {
            budget.charge_unrecorded_capture(error);
        }
        let mut run = classify_run(
            result,
            version,
            query_deadline,
            budget.query_limits,
            steps,
            &cancel,
        );
        if query_deadline
            && run
                .process
                .as_ref()
                .is_some_and(|process| matches!(process.outcome, ProcessOutcome::TimedOut))
        {
            budget.query_timed_out = true;
        }
        if let Some(process) = &mut run.process {
            if !budget.charge_output(process)
                && matches!(
                    process.outcome,
                    ProcessOutcome::Completed { success: true, .. }
                )
                && run.status != SolverStatus::Cancelled
            {
                run.status = SolverStatus::StoppedAtOutputLimit;
            }
        }
        if let Some(status) = budget.shared_stop() {
            run.status = status;
        }
        Ok(run)
    }
}

fn launch_proof_query(
    mut request: ProcessRequest,
    deadline: Instant,
    proof: &ProofBudget,
) -> Result<ProcessRun, ProcessError> {
    let interrupted = |_| ProcessError::Io {
        phase: ProcessFailurePhase::Selection,
        source: io::Error::from(io::ErrorKind::Interrupted),
    };
    // Both streams share the stated output allowance. The request holds its own input bytes.
    let transport = request
        .limits
        .output_bytes
        .get()
        .saturating_add(request.stdin.len());
    let _transport = proof
        .retain(filament_exact::length_amount(transport))
        .map_err(interrupted)?;
    let child = proof
        .child(request.limits.memory_bytes)
        .map_err(interrupted)?;
    request.limits.wall_clock = deadline.saturating_duration_since(Instant::now());
    child.run_process(request, &[])
}

#[implements("FR-045-AC-3", "FR-045-AC-8")]
fn classify_run(
    result: Result<(SolverStatus, ProcessRun), SolverRunError>,
    version: Option<ToolVersionSet>,
    query_deadline: bool,
    limits: SmtRunLimits,
    steps: Option<NonZeroU64>,
    cancel: &Cancel,
) -> CheckedSolverRun {
    let (mut status, process) = match result {
        Ok(result) => result,
        Err(error) => {
            return CheckedSolverRun {
                process: None,
                status: if cancel.cause().is_some() {
                    SolverStatus::Cancelled
                } else {
                    error.query_status()
                },
                version,
                process_error: Some(error),
            };
        }
    };
    if status == SolverStatus::MissingTool && version.is_some() {
        // Both probes succeeded. Losing the tool while launching the query is an execution fault.
        status = SolverStatus::ProcessFailed;
    } else if status == SolverStatus::StoppedAtWallClockLimit && query_deadline {
        status = SolverStatus::StoppedAtQueryTimeLimit {
            bound: limits.max_solver_time,
        };
    } else if let (SolverStatus::MalformedResponse, Some(steps)) = (status, steps) {
        if let Some((reason, result)) = cvc5_incomplete_response(&process) {
            status = result;
            if reason == b"RESOURCEOUT" {
                status = SolverStatus::StoppedAtStepLimit {
                    bound: steps.get(),
                    needed: None,
                };
            }
        }
    }
    if cancel.cause().is_some() {
        status = SolverStatus::Cancelled;
    }
    CheckedSolverRun {
        process: Some(process),
        status,
        version,
        process_error: None,
    }
}

#[implements("FR-045-AC-8")]
fn check_version(
    tool: SolverTool,
    executable: &Path,
    budget: &mut ItemBudget,
    input_bytes: NonZeroUsize,
    cancel: &Cancel,
    mut launch: impl FnMut(ProcessRequest, Instant, &ProofBudget) -> Result<ProcessRun, ProcessError>,
) -> Result<ToolVersionSet, VersionCheckError<SolverProbeError>> {
    let mut observation = || {
        let deadline = budget.proof.deadline();
        let output_bytes = NonZeroUsize::new(budget.output).ok_or(SolverProbeError::OutputLimit)?;
        let mut run = launch(
            ProcessRequest {
                executable: executable.to_owned(),
                arguments: vec![tool.version_switch().into()],
                stdin: Vec::new(),
                limits: budget.bounded_process(input_bytes, output_bytes, deadline),
                cancel: cancel.clone(),
            },
            deadline,
            &budget.proof,
        )
        .inspect_err(|error| budget.charge_unrecorded_capture(error))
        .map_err(SolverProbeError::Process)?;
        if budget.charge_output(&mut run)
            && matches!(run.outcome, ProcessOutcome::Completed { success: true, .. })
            && run.started
            && run.memory_enforcement_error.is_none()
        {
            if let Some(version) = run
                .stdout
                .as_deref()
                .and_then(|out| tool.observed_version(out))
            {
                return Ok(version);
            }
        }
        Err(SolverProbeError::Response(Box::new(run)))
    };
    let selected = select_supported_version(&tool.tested(), observation())?;
    confirm_selected_version(selected, observation())
}

fn captured_bytes(run: &ProcessRun) -> usize {
    run.stdout
        .as_ref()
        .map_or(0, Vec::len)
        .saturating_add(run.stderr.as_ref().map_or(0, Vec::len))
}

// In cvc5 1.4.2 `-o incomplete` writes this diagnostic to stdout before the answer.
// Only the qualified, successfully completed invocation may use it to establish a step stop.
fn cvc5_incomplete_response(process: &ProcessRun) -> Option<(&[u8], SolverStatus)> {
    if !matches!(
        process.outcome,
        ProcessOutcome::Completed { success: true, .. }
    ) || !process.started
        || process.memory_enforcement_error.is_some()
    {
        return None;
    }
    let mut lines = process
        .stdout
        .as_deref()?
        .trim_ascii_start()
        .splitn(2, |byte| *byte == b'\n');
    let reason = lines
        .next()?
        .trim_ascii_end()
        .strip_prefix(b"(incomplete ")?
        .strip_suffix(b")")?;
    if reason.is_empty()
        || !reason
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || *byte == b'_')
    {
        return None;
    }
    let status = parse_solver_status(lines.next()?);
    (status == SolverStatus::Unknown).then_some((reason, status))
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use filament_exact::CancelCause;
    use filament_process_runner::launch::CaptureStream;
    use fsl_analyze::provider::SmtToolUnavailable;
    use ix_trace_rs::trace;

    use super::*;
    use crate::routed::smt::provider::primary_tool_unavailable;

    fn run_checked_query_with(
        tool: SolverTool,
        executable: PathBuf,
        arguments: Vec<OsString>,
        query: &[u8],
        budget: &mut ItemBudget,
        cancel: Cancel,
        launch: impl FnMut(ProcessRequest, Instant) -> Result<ProcessRun, ProcessError>,
    ) -> Result<CheckedSolverRun, SolverRunError> {
        CheckedSolver::new(tool, &executable)
            .run_query_with(arguments, query, budget, cancel, launch)
    }

    const QUERY: &[u8] =
        b"(set-logic QF_LIA)\n(declare-const x Int)\n(assert (> x 0))\n(check-sat)\n";

    fn limits() -> SolverRunLimits {
        SolverRunLimits {
            process: ProcessLimits {
                input_bytes: NonZeroUsize::new(4096).unwrap(),
                output_bytes: NonZeroUsize::new(65536).unwrap(),
                wall_clock: Duration::from_secs(120),
                memory_bytes: None,
            },
            deadline: None,
            query: SmtRunLimits {
                max_solver_steps: 1,
                max_solver_time: 60,
            },
        }
    }

    fn completed(request: ProcessRequest, output: &[u8]) -> ProcessRun {
        ProcessRun {
            executable: request.executable,
            arguments: request.arguments,
            limits: request.limits,
            started: true,
            stdout: Some(output.to_vec()),
            stderr: None,
            memory_enforcement_error: None,
            proof_memory_ceiling: None,
            outcome: ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            },
        }
    }

    #[test]
    #[trace("FR-045-AC-3", "FR-045-AC-8", "FR-058-AC-11")]
    fn checked_tools_receive_the_identical_query_and_only_cvc5_gets_a_step_limit() {
        for (tool, version, args) in [
            (
                SolverTool::Cvc5,
                b"cvc5 1.4.2\n".as_slice(),
                vec!["--rlimit-per=1", "-o", "incomplete"],
            ),
            (SolverTool::Z3, b"Z3 version 4.16.0 - 64 bit\n", vec![]),
        ] {
            let mut calls = 0;
            let run = run_checked_query_with(
                tool,
                "/solver".into(),
                Vec::new(),
                QUERY,
                &mut ItemBudget::new(limits(), &Cancel::new()),
                Cancel::new(),
                |request, _| {
                    calls += 1;
                    assert_eq!(request.limits.memory_bytes, Some(PROOF_MEMORY_BYTES));
                    let output = if calls <= 2 {
                        assert_eq!(request.arguments, [tool.version_switch()]);
                        assert!(request.stdin.is_empty());
                        version
                    } else {
                        assert_eq!(request.arguments, args);
                        assert_eq!(request.stdin, QUERY);
                        b"sat\n"
                    };
                    Ok(completed(request, output))
                },
            )
            .unwrap();
            assert_eq!(calls, 3);
            assert_eq!(run.status, SolverStatus::Sat);
            assert_eq!(run.version, tool.tested().into_iter().next());
        }
    }

    #[test]
    #[trace("FR-045-AC-3", "FR-045-AC-8", "FR-058-AC-11")]
    fn changed_and_unlisted_tool_versions_prevent_a_query() {
        let observed = b"cvc5 9.9.9\n";
        for selection in [b"cvc5 1.4.2\n", observed] {
            let mut calls = 0;
            let limit = NonZeroU64::new(1_000_000).unwrap();
            let mut limits = limits();
            limits.process.memory_bytes = Some(limit);
            let mut budget = ItemBudget::new(limits, &Cancel::new());
            let result = run_checked_query_with(
                SolverTool::Cvc5,
                "/solver".into(),
                Vec::new(),
                QUERY,
                &mut budget,
                Cancel::new(),
                |request, _| {
                    calls += 1;
                    assert_eq!(request.limits.memory_bytes, Some(limit));
                    assert!(request.stdin.is_empty());
                    Ok(completed(
                        request,
                        if calls == 1 { selection } else { observed },
                    ))
                },
            );
            assert_eq!(calls, 2);
            let run = result.expect("the bounded version refusal retains its capture usage");
            let Some(error @ SolverRunError::Version(_)) = run.process_error else {
                panic!("expected version rejection")
            };
            assert_eq!(
                budget.output,
                limits.process.output_bytes.get() - selection.len() - observed.len()
            );
            let reported = primary_tool_unavailable(error.query_status(), None, None, Some(&error));
            if selection == observed {
                assert!(
                    matches!(reported, Some(SmtToolUnavailable::VersionUnlisted { observed_version }) if observed_version == "9.9.9")
                );
            } else {
                assert!(
                    matches!(reported, Some(SmtToolUnavailable::VersionMismatch { expected_version, observed_version }) if expected_version == "1.4.2" && observed_version == "9.9.9")
                );
            }
        }
    }

    #[test]
    #[trace("FR-045-AC-8", "FR-058-AC-11")]
    fn probe_stops_keep_tool_unavailability_and_shared_stops_distinct() {
        for (outcome, status) in [
            (
                ProcessOutcome::OutputOverLimit {
                    stream: CaptureStream::Stdout,
                },
                SolverStatus::MissingTool,
            ),
            (
                ProcessOutcome::MemoryEnforcementUnavailable {
                    detail: "missing scope".into(),
                },
                SolverStatus::MemoryEnforcementUnavailable,
            ),
            (
                ProcessOutcome::TimedOut,
                SolverStatus::StoppedAtWallClockLimit,
            ),
        ] {
            let mut calls = 0;
            let mut outcome = Some(outcome);
            let mut budget = ItemBudget::new(limits(), &Cancel::new());
            let result = run_checked_query_with(
                SolverTool::Cvc5,
                "/solver".into(),
                Vec::new(),
                QUERY,
                &mut budget,
                Cancel::new(),
                |request, _| {
                    calls += 1;
                    assert!(request.stdin.is_empty());
                    let mut process = completed(request, b"");
                    process.outcome = outcome.take().expect("one bounded probe");
                    Ok(process)
                },
            );
            let run = result.expect("the bounded version refusal retains its capture usage");
            let error = run
                .process_error
                .expect("the interrupted probe cannot admit execution");
            assert_eq!(calls, 1);
            assert_eq!(error.query_status(), status);
            if matches!(status, SolverStatus::MissingTool) {
                assert!(budget.capture_exhausted());
            }
        }
    }

    #[test]
    #[trace("FR-045-AC-3", "FR-058-AC-11")]
    fn query_time_and_shared_wall_clock_stops_keep_their_own_causes() {
        let original = Instant::now();
        let candidate = [
            (None, SolverStatus::StoppedAtQueryTimeLimit { bound: 60 }),
            (
                Some(original + Duration::from_secs(10)),
                SolverStatus::Cancelled,
            ),
        ];
        for (deadline, status) in candidate {
            let maximum = Duration::from_secs(if deadline.is_some() { 10 } else { 60 });
            let result = run_checked_query_with(
                SolverTool::Cvc5,
                "/solver".into(),
                Vec::new(),
                QUERY,
                &mut ItemBudget::new(
                    SolverRunLimits {
                        deadline,
                        ..limits()
                    },
                    &Cancel::new(),
                ),
                Cancel::new(),
                |request, _| {
                    if request.stdin.is_empty() {
                        assert!(request.limits.wall_clock <= Duration::from_secs(120));
                        return Ok(completed(request, b"cvc5 1.4.2\n"));
                    }
                    let mut process = completed(request, b"");
                    process.outcome = if deadline.is_some() {
                        ProcessOutcome::Cancelled {
                            source: CancelCause::Deadline,
                        }
                    } else {
                        ProcessOutcome::TimedOut
                    };
                    Ok(process)
                },
            )
            .unwrap();
            assert_eq!(result.status, status);
            let actual = result.process.unwrap().limits.wall_clock;
            assert!(!actual.is_zero() && actual <= maximum);
        }
    }

    #[test]
    #[trace("FR-045-AC-8", "FR-058-AC-11")]
    fn losing_a_tool_between_group_queries_retains_the_checked_version_and_run_failure() {
        let mut solver = CheckedSolver::new(SolverTool::Cvc5, Path::new("/solver"));
        let mut budget = ItemBudget::new(limits(), &Cancel::new());
        let mut probes = 0;
        let mut query_calls = 0;
        let mut launch = |request: ProcessRequest, _| {
            if request.stdin.is_empty() {
                probes += 1;
                return Ok(completed(request, b"cvc5 1.4.2\n"));
            }
            query_calls += 1;
            let mut process = completed(request, b"sat\n");
            if query_calls == 2 {
                process.started = false;
                process.stdout = None;
                process.outcome = ProcessOutcome::MissingTool;
            }
            Ok(process)
        };
        let first = solver
            .run_query_with(Vec::new(), QUERY, &mut budget, Cancel::new(), &mut launch)
            .unwrap();
        let second = solver
            .run_query_with(Vec::new(), QUERY, &mut budget, Cancel::new(), &mut launch)
            .unwrap();
        assert_eq!(probes, 2);
        assert_eq!(query_calls, 2);
        assert_eq!(first.status, SolverStatus::Sat);
        assert_eq!(second.status, SolverStatus::ProcessFailed);
        assert_eq!(first.version, SolverTool::Cvc5.tested().into_iter().next());
        assert_eq!(first.version, second.version);
        let process = second
            .process
            .expect("the failed query launch retains its recorded outcome");
        assert!(!process.started);
        assert!(matches!(process.outcome, ProcessOutcome::MissingTool));
        assert!(matches!(
            primary_tool_unavailable(second.status, Some(&process), second.version.as_ref(), None),
            Some(SmtToolUnavailable::ToolLost)
        ));
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn probes_and_failed_queries_spend_the_allowance_seen_by_the_other_tool() {
        const CVC5: &[u8] = b"cvc5 1.4.2\n";
        const Z3: &[u8] = b"Z3 version 4.16.0\n";
        const STDERR: &[u8] = b"query failed";
        let captures = [CVC5, CVC5, b"", Z3, Z3, b"sat\n"];
        let total_capture = captures.iter().map(|bytes| bytes.len()).sum::<usize>() + STDERR.len();
        for (next_status, extra_input, extra_output) in [
            (SolverStatus::StoppedAtInputLimit, 0, 1),
            (SolverStatus::StoppedAtOutputLimit, QUERY.len(), 0),
        ] {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut limits = limits();
            limits.deadline = Some(deadline);
            limits.process.input_bytes = NonZeroUsize::new(2 * QUERY.len() + extra_input).unwrap();
            limits.process.output_bytes = NonZeroUsize::new(total_capture + extra_output).unwrap();
            let mut budget = ItemBudget::new(limits, &Cancel::new());
            let mut primary = CheckedSolver::new(SolverTool::Cvc5, Path::new("/cvc5"));
            let mut alternate = CheckedSolver::new(SolverTool::Z3, Path::new("/z3"));
            let mut captured = 0;
            let mut launches = 0;
            let mut launch = |request: ProcessRequest, process_deadline| {
                assert_eq!(process_deadline, deadline);
                assert_eq!(
                    request.limits.output_bytes.get(),
                    total_capture + extra_output - captured
                );
                assert_eq!(
                    request.stdin.as_slice(),
                    if launches % 3 == 2 { QUERY } else { b"" }
                );
                let expected_input = if launches < 3 {
                    2 * QUERY.len()
                } else {
                    QUERY.len()
                } + extra_input;
                assert_eq!(request.limits.input_bytes.get(), expected_input);
                let output = captures[launches];
                captured += output.len();
                let mut run = completed(request, output);
                if launches == 2 {
                    captured += STDERR.len();
                    run.stderr = Some(STDERR.to_vec());
                    run.outcome = ProcessOutcome::Completed {
                        success: false,
                        exit_code: Some(1),
                        signal: None,
                    };
                }
                launches += 1;
                Ok(run)
            };
            let primary = primary
                .run_query_with(Vec::new(), QUERY, &mut budget, Cancel::new(), &mut launch)
                .unwrap();
            assert_eq!(primary.status, SolverStatus::ProcessFailed);
            let second = alternate
                .run_query_with(Vec::new(), QUERY, &mut budget, Cancel::new(), &mut launch)
                .unwrap();
            assert_eq!(second.status, SolverStatus::Sat);
            let stopped = alternate
                .run_query_with(Vec::new(), QUERY, &mut budget, Cancel::new(), |_, _| {
                    panic!("exhausted budget launched a continuation")
                })
                .unwrap();
            assert_eq!(stopped.status, next_status);
            assert!(stopped.process.is_none());
            assert_eq!(launches, 6);
        }
    }

    #[test]
    #[trace("FR-045-AC-3", "FR-045-AC-8")]
    fn only_a_qualified_resource_response_names_the_step_limit_and_cancel_wins() {
        for (output, cancel_now, expected_status) in [
            (
                b"(incomplete RESOURCEOUT)\nunknown\n".as_slice(),
                false,
                SolverStatus::StoppedAtStepLimit {
                    bound: 1,
                    needed: None,
                },
            ),
            (b"unknown\n", false, SolverStatus::Unknown),
            (
                b"(incomplete RESOURCEOUT)\nsat\n",
                false,
                SolverStatus::MalformedResponse,
            ),
            (
                b"(incomplete RESOURCEOUT)\nunknown\n",
                true,
                SolverStatus::Cancelled,
            ),
        ] {
            let cancel = Cancel::new();
            let run = run_checked_query_with(
                SolverTool::Cvc5,
                "/solver".into(),
                Vec::new(),
                QUERY,
                &mut ItemBudget::new(limits(), &cancel),
                cancel.clone(),
                |request, _| {
                    if request.stdin.is_empty() {
                        return Ok(completed(request, b"cvc5 1.4.2\n"));
                    }
                    if cancel_now {
                        cancel.cancel(CancelCause::Requested);
                    }
                    Ok(completed(request, output))
                },
            )
            .unwrap();
            assert_eq!(run.status, expected_status);
        }
    }

    #[test]
    #[ignore = "requires qualified cvc5 and Z3 binaries and hard process-group memory enforcement"]
    #[trace("FR-045-AC-3", "FR-045-AC-8", "FR-058-AC-11")]
    fn live_solver_shared_limits_keep_cvc5_resource_stop_distinct_from_z3_sat() {
        let cvc5 =
            PathBuf::from(std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN"));
        let z3 = PathBuf::from(std::env::var_os("FILAMENT_Z3_BIN").expect("set FILAMENT_Z3_BIN"));
        let mut budget = ItemBudget::new(limits(), &Cancel::new());
        let primary = CheckedSolver::new(SolverTool::Cvc5, &cvc5)
            .run_query(
                vec!["--lang=smt2".into()],
                QUERY,
                &mut budget,
                Cancel::new(),
            )
            .unwrap();
        assert_eq!(
            primary.version,
            SolverTool::Cvc5.tested().into_iter().next()
        );
        assert_eq!(
            primary.status,
            SolverStatus::StoppedAtStepLimit {
                bound: 1,
                needed: None
            }
        );
        assert_eq!(
            primary.process.unwrap().limits.memory_bytes,
            NonZeroU64::new(
                PROOF_MEMORY_BYTES.get()
                    - limits().process.output_bytes.get() as u64
                    - QUERY.len() as u64
            )
        );
        let alternate = CheckedSolver::new(SolverTool::Z3, &z3)
            .run_query(
                vec!["-in".into(), "-smt2".into()],
                QUERY,
                &mut budget,
                Cancel::new(),
            )
            .unwrap();
        assert_eq!(alternate.status, SolverStatus::Sat);
        assert_eq!(
            alternate.version,
            SolverTool::Z3.tested().into_iter().next()
        );
        assert_eq!(
            alternate.process.unwrap().limits.memory_bytes,
            NonZeroU64::new(
                PROOF_MEMORY_BYTES.get()
                    - limits().process.output_bytes.get() as u64
                    - QUERY.len() as u64
            )
        );
    }
}
