//! Execute the checked FR-315 product through the shared linked solver.

use std::num::NonZeroU64;

use filament_exact::CancelCause;
use fsl_analyze::provider::{
    BoundHyperSmt, HyperSmtFailure, HyperSmtSelection, ProviderAnswer, ProviderRequest,
    TemporalSmtAnswerRefusal,
};
use fsl_eval::{context::EvalContext, smt::SmtQueryKind};
use fsl_foundation::RequestIndex;
use fsl_replay_base::model_check::hyper_smt_outcome::{HyperSmtOutcome, HyperSmtResult, SmtMethod};
use ix_trace_rs::implements;

use super::{primary_tool_unavailable, retain_primary_tool, SolverGroup};
use crate::routed::smt::{
    execution::{CheckedSolver, SolverTool},
    run_solver_query_until,
    z3::run_z3_cross_check_with_limits,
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
    if rest.iter().any(|query| query.product != first.product) {
        return request.hyper_smt_failure(index, HyperSmtFailure::Selection);
    }
    let mut primary = CheckedSolver::new(SolverTool::Cvc5, &solver.primary.executable);
    let mut version = None;
    let mut non_proof = None;
    let mut unavailable = None;
    for query in &encoded {
        let status = match run_solver_query_until(
            QuerySelection {
                product: &query.product,
                item: (),
                instance: (),
                depth,
                kind: query.kind,
                query_bytes: query.script.clone(),
            },
            &mut primary,
            solver.primary.arguments.clone(),
            solver.limits,
            solver.cancel.clone(),
        ) {
            Ok(run) => {
                if run.process().started && version.is_none() {
                    version = run.checked_version().cloned();
                }
                unavailable = primary_tool_unavailable(
                    run.query().status,
                    Some(run.process()),
                    run.checked_version(),
                    None,
                );
                run.query().status
            }
            Err(error) => {
                let status = error.query_status();
                unavailable = primary_tool_unavailable(status, None, None, Some(&error));
                status
            }
        };
        if status != SolverStatus::Unsat {
            non_proof = Some((query.kind, status));
            break;
        }
    }
    let exact_queries: Vec<_> = encoded
        .iter()
        .map(|query| (query.kind, query.script.clone()))
        .collect();
    let z3 =
        run_z3_cross_check_with_limits(&exact_queries, solver.z3, solver.limits, solver.cancel);
    let shared_stop = solver.limits.shared_stop(solver.cancel);
    if shared_stop.is_none() {
        if let Some(cause) = unavailable {
            let mut answer = request.smt_tool_unavailable(index, cause, Some(z3.run))?;
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    }
    let non_proof = shared_stop.map(|status| (first.kind, status)).or(non_proof);
    let result = match product_result(non_proof, method, depth.get(), solver.cancel.cause()) {
        Ok(result) => result,
        Err(error) => {
            let mut answer = request.hyper_smt_failure(index, error)?;
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    };
    let Some(first) = encoded.into_iter().next() else {
        return request.hyper_smt_failure(index, HyperSmtFailure::Selection);
    };
    let outcome = HyperSmtOutcome {
        result,
        product: Ok(first.product),
    };
    let mut answer = request.hyper_smt_answer(index, bound, outcome, None, z3.run)?;
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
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
