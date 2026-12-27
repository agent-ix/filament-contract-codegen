//! The single linked SMT registration and its FSL-owned target handoffs.

use std::{ffi::OsString, num::NonZeroUsize, path::PathBuf, time::Duration};

use crate::replay::{
    CertificateCheckLimits, RefinementQueryKind, SmtEncodingLimits, SmtEncodingRefusal,
};
use filament_checked::model::capability::Capability;
use filament_exact::{Cancel, Stop};
use filament_process_runner::version::{ToolVersionSet, VersionCheckError};
use fsl_analyze::{
    analyze::{BackendTool, Engine},
    model_check::smt::{temporal_smt_outcome_evidence, TemporalSmtEvidenceError},
    provider::{
        ProviderAnswer, ProviderRegistrationRefusal, ProviderRequest, RefinementSmtFailure,
        RefinementSmtSelection, SmtToolUnavailable, TemporalSmtAnswerRefusal, TemporalSmtFailure,
        TemporalSmtSelection,
    },
};
use fsl_eval::{context::EvalContext, smt::SmtQueryKind};
use fsl_foundation::{bound::DomainKind, budget::OutputAdmission, BackendId, RequestIndex};
use fsl_replay_base::outcome::accounting::AccountingError;
use fsl_route::{
    BackendDescriptor, Candidate, Mode, ObligationForm, ProviderOrigin, ProviderParty,
};
use ix_trace_rs::implements;

use super::{
    execution::SolverProbeError,
    execution::{CheckedSolver, SolverRunLimits, SolverTool},
    refinement::{RefinementHandoffError, RefinementRole},
    refinement_driver::{prepare_refinement, RefinementExecutionError, RefinementPreparationError},
    run_solver_query_until,
    scalar::{ScalarSmtProvider, ScalarSmtSolverSelection},
    temporal::{
        execute_temporal_queries, map_proof_outcome, TemporalQueryGroup, TemporalSmtProofError,
    },
    z3::{run_z3_cross_check_with_limits, Z3SolverSelection},
    ProcessLimits, ProcessOutcome, ProcessRun, SolverRunError, SolverStatus,
};

mod hyper;
pub(super) use hyper::settle_hyper_item;

/// Construct the matching descriptor and engine that Driver registers for `analyze`.
/// The configured executable paths are probed when an item reaches the solver.
#[implements("FR-058-AC-12")]
pub fn linked_smt_engine(
    cvc5: PathBuf,
    z3: Option<PathBuf>,
) -> Result<(BackendDescriptor, Engine), ProviderRegistrationRefusal> {
    let descriptor = BackendDescriptor::new(
        Candidate::new(BackendId::new("smt")),
        ProviderOrigin::Linked,
        ProviderParty::FirstParty,
        [
            (Capability::ValueValidity, Mode::Unbounded),
            (Capability::TemporalSatisfaction, Mode::Bounded),
            (Capability::TemporalSatisfaction, Mode::Unbounded),
        ],
        Some(
            [
                DomainKind::Integer,
                DomainKind::Collection,
                DomainKind::Population,
            ]
            .into(),
        ),
        None,
    )
    .expect("the fixed SMT descriptor has a valid bounded domain set")
    .with_obligation_forms([
        ObligationForm::Quantification,
        ObligationForm::Induction,
        ObligationForm::MathematicalInteger,
    ]);
    let adapter = BackendTool::new("filament-contract-codegen", env!("CARGO_PKG_VERSION"))
        .expect("the Codegen package name and version are nonempty");
    let encoding = SmtEncodingLimits::default();
    let certificate = CertificateCheckLimits::default();
    let bytes = |bound: u64| {
        NonZeroUsize::new(usize::try_from(bound).unwrap_or(usize::MAX))
            .expect("the owning SMT byte ceilings are positive")
    };
    let provider = ScalarSmtProvider::new(
        ScalarSmtSolverSelection {
            executable: cvc5,
            arguments: ["--lang=smt2", "--produce-models", "--dump-models"]
                .map(OsString::from)
                .into(),
        },
        z3.map(|executable| Z3SolverSelection {
            executable,
            arguments: ["-in", "-smt2"].map(OsString::from).into(),
        }),
        ProcessLimits {
            input_bytes: bytes(encoding.max_script_bytes),
            output_bytes: bytes(certificate.max_certificate_bytes),
            wall_clock: Duration::MAX,
            memory_bytes: None,
        },
        encoding,
    );
    let engine = Engine::external(descriptor.clone(), adapter, Box::new(provider))?;
    Ok((descriptor, engine))
}

pub(super) struct SolverGroup<'a> {
    pub(super) primary: &'a ScalarSmtSolverSelection,
    pub(super) z3: Option<&'a Z3SolverSelection>,
    pub(super) limits: SolverRunLimits,
    pub(super) cancel: &'a Cancel,
}

