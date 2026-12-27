//! Bounded cvc5 invocations for FSL's authored induction selections.

use std::ffi::OsString;
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Instant;

use filament_exact::{Cancel, Stop};
use filament_process_runner::process::{ProcessOutcome, ProcessRun};
use filament_process_runner::version::ToolVersionSet;
use fsl_analyze::provider::{
    InductionEncodingRefusal, InductionEvidenceRefusal, InductionInvocation,
    InductionInvocationEvidence, InductionQueries, InductionQueryPart, InductionSelection,
    ProviderAnswer, ProviderRequest, SmtToolUnavailable,
};
use fsl_eval::context::EvalContext;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionFailure};
use fsl_replay_base::limits::SmtRunLimits;
use ix_trace_rs::implements;

use super::execution::{
    captured_bytes, CheckedSolver, CheckedSolverRun, SolverRunLimits, SolverTool,
};
use super::provider::{primary_tool_unavailable, retain_primary_tool, tool_availability_answer};
use super::scalar::ScalarSmtSolverSelection;
use super::z3::{run_z3_cross_check_using, single_cross_check, Z3QueryResult, Z3SolverSelection};
use super::{captured_alethe_proof, next_attempt, ProcessLimits, SolverRunError, SolverStatus};

/// One shared allowance for a selected item's grouped and witness invocations.
pub(super) struct ItemBudget {
    initial: ProcessLimits,
    deadline: Instant,
    input: usize,
    output: usize,
    query_limits: SmtRunLimits,
}

impl ItemBudget {
    pub(super) fn new(limits: SolverRunLimits) -> Self {
        let initial = limits.process;
        let started = Instant::now();
        let deadline = match (started.checked_add(initial.wall_clock), limits.deadline) {
            (Some(item), Some(request)) => item.min(request),
            (Some(item), None) => item,
            (None, Some(request)) => request,
            (None, None) => started,
        };
        Self {
            initial,
            deadline,
            input: initial.input_bytes.get(),
            output: initial.output_bytes.get(),
            query_limits: limits.query,
        }
    }

    fn remaining_wall_clock(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    fn check_time(&self, cancel: &Cancel) -> Result<std::time::Duration, SolverStatus> {
        if cancel.cause().is_some() {
            return Err(SolverStatus::Cancelled);
        }
        let wall_clock = self.remaining_wall_clock();
        if wall_clock.is_zero() {
            return Err(SolverStatus::StoppedAtWallClockLimit);
        }
        Ok(wall_clock)
    }

    #[implements("FR-058-AC-10")]
    fn admit(&mut self, input_len: usize, cancel: &Cancel) -> Result<ProcessLimits, SolverStatus> {
        let wall_clock = self.check_time(cancel)?;
        let input_bytes = NonZeroUsize::new(self.input)
            .filter(|left| input_len <= left.get())
            .ok_or(SolverStatus::StoppedAtInputLimit)?;
        let output_bytes =
            NonZeroUsize::new(self.output).ok_or(SolverStatus::StoppedAtOutputLimit)?;
        self.input -= input_len;
        Ok(ProcessLimits {
            input_bytes,
            output_bytes,
            wall_clock,
            ..self.initial
        })
    }

    #[implements("FR-058-AC-10")]
    fn charge_output(&mut self, run: &mut ProcessRun, status: SolverStatus) -> SolverStatus {
        if matches!(run.outcome, ProcessOutcome::OutputOverLimit { .. }) {
            self.output = 0;
            return status;
        }
        let size = captured_bytes(run);
        if size <= self.output {
            self.output -= size;
            return status;
        }
        self.output = 0;
        run.stdout = None;
        run.stderr = None;
        if matches!(run.outcome, ProcessOutcome::Completed { success: true, .. }) {
            SolverStatus::StoppedAtOutputLimit
        } else {
            status
        }
    }
}

/// The process evidence captured for the exact token FSL issued for this attempt.
struct Execution<'s, 'r> {
    invocation: InductionInvocation<'s, 'r>,
    child: CheckedSolverRun,
}

impl InductionInvocationEvidence for Execution<'_, '_> {
    fn invocation(&self) -> &InductionInvocation<'_, '_> {
        &self.invocation
    }

    fn status(&self) -> SolverStatus {
        self.child.status
    }

