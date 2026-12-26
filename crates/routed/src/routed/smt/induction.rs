//! Bounded cvc5 invocations for FSL's authored induction selections.

use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::time::Instant;

use filament_exact::Cancel;
use filament_process_runner::process::{ProcessOutcome, ProcessRun};
use fsl_analyze::provider::{
    InductionEncodingRefusal, InductionEvidenceRefusal, InductionInvocation,
    InductionInvocationEvidence, InductionQueries, InductionQueryPart, InductionSelection,
    ProviderAnswer,
};
use fsl_eval::context::EvalContext;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionFailure};
use ix_trace_rs::implements;

use super::scalar::ScalarSmtSolverSelection;
use super::{captured_alethe_proof, next_attempt, run_query_bytes, ProcessLimits, SolverStatus};

/// One shared allowance for a selected item's grouped and witness invocations.
pub(super) struct ItemBudget {
    initial: ProcessLimits,
    started: Instant,
    request_deadline: Option<Instant>,
    input: usize,
    output: usize,
}

impl ItemBudget {
    pub(super) fn new(initial: ProcessLimits, request_deadline: Option<Instant>) -> Self {
        Self {
            initial,
            started: Instant::now(),
            request_deadline,
            input: initial.input_bytes.get(),
            output: initial.output_bytes.get(),
        }
    }

    fn remaining_wall_clock(&self) -> std::time::Duration {
        let remaining = self
            .initial
            .wall_clock
            .saturating_sub(self.started.elapsed());
        self.request_deadline.map_or(remaining, |deadline| {
            remaining.min(deadline.saturating_duration_since(Instant::now()))
        })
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
        let size = run
            .stdout
            .as_ref()
            .map_or(0, Vec::len)
            .saturating_add(run.stderr.as_ref().map_or(0, Vec::len));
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
    status: SolverStatus,
    process: Option<ProcessRun>,
}

impl InductionInvocationEvidence for Execution<'_, '_> {
    fn invocation(&self) -> &InductionInvocation<'_, '_> {
        &self.invocation
    }

    fn status(&self) -> SolverStatus {
        self.status
    }

    fn stdout(&self) -> Option<&[u8]> {
        self.process.as_ref()?.stdout.as_deref()
    }

    fn model(&self) -> Option<&[u8]> {
        (self.status == SolverStatus::Sat)
            .then(|| self.stdout())
            .flatten()
    }