impl SolverGroup<'_> {
    fn proof_arguments(&self) -> Vec<OsString> {
        let mut arguments = self.primary.arguments.clone();
        arguments.extend(
            [
                "--produce-proofs",
                "--dump-proofs",
                "--proof-format-mode=alethe",
                "--proof-granularity=dsl-rewrite-strict",
            ]
            .map(OsString::from),
        );
        arguments
    }
}

pub(super) fn retain_primary_tool(
    answer: &mut ProviderAnswer,
    version: Option<&ToolVersionSet>,
) -> Result<(), AccountingError> {
    if let Some([version]) = version.map(ToolVersionSet::versions) {
        let tool = BackendTool::new(version.component(), version.release())
            .expect("the admitted solver version has a nonempty component and release");
        answer.set_tool(tool)?;
    }
    Ok(())
}

pub(super) fn primary_tool_unavailable(
    status: SolverStatus,
    process: Option<&ProcessRun>,
    checked_version: Option<&ToolVersionSet>,
    error: Option<&SolverRunError>,
) -> Option<SmtToolUnavailable> {
    match status {
        SolverStatus::Cancelled | SolverStatus::StoppedAtWallClockLimit => return None,
        SolverStatus::MemoryEnforcementUnavailable => {
            return Some(SmtToolUnavailable::MemoryEnforcementUnavailable);
        }
        _ => {}
    }
    if let Some(ProcessOutcome::MissingTool) = process.map(|run| &run.outcome) {
        return Some(if checked_version.is_some() {
            SmtToolUnavailable::ToolLost
        } else {
            SmtToolUnavailable::MissingTool
        });
    }
    let error = match error? {
        SolverRunError::Query {
            cause: Some(cause), ..
        } => cause.as_ref(),
        error => error,
    };
    let SolverRunError::Version(error) = error else {
        return None;
    };
    Some(match error.as_ref() {
        VersionCheckError::Unsupported { observed, .. } => match observed.as_slice() {
            [version] => observed_release(version)
                .map_or(SmtToolUnavailable::ProbeFailed, |observed_version| {
                    SmtToolUnavailable::VersionUnlisted { observed_version }
                }),
            _ => SmtToolUnavailable::ProbeFailed,
        },
        VersionCheckError::Disagree {
            selected,
            final_observation,
            ..
        } => SmtToolUnavailable::VersionMismatch {
            expected_version: observed_release(selected)?,
            observed_version: observed_release(final_observation)?,
        },
        VersionCheckError::Probe {
            source: SolverProbeError::Response(process),
            ..
        } if matches!(process.outcome, ProcessOutcome::MissingTool) => {
            SmtToolUnavailable::MissingTool
        }
        VersionCheckError::Probe { .. } => SmtToolUnavailable::ProbeFailed,
    })
}

fn observed_release(version: &ToolVersionSet) -> Option<String> {
    match version.versions() {
        [tool] => Some(tool.release().to_owned()),
        _ => None,
    }
}

