//! Execute the checked FR-315 product through the shared linked solver.

use std::num::NonZeroU64;

use crate::replay::CrossCheckRun;
use filament_exact::{CancelCause, Stop};
use fsl_analyze::provider::{
    BoundHyperSmt, HyperSmtFailure, HyperSmtInvocationEvidence, HyperSmtQuery, HyperSmtSelection,
    ProviderAnswer, ProviderRequest, TemporalSmtAnswerRefusal,
};
use fsl_eval::{context::EvalContext, smt::SmtQueryKind};
use fsl_foundation::RequestIndex;
use fsl_replay_base::model_check::hyper_smt_outcome::{
    HyperProductIdentity, HyperSmtOutcome, HyperSmtResult, SmtMethod,
};
use ix_trace_rs::implements;

use super::{
    primary_tool_unavailable, retain_primary_tool, successful_stdout, tool_availability_answer,
    SolverGroup,
};
use crate::routed::smt::{
    execution::{CheckedSolver, SolverTool},
    run_solver_query_until,
    z3::run_z3_cross_check_with_budget,
    QuerySelection, SolverStatus,
};

#[implements("FR-058-AC-12")]
pub(in crate::routed::smt) fn settle_hyper_item(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    selection: &HyperSmtSelection<'_>,
    solver: SolverGroup<'_>,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    match selection.with_query(exec, |bound, exec| {
        settle_bound_hyper(request, index, &bound, selection, solver, exec)
    }) {
        Ok(result) => result,
        Err(error) => request.hyper_smt_failure(index, error),
    }
}

#[implements("FR-058-AC-11")]
fn settle_bound_hyper(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    bound: &BoundHyperSmt<'_>,
    selection: &HyperSmtSelection<'_>,
    solver: SolverGroup<'_>,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let Some(depth) = NonZeroU64::new(selection.depth()) else {
        return request.hyper_smt_failure(index, HyperSmtFailure::Selection);
    };
    let method = selection.method();
    let kinds = match method {
        SmtMethod::KInduction => vec![
            SmtQueryKind::InductionBase { depth: depth.get() },
            SmtQueryKind::InductionStep { depth: depth.get() },
        ],
        SmtMethod::SmtUnrolling => vec![SmtQueryKind::Unrolling { depth: depth.get() }],
    };
    let encoded = match kinds
        .into_iter()
        .map(|kind| bound.encode_query(kind, exec))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(encoded) => encoded,
        Err(error) => return request.hyper_smt_failure(index, HyperSmtFailure::Encoding(error)),
    };
    let Some((first, rest)) = encoded.split_first() else {
        return request.hyper_smt_failure(index, HyperSmtFailure::Selection);
    };
    if rest.iter().any(|query| query.product() != first.product()) {
        return request.hyper_smt_failure(index, HyperSmtFailure::Selection);
    }
    let mut primary = CheckedSolver::new(SolverTool::Cvc5, &solver.primary.executable);
    let mut version = None;
    let mut non_proof = None;
    let mut unavailable = None;
    let mut runs = Vec::with_capacity(encoded.len());
    for query in &encoded {
        let status = match run_solver_query_until(
            QuerySelection {
                product: query.product(),
                item: index,
                instance: query.product().instance(),
                depth,
                kind: query.kind(),
                query_bytes: query.query_bytes().to_vec(),
            },
            &mut primary,
            solver.primary.arguments.clone(),
            solver.budget,
            solver.cancel.clone(),
        ) {
            Ok(run) => {
                if run.process().started && version.is_none() {
                    version = run.checked_version().cloned();
                }
                let status = run.query().status;
                unavailable = primary_tool_unavailable(
                    status,
                    Some(run.process()),
                    run.checked_version(),
                    None,
                );
                runs.push((query, run));
                status
            }
            Err(error) => {
                let status = error.query_status();
                unavailable = primary_tool_unavailable(status, None, None, Some(&error));
                status
            }
        };
        if status != SolverStatus::Unsat {
            non_proof = Some((query.kind(), status));
            break;
        }
    }
    let exact_queries: Vec<_> = encoded
        .iter()
        .map(|query| (query.kind(), query.query_bytes().to_vec()))
        .collect();
    let z3 =
        run_z3_cross_check_with_budget(&exact_queries, solver.z3, solver.budget, solver.cancel);
    *solver.cross_check_tool = z3.checked_tool()?;
    let shared_stop = solver.budget.shared_stop(solver.cancel);
    if shared_stop.is_none() {
        if let Some(cause) = unavailable {
            return tool_availability_answer(request, index, cause, z3.run, version.as_ref());
        }
    }
    let non_proof = shared_stop
        .map(|status| (first.kind(), status))
        .or(non_proof);
    if let Some((
        _,
        status @ (SolverStatus::Unknown
        | SolverStatus::StoppedAtInputLimit
        | SolverStatus::StoppedAtOutputLimit
        | SolverStatus::StoppedAtMemoryLimit),
    )) = non_proof
    {
        let mut answer = request.hyper_smt_failure(
            index,
            HyperSmtFailure::Solver {
                status,
                cross_check: z3.run,
            },
        )?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let result = match product_result(non_proof, method, depth.get(), solver.cancel.cause()) {
        Ok(result) => result,
        Err(error) => {
            let mut answer = request.hyper_smt_failure(index, error)?;
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    };
    let product = HyperProductIdentity::of(&bound.query_request(), exec);
    if let Some(answer) = late_stop_answer(request, index, &solver, &z3.run) {
        let mut answer = answer?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let product = match product {
        Ok(product) if &product == first.product() => product,
        Ok(_) => return request.hyper_smt_failure(index, HyperSmtFailure::Selection),
        Err(error) => return request.hyper_smt_failure(index, HyperSmtFailure::Encoding(error)),
    };
    let outcome = HyperSmtOutcome {
        result,
        product: Ok(product),
    };
    let evidence: Vec<_> = runs
        .iter()
        .map(|(query, run)| {
            let association = &run.query().association;
            HyperEvidence {
                query,
                attempt: association.attempt(),
                bytes: &association.selection.query_bytes,
                status: run.query().status,
                stdout: successful_stdout(run.process()),
            }
        })
        .collect();
    let evidence: Vec<&dyn HyperSmtInvocationEvidence> = evidence
        .iter()
        .map(|run| run as &dyn HyperSmtInvocationEvidence)
        .collect();
    let mut answer =
        request.hyper_smt_answer(index, bound, &evidence, outcome, None, z3.run.clone())?;
    if let Some(stopped) = late_stop_answer(request, index, &solver, &z3.run) {
        answer = stopped?;
    }
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
}

fn late_stop_answer(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    solver: &SolverGroup<'_>,
    cross_check: &CrossCheckRun,
) -> Option<Result<ProviderAnswer, TemporalSmtAnswerRefusal>> {
    let status = solver.budget.shared_stop(solver.cancel)?;
    let failure = match solver.cancel.cause() {
        Some(cause) => HyperSmtFailure::Stopped(Stop::Cancelled { cause }),
        None => HyperSmtFailure::Solver {
            status,
            cross_check: cross_check.clone(),
        },
    };
    Some(request.hyper_smt_failure(index, failure))
}

struct HyperEvidence<'run> {
    query: &'run HyperSmtQuery,
    attempt: NonZeroU64,
    bytes: &'run [u8],
    status: SolverStatus,
    stdout: Option<&'run [u8]>,
}

impl HyperSmtInvocationEvidence for HyperEvidence<'_> {
    fn query(&self) -> &HyperSmtQuery {
        self.query
    }
    fn attempt(&self) -> NonZeroU64 {
        self.attempt
    }
    fn query_bytes(&self) -> &[u8] {
        self.bytes
    }
    fn status(&self) -> SolverStatus {
        self.status
    }
    fn stdout(&self) -> Option<&[u8]> {
        self.stdout
    }
}