    fn stdout(&self) -> Option<&[u8]> {
        self.child.process.as_ref()?.stdout.as_deref()
    }

    fn model(&self) -> Option<&[u8]> {
        (self.status() == SolverStatus::Sat)
            .then(|| self.stdout())
            .flatten()
    }

    fn proof(&self) -> Option<&[u8]> {
        if self.status() != SolverStatus::Unsat || !proof_part(self.invocation.part()) {
            return None;
        }
        captured_alethe_proof(self.stdout()?).ok().flatten()
    }
}

/// Execute one already-associated query. FSL owns the grouping and accepts the artifacts.
#[implements("FR-058-AC-9", "FR-058-AC-10")]
fn run<'s, 'r>(
    solver: &mut CheckedSolver<'_>,
    invocation: InductionInvocation<'s, 'r>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> Execution<'s, 'r> {
    let child = run_part(
        solver,
        invocation.query_bytes(),
        proof_part(invocation.part()),
        budget,
        cancel,
    );
    Execution { invocation, child }
}

/// Settle a selected induction using FSL's exact queries and evidence owners.
#[implements("FR-058-AC-9", "FR-058-AC-10")]
pub(super) fn settle(
    request: &ProviderRequest<'_>,
    selection: &InductionSelection<'_, '_>,
    solver: &ScalarSmtSolverSelection,
    z3: Option<&Z3SolverSelection>,
    mut budget: ItemBudget,
    encoding_limits: &crate::replay::SmtEncodingLimits,
    cancel: &Cancel,
    output_admission: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
    if let Err(status) = budget.check_time(cancel) {
        return Ok(solver_answer(selection, status, cancel));
    }
    let queries = match selection.encode(encoding_limits, output_admission, exec) {
        Ok(queries) => queries,
        Err(InductionEncodingRefusal::OutputAdmission(failure)) => return Err(failure),
        Err(InductionEncodingRefusal::Stopped(stop)) => {
            return Ok(selection.stopped_answer(stop).ok())
        }
        Err(refusal) => return Ok(selection.unsupported_answer(&refusal).ok()),
    };
    let mut primary = PrimaryEvidence::default();
    let Some(mut answer) = settle_primary(
        selection,
        solver,
        &queries,
        &mut budget,
        cancel,
        output_admission,
        exec,
        &mut primary,
    )?
    else {
        return Ok(None);
    };
    let (comparison, comparison_stop) =
        if primary.shared_stop.is_some() || (primary.unavailable.is_some() && budget.output == 0) {
            (single_cross_check(None), None)
        } else {
            match attach_comparison(
                selection,
                &mut answer,
                &queries,
                z3,
                &mut budget,
                cancel,
                &primary.attempts,
            ) {
                Ok(comparison) => comparison,
                Err(error) => return settle_evidence(selection, Err(error), exec),
            }
        };
    if let Some(stop) = budget.check_time(cancel).err().or(comparison_stop) {
        let mut answer = solver_answer(selection, stop, cancel);
        if let Some(answer) = &mut answer {
            if let Err(error) = retain_primary_tool(answer, primary.version.as_ref()) {
                return settle_evidence(selection, Err(error.into()), exec);
            }
        }
        return Ok(answer);
    }
    if let Some(cause) = primary.unavailable {
        if let Ok(refusal) = tool_availability_answer(
            request,
            selection.request_index(),
            cause,
            comparison,
            primary.version.as_ref(),
        ) {
            return Ok(Some(refusal));
        }
    }
    if let Err(error) = retain_primary_tool(&mut answer, primary.version.as_ref()) {
        return settle_evidence(selection, Err(error.into()), exec);
    }
    Ok(Some(answer))
}

#[derive(Default)]
struct PrimaryEvidence {
    attempts: Vec<NonZeroU64>,
    version: Option<ToolVersionSet>,
    unavailable: Option<SmtToolUnavailable>,
    shared_stop: Option<SolverStatus>,
}

impl PrimaryEvidence {
    fn record(&mut self, run: &Execution<'_, '_>) {
        self.attempts.push(run.invocation.attempt());
        self.shared_stop = self
            .shared_stop
            .or_else(|| shared_solver_stop(run.status()));
        if self.unavailable.is_none() {
            self.unavailable = primary_tool_unavailable(
                run.status(),
                run.child.process.as_ref(),
                run.child.version.as_ref(),
                run.child.process_error.as_ref(),
            );
        }
        if self.version.is_none() && run.child.process.as_ref().is_some_and(|run| run.started) {
            self.version.clone_from(&run.child.version);
        }
    }
}

fn shared_solver_stop(status: SolverStatus) -> Option<SolverStatus> {
    matches!(
        status,
        SolverStatus::StoppedAtInputLimit
            | SolverStatus::StoppedAtOutputLimit
            | SolverStatus::StoppedAtWallClockLimit
            | SolverStatus::Cancelled
    )
    .then_some(status)
}

fn settle_primary(
    selection: &InductionSelection<'_, '_>,
    solver: &ScalarSmtSolverSelection,
    queries: &InductionQueries,
    budget: &mut ItemBudget,
    cancel: &Cancel,
    output_admission: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
    primary: &mut PrimaryEvidence,
) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
    let mut proofs = [None, None];
    let mut solver = CheckedSolver::new(SolverTool::Cvc5, &solver.executable);
    for (slot, (part, witness_part)) in proofs.iter_mut().zip([
        (InductionQueryPart::Base, InductionQueryPart::BaseWitness),
        (InductionQueryPart::Step, InductionQueryPart::StepWitness),
    ]) {
        let result = match run_pair(part, witness_part, Execution::status, |part| {
            let execution = invoke(selection, queries, part, &mut solver, budget, cancel)?;
            primary.record(&execution);
            Ok(execution)
        }) {
            Ok(result) => result,
            Err(refusal) => return refusal.answer(selection, exec),
        };
        match result {
            PartEvidence::Proof(execution) => *slot = Some(execution),
            PartEvidence::Witness(witness) => {
                if let Err(status) = budget.check_time(cancel) {
                    return Ok(solver_answer(selection, status, cancel));
                }
                let result = selection.witness_answer(queries, &witness, exec);
                if result.is_ok() {
                    if let Err(status) = budget.check_time(cancel) {
                        return Ok(solver_answer(selection, status, cancel));
                    }
                }
                return settle_evidence(selection, result, exec);
            }
            PartEvidence::NoWitness => {}
            PartEvidence::Refused(status) => return Ok(solver_answer(selection, status, cancel)),
        }
    }
    if let Err(status) = budget.check_time(cancel) {
        return Ok(solver_answer(selection, status, cancel));
    }
    match proofs {
        [Some(base), Some(step)] => {
            let result = selection.certified_answer(queries, &base, &step, output_admission, exec);
            if result.is_ok() {
                if let Err(status) = budget.check_time(cancel) {
                    return Ok(solver_answer(selection, status, cancel));
                }
            }
            settle_evidence(selection, result, exec)
        }
        _ => Ok(selection.inconclusive_answer().ok()),
    }
}

fn attach_comparison(
    selection: &InductionSelection<'_, '_>,
    answer: &mut ProviderAnswer,
    queries: &InductionQueries,
    z3: Option<&Z3SolverSelection>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
    primary_attempts: &[NonZeroU64],
) -> Result<(crate::replay::CrossCheckRun, Option<SolverStatus>), InductionEvidenceRefusal> {
    let encoded = [InductionQueryPart::Base, InductionQueryPart::Step]
        .map(|part| (part, queries.bytes(part).to_vec()));
    let comparison = run_z3_cross_check_using(&encoded, z3, |solver, arguments, query| {
        run_budgeted_query(solver, arguments.to_vec(), query, budget, cancel)
    });
    if let Some(status) = comparison.queries.iter().find_map(|run| {
        if matches!(run.process_error.as_ref(), Some(SolverRunError::Version(_))) {
            None
        } else {
            shared_solver_stop(run.status)
        }
    }) {
        return Ok((comparison.run, Some(status)));
    }
    let secondary = comparison
        .queries
        .iter()
        .map(|run| {
            let invocation = selection.invocation(queries, run.kind, run.attempt)?;
            if invocation.query_bytes() != run.query_bytes {
                return Err(InductionEvidenceRefusal::Association);
            }
            Ok(SecondaryExecution { invocation, run })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let evidence = secondary
        .iter()
        .map(|run| run as &dyn InductionInvocationEvidence)
        .collect::<Vec<_>>();
    selection.attach_cross_check(
        queries,
        answer,
        primary_attempts,
        &evidence,
        comparison.run.clone(),
    )?;
    Ok((comparison.run, None))
}

struct SecondaryExecution<'selection, 'request, 'run> {
    invocation: InductionInvocation<'selection, 'request>,
    run: &'run Z3QueryResult<InductionQueryPart>,
}

impl InductionInvocationEvidence for SecondaryExecution<'_, '_, '_> {
    fn invocation(&self) -> &InductionInvocation<'_, '_> {
        &self.invocation
    }

    fn status(&self) -> SolverStatus {
        self.run.status
    }

    fn stdout(&self) -> Option<&[u8]> {
        self.run.process.as_ref()?.stdout.as_deref()
    }

    fn model(&self) -> Option<&[u8]> {
        None
    }

    fn proof(&self) -> Option<&[u8]> {
        None
    }
}

enum PartEvidence<T> {
    Proof(T),
    Witness(T),
    NoWitness,
    Refused(SolverStatus),
}

#[implements("FR-058-AC-9")]
fn run_pair<T>(
    grouped: InductionQueryPart,
    dedicated: InductionQueryPart,
    status: impl Fn(&T) -> SolverStatus,
    mut run: impl FnMut(InductionQueryPart) -> Result<T, InvocationRefusal>,
) -> Result<PartEvidence<T>, InvocationRefusal> {
    let grouped_result = run(grouped)?;
    Ok(match status(&grouped_result) {
        SolverStatus::Unsat => PartEvidence::Proof(grouped_result),
        SolverStatus::Sat => {
            drop(grouped_result);
            let witness = run(dedicated)?;
            match status(&witness) {
                SolverStatus::Sat => PartEvidence::Witness(witness),
                SolverStatus::Unsat => PartEvidence::NoWitness,
                other => PartEvidence::Refused(other),
            }
        }
        other => PartEvidence::Refused(other),
    })
}

fn invoke<'s, 'r>(
    selection: &InductionSelection<'s, 'r>,
    queries: &InductionQueries,
    part: InductionQueryPart,
    solver: &mut CheckedSolver<'_>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> Result<Execution<'s, 'r>, InvocationRefusal> {
    let attempt = next_attempt().map_err(|_| InvocationRefusal::Attempt)?;
    let invocation = selection
        .invocation(queries, part, attempt)
        .map_err(InvocationRefusal::Selection)?;
    Ok(run(solver, invocation, budget, cancel))
}

enum InvocationRefusal {
    Attempt,
    Selection(InductionEvidenceRefusal),
}

impl InvocationRefusal {
    fn answer(
        self,
        selection: &InductionSelection<'_, '_>,
        exec: &EvalContext<'_>,
    ) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
        match self {
            Self::Attempt => Ok(selection
                .solver_refusal_answer(SolverStatus::ProcessFailed)
                .ok()),
            Self::Selection(refusal) => settle_evidence(selection, Err(refusal), exec),
        }
    }
}