#[implements("FR-058-AC-12")]
pub(super) fn settle_temporal_item(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    selection: &TemporalSmtSelection<'_>,
    solver: SolverGroup<'_>,
    output: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let failure = |cause| request.temporal_smt_failure(index, cause);
    let bound = match selection.bind(exec) {
        Ok(Some(bound)) => bound,
        Ok(None) => return failure(TemporalSmtFailure::NoSubject),
        Err(error) => return failure(TemporalSmtFailure::Subject(error)),
    };
    let basis = selection.proof_basis();
    let (outcome, cross_check, version) = match execute_temporal_queries(
        bound.certificate_request(),
        basis,
        &solver.primary.executable,
        &solver.proof_arguments(),
        solver.z3,
        solver.limits,
        exec,
        solver.cancel,
    ) {
        Ok(TemporalQueryGroup {
            queries,
            cross_check: z3,
            failure: process_failure,
        }) => {
            let version = queries
                .iter()
                .filter(|query| query.process().started)
                .find_map(|query| query.checked_version().cloned());
            let shared_stop = solver.limits.shared_stop(solver.cancel);
            let first_unproved = queries
                .iter()
                .find(|query| query.status() != SolverStatus::Unsat);
            let group_error = process_failure.as_ref().map(|(_, error)| error);
            if shared_stop.is_none() {
                let unavailable = if let Some(query) = first_unproved {
                    primary_tool_unavailable(
                        query.status(),
                        Some(query.process()),
                        query.checked_version(),
                        None,
                    )
                } else {
                    group_error.and_then(|error| {
                        primary_tool_unavailable(error.query_status(), None, None, Some(error))
                    })
                };
                if let Some(cause) = unavailable {
                    let mut answer = request.smt_tool_unavailable(index, cause, Some(z3.run))?;
                    retain_primary_tool(&mut answer, version.as_ref())?;
                    return Ok(answer);
                }
                if let Some(query) = first_unproved.filter(|query| {
                    query.status() == SolverStatus::Sat
                        && matches!(
                            query.kind(),
                            SmtQueryKind::Unrolling { .. } | SmtQueryKind::InductionBase { .. }
                        )
                }) {
                    if let Some(model) = query.process().stdout.as_deref() {
                        match bound.initial_model_counterexample(model, exec) {
                            Ok(Some(candidate)) => {
                                let mut answer = request.temporal_smt_counterexample(
                                    index,
                                    &bound,
                                    query.kind(),
                                    candidate,
                                    z3.run,
                                )?;
                                retain_primary_tool(&mut answer, version.as_ref())?;
                                return Ok(answer);
                            }
                            Ok(None) => {}
                            Err(error) => {
                                let mut answer = failure(error)?;
                                retain_primary_tool(&mut answer, version.as_ref())?;
                                return Ok(answer);
                            }
                        }
                    }
                }
                if let [base, step] = queries.as_slice() {
                    if matches!(base.kind(), SmtQueryKind::InductionBase { .. })
                        && matches!(step.kind(), SmtQueryKind::InductionStep { .. })
                        && base.status() == SolverStatus::Unsat
                        && step.status() == SolverStatus::Sat
                    {
                        let mut answer =
                            request.temporal_smt_induction_not_closed(index, &bound, z3.run)?;
                        retain_primary_tool(&mut answer, version.as_ref())?;
                        return Ok(answer);
                    }
                }
            }
            let outcome = map_proof_outcome(basis, &queries).ok_or_else(|| {
                first_unproved
                    .map(|query| query.status())
                    .or_else(|| group_error.map(SolverRunError::query_status))
                    .unwrap_or(SolverStatus::MalformedResponse)
            });
            (shared_stop.map_or(outcome, Err), vec![z3.run], version)
        }
        Err(TemporalSmtProofError::Solver { error, .. }) => {
            (Err(error.query_status()), Vec::new(), None)
        }
        Err(TemporalSmtProofError::Encoding { refusal, .. }) => {
            return failure(TemporalSmtFailure::Encoding(refusal));
        }
        Err(TemporalSmtProofError::Settlement(error)) => {
            return failure(TemporalSmtFailure::Evidence(
                TemporalSmtEvidenceError::Settlement(error),
            ));
        }
    };
    if let Some(cause) = solver.cancel.cause() {
        let mut answer = failure(TemporalSmtFailure::Encoding(
            Stop::Cancelled { cause }.into(),
        ))?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let evidence = match temporal_smt_outcome_evidence(
        &bound,
        outcome.as_ref().map_err(|status| *status),
        cross_check,
        &CertificateCheckLimits::default(),
        output,
        exec,
    ) {
        Ok(evidence) => evidence,
        Err(error) => {
            let mut answer = failure(TemporalSmtFailure::Evidence(error))?;
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    };
    let mut answer = request.temporal_smt_answer(index, evidence)?;
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
}

#[implements("FR-058-AC-12")]
pub(super) fn settle_refinement_item(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    selection: &RefinementSmtSelection<'_>,
    solver: SolverGroup<'_>,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let failure = |cause| request.refinement_smt_failure(index, cause);
    let prepared = match prepare_refinement(selection.query_request(), exec, solver.cancel) {
        Ok(prepared) => prepared,
        Err(RefinementPreparationError::Encoding { refusal, .. }) => {
            return failure(RefinementSmtFailure::Encoding(refusal));
        }
        Err(RefinementPreparationError::Cancelled(cause)) => {
            return failure(RefinementSmtFailure::Encoding(
                Stop::Cancelled { cause }.into(),
            ));
        }
        Err(RefinementPreparationError::CountOverflow) => {
            return failure(RefinementSmtFailure::Encoding(SmtEncodingRefusal::fault(
                "refinement-query-count",
            )));
        }
    };
    let mut primary = CheckedSolver::new(SolverTool::Cvc5, &solver.primary.executable);
    let arguments = solver.proof_arguments();
    let cross_queries = solver
        .z3
        .map(|_| prepared.queries().to_vec())
        .unwrap_or_default();
    let executed = prepared.execute_with(|query| {
        run_solver_query_until(
            query,
            &mut primary,
            arguments.clone(),
            solver.limits,
            solver.cancel.clone(),
        )
    });
    let records_version = |records: &[super::refinement::RefinementRun<_, _>]| {
        records
            .iter()
            .filter(|query| query.process().started)
            .find_map(|query| query.checked_version().cloned())
    };
    let cross_check = || {
        run_z3_cross_check_with_limits(&cross_queries, solver.z3, solver.limits, solver.cancel).run
    };
    let executed = match executed {
        Ok(executed) => executed,
        Err(RefinementExecutionError::Preparation(refusal)) => {
            return failure(RefinementSmtFailure::Encoding(refusal));
        }
        Err(RefinementExecutionError::Process {
            role,
            error,
            completed,
        }) => {
            let cross_check = cross_check();
            let status = solver
                .limits
                .shared_stop(solver.cancel)
                .unwrap_or_else(|| error.query_status());
            let mut answer = if let Some(cause) = solver.cancel.cause() {
                failure(RefinementSmtFailure::Encoding(
                    Stop::Cancelled { cause }.into(),
                ))?
            } else if let Some(cause) = primary_tool_unavailable(status, None, None, Some(&error)) {
                request.smt_tool_unavailable(index, cause, Some(cross_check))?
            } else {
                request.refinement_smt_answer(
                    index,
                    Some((refinement_kind(role), status)),
                    None,
                    cross_check,
                )?
            };
            retain_primary_tool(&mut answer, records_version(completed.records()).as_ref())?;
            return Ok(answer);
        }
    };
    let z3 = cross_check();
    let version = records_version(executed.records());
    if let Some(cause) = solver.cancel.cause() {
        let mut answer = failure(RefinementSmtFailure::Encoding(
            Stop::Cancelled { cause }.into(),
        ))?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let shared_stop = solver.limits.shared_stop(solver.cancel);
    let first_unproved = executed
        .records()
        .iter()
        .find(|query| query.status() != SolverStatus::Unsat);
    if shared_stop.is_none() {
        if let Some(cause) = first_unproved.and_then(|query| {
            primary_tool_unavailable(
                query.status(),
                Some(query.process()),
                query.checked_version(),
                None,
            )
        }) {
            let mut answer = request.smt_tool_unavailable(index, cause, Some(z3))?;
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    }
    let non_proof = shared_stop
        .map(|status| (RefinementQueryKind::Initial, status))
        .or_else(|| first_unproved.map(|query| (refinement_kind(query.role()), query.status())));
    let (non_proof, certificate) = if non_proof.is_some() {
        (non_proof, None)
    } else {
        match executed.handoff() {
            Ok(handoff) => match selection.query_request().assemble_smt_certificate(
                &handoff,
                selection.certificate_limits(),
                solver.cancel,
            ) {
                Ok(certificate) => (None, Some(certificate)),
                Err(error) => {
                    let mut answer = failure(RefinementSmtFailure::Certificate(error))?;
                    retain_primary_tool(&mut answer, version.as_ref())?;
                    return Ok(answer);
                }
            },
            Err(RefinementHandoffError::MissingField) => (None, None),
            Err(_) => (
                Some((
                    RefinementQueryKind::Initial,
                    SolverStatus::MalformedResponse,
                )),
                None,
            ),
        }
    };
    let mut answer = request.refinement_smt_answer(index, non_proof, certificate, z3)?;
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
}

fn refinement_kind(role: RefinementRole) -> RefinementQueryKind {
    match role {
        RefinementRole::Base => RefinementQueryKind::Initial,
        RefinementRole::Step { row } => RefinementQueryKind::Step {
            row: u64::try_from(row).expect("FR-315 prepared the row as an unsigned 64-bit index"),
        },
    }
}

#[cfg(test)]
mod tests {
    use fsl_analyze::analyze::Engines;
    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-058-AC-12")]
    fn configured_solver_paths_do_not_change_the_linked_registration() {
        let unavailable = PathBuf::from("/unavailable/cvc5");
        let (descriptor, engine) = linked_smt_engine(unavailable.clone(), None).unwrap();
        let (paired, _) = linked_smt_engine(unavailable, Some("/unavailable/z3".into())).unwrap();
        assert_eq!(descriptor, paired);
        assert_eq!(descriptor.id().as_str(), "smt");
        assert_eq!(descriptor.origin(), ProviderOrigin::Linked);
        assert_eq!(descriptor.party(), ProviderParty::FirstParty);

        let mut engines = Engines::fsl().unwrap();
        engines.with(engine).unwrap();
        let (registered, tool) = engines
            .tools()
            .find(|(backend, _)| backend.id() == descriptor.id())
            .unwrap();
        assert_eq!(registered, &descriptor);
        assert_eq!(tool.name(), "filament-contract-codegen");
        assert_eq!(tool.version(), env!("CARGO_PKG_VERSION"));
        assert!(engines
            .tools()
            .all(|(backend, _)| backend.id().as_str() != "z3"));
    }
}
