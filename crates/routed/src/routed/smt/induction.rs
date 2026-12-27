//! Bounded cvc5 invocations for FSL's authored induction selections.

use std::ffi::OsString;
use std::num::NonZeroU64;

use filament_exact::{Cancel, Stop};
use filament_process_runner::version::ToolVersionSet;
use fsl_analyze::provider::{
    InductionEncodingRefusal, InductionEvidenceRefusal, InductionInvocation,
    InductionInvocationEvidence, InductionQueries, InductionQueryPart, InductionSelection,
    ProviderAnswer, ProviderRequest, SmtToolUnavailable,
};
use fsl_eval::context::EvalContext;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionFailure};
use ix_trace_rs::implements;

use super::execution::{CheckedSolver, CheckedSolverRun, ItemBudget, SolverTool};
use super::provider::{
    primary_tool_unavailable, retain_primary_tool, tool_availability_answer, SolverGroup,
};
use super::scalar::ScalarSmtSolverSelection;
use super::z3::{
    run_z3_cross_check_with_budget, single_cross_check, Z3CrossCheckResult, Z3QueryResult,
};
use super::{captured_alethe_proof, next_attempt, SolverRunError, SolverStatus};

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
#[implements("FR-058-AC-9", "FR-058-AC-10", "FR-058-AC-11")]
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
    group: SolverGroup<'_>,
    encoding_limits: &crate::replay::SmtEncodingLimits,
    output_admission: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
    let SolverGroup {
        primary: solver,
        z3,
        budget,
        cancel,
        cross_check_tool,
    } = group;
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
        budget,
        cancel,
        output_admission,
        exec,
        &mut primary,
    )?
    else {
        return Ok(None);
    };
    let (comparison, comparison_stop) = if primary.shared_stop.is_some()
        || (primary.unavailable.is_some() && budget.capture_exhausted())
    {
        (single_cross_check(None), None)
    } else {
        let encoded = [InductionQueryPart::Base, InductionQueryPart::Step]
            .map(|part| (part, queries.bytes(part).to_vec()));
        let comparison = run_z3_cross_check_with_budget(&encoded, z3, budget, cancel);
        match comparison.checked_tool() {
            Ok(tool) => *cross_check_tool = tool,
            Err(error) => return settle_evidence(selection, Err(error.into()), exec),
        }
        match attach_comparison(
            selection,
            &mut answer,
            &queries,
            comparison,
            &primary.attempts,
        ) {
            Ok(comparison) => comparison,
            Err(error) => return settle_evidence(selection, Err(error), exec),
        }
    };
    if let Some(stop) = budget
        .shared_stop(cancel)
        .or(comparison_stop.filter(|_| !primary.reached_step_limit))
    {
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
    reached_step_limit: bool,
}

impl PrimaryEvidence {
    fn record(&mut self, run: &Execution<'_, '_>) {
        self.attempts.push(run.invocation.attempt());
        self.shared_stop = self
            .shared_stop
            .or_else(|| shared_solver_stop(run.status()));
        self.reached_step_limit |= matches!(run.status(), SolverStatus::StoppedAtStepLimit { .. });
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
    comparison: Z3CrossCheckResult<InductionQueryPart>,
    primary_attempts: &[NonZeroU64],
) -> Result<(crate::replay::CrossCheckRun, Option<SolverStatus>), InductionEvidenceRefusal> {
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
    solver
        .run_query(arguments, query, budget, cancel.clone())
        .unwrap_or_else(|error| CheckedSolverRun::refused(error, cancel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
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