    fn proof(&self) -> Option<&[u8]> {
        if self.status != SolverStatus::Unsat || !proof_part(self.invocation.part()) {
            return None;
        }
        captured_alethe_proof(self.stdout()?).ok().flatten()
    }
}

/// Execute one already-associated query. FSL owns the grouping and accepts the artifacts.
#[implements("FR-058-AC-9", "FR-058-AC-10")]
fn run<'s, 'r>(
    solver: &ScalarSmtSolverSelection,
    invocation: InductionInvocation<'s, 'r>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> Execution<'s, 'r> {
    let (status, process) = run_part(
        solver,
        invocation.query_bytes(),
        proof_part(invocation.part()),
        budget,
        cancel,
    );
    Execution {
        invocation,
        status,
        process,
    }
}

/// Settle a selected induction using FSL's exact queries and evidence owners.
#[implements("FR-058-AC-9", "FR-058-AC-10")]
pub(super) fn settle(
    selection: &InductionSelection<'_, '_>,
    solver: &ScalarSmtSolverSelection,
    mut budget: ItemBudget,
    encoding_limits: &crate::replay::SmtEncodingLimits,
    cancel: &Cancel,
    output_admission: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
) -> Result<Option<ProviderAnswer>, OutputAdmissionFailure> {
    if let Err(status) = budget.check_time(cancel) {
        return Ok(selection.solver_refusal_answer(status).ok());
    }
    let queries = match selection.encode(encoding_limits, output_admission, exec) {
        Ok(queries) => queries,
        Err(InductionEncodingRefusal::OutputAdmission(failure)) => return Err(failure),
        Err(InductionEncodingRefusal::Stopped(stop)) => {
            return Ok(selection.stopped_answer(stop).ok())
        }
        Err(refusal) => return Ok(selection.unsupported_answer(&refusal).ok()),
    };
    let mut proofs = [None, None];
    for (slot, (part, witness_part)) in proofs.iter_mut().zip([
        (InductionQueryPart::Base, InductionQueryPart::BaseWitness),
        (InductionQueryPart::Step, InductionQueryPart::StepWitness),
    ]) {
        let execution = match invoke(selection, &queries, part, solver, &mut budget, cancel) {
            Ok(execution) => execution,
            Err(refusal) => return refusal.answer(selection, exec),
        };
        match execution.status() {
            SolverStatus::Unsat => *slot = Some(execution),
            SolverStatus::Sat => {
                drop(execution);
                let witness = match invoke(
                    selection,
                    &queries,
                    witness_part,
                    solver,
                    &mut budget,
                    cancel,
                ) {
                    Ok(witness) => witness,
                    Err(refusal) => return refusal.answer(selection, exec),
                };
                match witness.status() {
                    SolverStatus::Sat => {
                        if let Err(status) = budget.check_time(cancel) {
                            return Ok(selection.solver_refusal_answer(status).ok());
                        }
                        let result = selection.witness_answer(&queries, &witness, exec);
                        if result.is_ok() {
                            if let Err(status) = budget.check_time(cancel) {
                                return Ok(selection.solver_refusal_answer(status).ok());
                            }
                        }
                        return settle_evidence(selection, result, exec);
                    }
                    SolverStatus::Unsat => {}
                    status => return Ok(selection.solver_refusal_answer(status).ok()),
                }
            }
            status => return Ok(selection.solver_refusal_answer(status).ok()),
        }
    }
    if let Err(status) = budget.check_time(cancel) {
        return Ok(selection.solver_refusal_answer(status).ok());
    }
    match proofs {
        [Some(base), Some(step)] => {
            let result = selection.certified_answer(&queries, &base, &step, output_admission, exec);
            if result.is_ok() {
                if let Err(status) = budget.check_time(cancel) {
                    return Ok(selection.solver_refusal_answer(status).ok());
                }
            }
            settle_evidence(selection, result, exec)
        }
        _ => Ok(selection.inconclusive_answer().ok()),
    }
}

fn invoke<'s, 'r>(
    selection: &InductionSelection<'s, 'r>,
    queries: &InductionQueries,
    part: InductionQueryPart,
    solver: &ScalarSmtSolverSelection,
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

fn run_part(
    solver: &ScalarSmtSolverSelection,
    query: &[u8],
    proof: bool,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> (SolverStatus, Option<ProcessRun>) {
    let limits = match budget.admit(query.len(), cancel) {
        Ok(limits) => limits,
        Err(status) => return (status, None),
    };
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
    match run_query_bytes(
        query,
        solver.executable.clone(),
        arguments,
        limits,
        cancel.clone(),
    ) {
        Ok((mut status, mut process)) => {
            if matches!(
                status,
                SolverStatus::Sat | SolverStatus::Unsat | SolverStatus::Unknown
            ) && process.memory_enforcement_error.is_some()
            {
                status = SolverStatus::ProcessFailed;
            }
            (budget.charge_output(&mut process, status), Some(process))
        }
        Err(_) => (SolverStatus::ProcessFailed, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use std::path::PathBuf;
    use std::time::Duration;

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
        let mut budget = ItemBudget::new(limits(), None);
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

        let solver = ScalarSmtSolverSelection {
            executable: PathBuf::from("/unused/cvc5"),
            arguments: Vec::new(),
        };
        let (status, process) = run_part(&solver, b"query", false, &mut budget, &cancel);
        assert_eq!(status, SolverStatus::StoppedAtInputLimit);
        assert!(process.is_none());
        let (status, process) = run_part(&solver, b"x", false, &mut budget, &cancel);
        assert_eq!(status, SolverStatus::StoppedAtOutputLimit);
        assert!(process.is_none());
    }

    #[test]
    #[trace("FR-058-AC-10")]
    fn the_request_deadline_and_cancellation_precede_the_next_part() {
        let mut budget = ItemBudget::new(limits(), Some(Instant::now()));
        let cancel = Cancel::new();
        assert_eq!(
            budget.admit(1, &cancel),
            Err(SolverStatus::StoppedAtWallClockLimit)
        );
        cancel.cancel(filament_exact::CancelCause::Requested);
        assert_eq!(budget.admit(1, &cancel), Err(SolverStatus::Cancelled));
    }
}