fn settle_evidence(
    selection: &InductionSelection<'_, '_>,
    result: Result<ProviderAnswer, InductionEvidenceRefusal>,
    exec: &EvalContext<'_>,
) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
    let result = result.or_else(|refusal| selection.evidence_refusal_answer(refusal, exec));
    match result {
        Ok(answer) => Ok(Some(answer)),
        Err(
            InductionEvidenceRefusal::OutputAdmission(failure)
            | InductionEvidenceRefusal::Encoding(InductionEncodingRefusal::OutputAdmission(failure)),
        ) => Err(failure),
        Err(InductionEvidenceRefusal::Stopped(stop)) => Ok(selection.stopped_answer(stop).ok()),
        Err(_) => Ok(None),
    }
}

fn proof_part(part: InductionQueryPart) -> bool {
    matches!(part, InductionQueryPart::Base | InductionQueryPart::Step)
}

fn solver_answer(
    selection: &InductionSelection<'_, '_>,
    status: SolverStatus,
    cancel: &Cancel,
) -> Option<ProviderAnswer> {
    match caller_stop(status, cancel) {
        Some(stop) => selection.stopped_answer(stop),
        None => selection.solver_refusal_answer(status),
    }
    .ok()
}

fn caller_stop(status: SolverStatus, cancel: &Cancel) -> Option<Stop> {
    if status == SolverStatus::Cancelled {
        cancel.cause().map(|cause| Stop::Cancelled { cause })
    } else {
        None
    }
}