#[implements("FR-058-AC-12")]
fn product_result(
    non_proof: Option<(SmtQueryKind, SolverStatus)>,
    method: SmtMethod,
    depth: u64,
    cancel: Option<CancelCause>,
) -> Result<HyperSmtResult, HyperSmtFailure> {
    let Some((kind, status)) = non_proof else {
        return Ok(match method {
            SmtMethod::KInduction => HyperSmtResult::Inductive { depth },
            SmtMethod::SmtUnrolling => HyperSmtResult::BoundReached { depth },
        });
    };
    if let Some(limit) = status.request_limit_stop() {
        return Ok(HyperSmtResult::LimitStopped { limit, method });
    }
    match (kind, status) {
        (SmtQueryKind::InductionStep { .. }, SolverStatus::Sat) => {
            Ok(HyperSmtResult::InductionNotClosed { depth })
        }
        (_, SolverStatus::Sat) => Err(HyperSmtFailure::SatWithoutReplay),
        (_, SolverStatus::MissingTool) => Err(HyperSmtFailure::MissingTool),
        (_, SolverStatus::MemoryEnforcementUnavailable) => {
            Err(HyperSmtFailure::MemoryEnforcementUnavailable)
        }
        (_, SolverStatus::Cancelled) => Ok(HyperSmtResult::Cancelled {
            source: cancel.unwrap_or(CancelCause::Requested),
            method,
        }),
        (_, SolverStatus::StoppedAtWallClockLimit) => Ok(HyperSmtResult::TimedOut { method }),
        (_, SolverStatus::ProcessFailed | SolverStatus::MalformedResponse) => {
            Ok(HyperSmtResult::BackendFault { method })
        }
        _ => Ok(HyperSmtResult::Unknown { depth, method }),
    }
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-058-AC-12")]
    fn hyper_sat_requires_native_witness_replay() {
        let base = SmtQueryKind::InductionBase { depth: 2 };
        let step = SmtQueryKind::InductionStep { depth: 2 };
        assert!(matches!(
            product_result(
                Some((base, SolverStatus::Sat)),
                SmtMethod::KInduction,
                2,
                None
            ),
            Err(HyperSmtFailure::SatWithoutReplay)
        ));
        assert_eq!(
            product_result(
                Some((step, SolverStatus::Sat)),
                SmtMethod::KInduction,
                2,
                None
            )
            .unwrap(),
            HyperSmtResult::InductionNotClosed { depth: 2 }
        );
    }
}