fn run_part(
    solver: &mut CheckedSolver<'_>,
    query: &[u8],
    proof: bool,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> CheckedSolverRun {
    let mut arguments = ["--lang=smt2", "--produce-models", "--dump-models"]
        .map(OsString::from)
        .to_vec();
    if proof {
        arguments.extend(
            [
                "--produce-proofs",
                "--dump-proofs",
                "--proof-format-mode=alethe",
                "--proof-granularity=dsl-rewrite-strict",
            ]
            .map(OsString::from),
        );
    }
    run_budgeted_query(solver, arguments, query, budget, cancel)
}

fn run_budgeted_query(
    solver: &mut CheckedSolver<'_>,
    arguments: Vec<OsString>,
    query: &[u8],
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> CheckedSolverRun {
    let limits = match budget.admit(query.len(), cancel) {
        Ok(limits) => limits,
        Err(status) => return CheckedSolverRun::stopped(status),
    };
    let mut child = solver
        .run_query(
            arguments,
            query,
            SolverRunLimits {
                process: limits,
                deadline: Some(budget.deadline),
                query: budget.query_limits,
            },
            cancel.clone(),
        )
        .unwrap_or_else(|error| CheckedSolverRun::refused(error, cancel));
    budget.output = budget.output.saturating_sub(child.probe_output_bytes);
    if let Some(process) = &mut child.process {
        child.status = budget.charge_output(process, child.status);
    }
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use std::path::PathBuf;
    use std::time::Duration;

    fn test_limits(process: ProcessLimits, deadline: Option<Instant>) -> SolverRunLimits {
        SolverRunLimits {
            process,
            deadline,
            query: SmtRunLimits::default(),
        }
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn exhausted_primary_capture_prevents_the_alternate_probe_and_query() {
        let mut budget = ItemBudget::new(test_limits(limits(), None));
        let mut primary = completed(b"0123456789", b"");
        assert_eq!(
            budget.charge_output(&mut primary, SolverStatus::Unsat),
            SolverStatus::Unsat
        );
        let z3 = Z3SolverSelection {
            executable: "/unused/z3".into(),
            arguments: Vec::new(),
        };
        let queries = [(InductionQueryPart::Base, b"base".to_vec())];
        let cancel = Cancel::new();
        let comparison =
            run_z3_cross_check_using(&queries, Some(&z3), |solver, arguments, query| {
                run_budgeted_query(solver, arguments.to_vec(), query, &mut budget, &cancel)
            });
        let [attempt] = comparison.queries.as_slice() else {
            panic!("expected one refused query")
        };
        assert_eq!(attempt.status, SolverStatus::StoppedAtOutputLimit);
        assert!(attempt.process.is_none() && attempt.process_error.is_none());
        assert_eq!(budget.output, 0);
    }

    fn limits() -> ProcessLimits {
        ProcessLimits {
            input_bytes: NonZeroUsize::new(10).unwrap(),
            output_bytes: NonZeroUsize::new(10).unwrap(),
            wall_clock: Duration::from_secs(60),
            memory_bytes: None,
        }
    }

    fn completed(stdout: &[u8], stderr: &[u8]) -> ProcessRun {
        ProcessRun {
            executable: PathBuf::from("/unused/cvc5"),
            arguments: Vec::new(),
            limits: limits(),
            started: true,
            stdout: Some(stdout.to_vec()),
            stderr: Some(stderr.to_vec()),
            memory_enforcement_error: None,
            outcome: ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            },
        }
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn grouped_and_witness_parts_spend_the_same_input_and_output_allowances() {
        let mut budget = ItemBudget::new(test_limits(limits(), None));
        let cancel = Cancel::new();
        assert_eq!(budget.admit(6, &cancel).unwrap().input_bytes.get(), 10);
        assert_eq!(
            budget.charge_output(&mut completed(b"sat\n", b"!"), SolverStatus::Sat),
            SolverStatus::Sat
        );
        let next = budget.admit(3, &cancel).unwrap();
        assert_eq!(next.input_bytes.get(), 4);
        assert_eq!(next.output_bytes.get(), 5);
        let mut excess = completed(b"sat\n", b"!!");
        assert_eq!(
            budget.charge_output(&mut excess, SolverStatus::Sat),
            SolverStatus::StoppedAtOutputLimit
        );
        assert!(excess.stdout.is_none() && excess.stderr.is_none());

        let executable = PathBuf::from("/unused/cvc5");
        let mut solver = CheckedSolver::new(SolverTool::Cvc5, &executable);
        let input_stopped = run_part(&mut solver, b"query", false, &mut budget, &cancel);
        assert_eq!(input_stopped.status, SolverStatus::StoppedAtInputLimit);
        assert!(input_stopped.process.is_none());
        let output_stopped = run_part(&mut solver, b"x", false, &mut budget, &cancel);
        assert_eq!(output_stopped.status, SolverStatus::StoppedAtOutputLimit);
        assert!(output_stopped.process.is_none());
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn later_real_capture_receives_only_the_previous_attempts_remainder() {
        use filament_process_runner::process::{run_bounded_process_until, ProcessRequest};
        let limit = limits();
        let cancel = Cancel::new();
        let mut budget = ItemBudget::new(test_limits(limit, None));
        let launch = |limits, deadline| {
            run_bounded_process_until(
                ProcessRequest {
                    executable: "/bin/sh".into(),
                    arguments: ["-c", "printf 123; printf 456 >&2"]
                        .map(OsString::from)
                        .into(),
                    stdin: Vec::new(),
                    limits,
                    cancel: cancel.clone(),
                },
                deadline,
            )
            .unwrap()
        };
        let deadline = budget.deadline;
        let mut grouped = launch(budget.admit(1, &cancel).unwrap(), deadline);
        assert!(matches!(
            grouped.outcome,
            ProcessOutcome::Completed { success: true, .. }
        ));
        budget.charge_output(&mut grouped, SolverStatus::Sat);
        let limits = budget.admit(1, &cancel).unwrap();
        assert_eq!(limits.output_bytes.get(), 4);
        assert_eq!(budget.deadline, deadline);
        let witness = launch(limits, budget.deadline);
        assert!(matches!(
            witness.outcome,
            ProcessOutcome::OutputOverLimit { .. }
        ));
        assert_eq!(
            witness.stdout.unwrap().len() + witness.stderr.unwrap().len(),
            4
        );
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn the_request_deadline_and_cancellation_precede_the_next_part() {
        let mut budget = ItemBudget::new(test_limits(limits(), Some(Instant::now())));
        let cancel = Cancel::new();
        assert_eq!(
            budget.admit(1, &cancel),
            Err(SolverStatus::StoppedAtWallClockLimit)
        );
        cancel.cancel(filament_exact::CancelCause::Requested);
        assert_eq!(budget.admit(1, &cancel), Err(SolverStatus::Cancelled));
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn caller_deadline_cancellation_keeps_the_original_exact_cause() {
        let cancel = Cancel::new();
        cancel.cancel(filament_exact::CancelCause::Deadline);
        assert_eq!(
            caller_stop(SolverStatus::Cancelled, &cancel),
            Some(Stop::Cancelled {
                cause: filament_exact::CancelCause::Deadline
            }),
        );
    }

    #[test]
    #[trace("FR-058-AC-9", "FR-1064-AC-13")]
    fn a_structural_grouped_model_is_discarded_and_only_the_step_search_supplies_a_witness() {
        use InductionQueryPart::{Step, StepWitness};
        let mut launched = Vec::new();
        let result = run_pair(
            Step,
            StepWitness,
            |(status, _)| *status,
            |part| {
                launched.push(part);
                match part {
                    Step => Ok((SolverStatus::Sat, [0, 1])),
                    StepWitness => Ok((SolverStatus::Sat, [2, 3])),
                    _ => panic!("unexpected role {part:?}"),
                }
            },
        );
        assert_eq!(launched, [Step, StepWitness]);
        assert!(matches!(
            result,
            Ok(PartEvidence::Witness((SolverStatus::Sat, [2, 3])))
        ));
    }
}
