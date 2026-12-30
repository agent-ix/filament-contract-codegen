//! The single linked SMT registration and its FSL-owned target handoffs.

use std::{
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    time::Duration,
};

use crate::replay::{
    CertificateCheckLimits, CrossCheckRun, RefinementQueryKind, SmtEncodingLimits,
    SmtEncodingRefusal,
};
use filament_checked::model::capability::Capability;
use filament_exact::{Cancel, Stop};
use filament_process_runner::version::{ToolVersionSet, VersionCheckError};
use fsl_analyze::{
    analyze::{BackendTool, Engine},
    model_check::smt::temporal_smt_outcome_evidence,
    provider::{
        capture_exact_temporal_proof, ExactTemporalModelAttempt, ExactTemporalSolverObservation,
        ExactTemporalSolverResult, PreparedLinkedTemporalQueries, ProviderAnswer,
        ProviderRegistrationRefusal, ProviderRequest, RefinementSmtFailure,
        RefinementSmtInvocationEvidence, RefinementSmtQuery, RefinementSmtSelection,
        SmtToolUnavailable, TemporalSmtAnswerRefusal, TemporalSmtFailure, TemporalSmtSelection,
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
    execution::{CheckedSolver, ItemBudget, SolverTool},
    refinement::{RefinementHandoffError, RefinementRole, RefinementRun},
    refinement_driver::{
        prepare_refinement_with, RefinementExecutionError, RefinementPreparationError,
    },
    run_solver_query_until,
    scalar::{ScalarSmtProvider, ScalarSmtSolverSelection},
    temporal::{
        execute_encoded_temporal_queries, execute_encoded_temporal_queries_with_attempt,
        map_proof_outcome, TemporalQueryGroup,
    },
    z3::{run_z3_cross_check_with_budget, Z3SolverSelection},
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
            (Capability::ValueValidity, Mode::Bounded),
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
    let engine = Engine::trusted_linked_smt(descriptor.clone(), adapter, Box::new(provider))?;
    Ok((descriptor, engine))
}

pub(super) struct SolverGroup<'a> {
    pub(super) primary: &'a ScalarSmtSolverSelection,
    pub(super) z3: Option<&'a Z3SolverSelection>,
    pub(super) budget: &'a mut ItemBudget,
    pub(super) cross_check_tool: &'a mut Option<BackendTool>,
    pub(super) cancel: &'a Cancel,
}

impl SolverGroup<'_> {
    fn arguments(&self, evidence_mode: fsl_foundation::evidence::EvidenceMode) -> Vec<OsString> {
        let mut arguments = self.primary.arguments.clone();
        if evidence_mode.is_checked() {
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
        arguments
    }
}

pub(super) fn retain_primary_tool(
    answer: &mut ProviderAnswer,
    version: Option<&ToolVersionSet>,
) -> Result<(), AccountingError> {
    if let Some(tool) = primary_backend_tool(version) {
        answer.set_tool(tool)?;
    }
    Ok(())
}

fn primary_backend_tool(version: Option<&ToolVersionSet>) -> Option<BackendTool> {
    let Some([version]) = version.map(ToolVersionSet::versions) else {
        return None;
    };
    Some(
        BackendTool::new(version.component(), version.release())
            .expect("the admitted solver version has a nonempty component and release"),
    )
}

pub(super) fn tool_availability_answer(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    cause: SmtToolUnavailable,
    cross_check: CrossCheckRun,
    prior_version: Option<&ToolVersionSet>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    if matches!(cause, SmtToolUnavailable::ToolLost) {
        if let Some(tool) = primary_backend_tool(prior_version) {
            return request.smt_tool_lost_after_queries(index, tool, Some(cross_check));
        }
    }
    request.smt_tool_unavailable(index, cause, Some(cross_check))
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
        VersionCheckError::Unsupported { observed, .. } => observed
            .last()
            .and_then(observed_release)
            .map_or(SmtToolUnavailable::ProbeFailed, |observed_version| {
                SmtToolUnavailable::VersionUnlisted { observed_version }
            }),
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

#[implements("FR-058-AC-11", "FR-058-AC-12")]
pub(super) fn settle_temporal_item(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    selection: &TemporalSmtSelection<'_>,
    solver: SolverGroup<'_>,
    output: &mut OutputAdmission,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let failure = |cause| request.temporal_smt_failure(index, cause);
    let (bound, prepared) = match request.prepare_linked_temporal_queries(index) {
        Ok(PreparedLinkedTemporalQueries::Legacy(bound, prepared)) => (bound, prepared),
        Ok(PreparedLinkedTemporalQueries::Exact(attempt)) => {
            return settle_exact_temporal_item(request, *attempt, solver, output);
        }
        Err(cause) => return failure(cause),
    };
    let basis = selection.proof_basis();
    let check_stop = |budget: &ItemBudget,
                      cross_check: Vec<CrossCheckRun>,
                      output: &mut OutputAdmission,
                      exec: &mut EvalContext<'_>| {
        if let Some(cause) = solver.cancel.cause() {
            return Some(failure(TemporalSmtFailure::Encoding(
                Stop::Cancelled { cause }.into(),
            )));
        }
        budget.shared_stop(solver.cancel).map(|status| {
            match temporal_smt_outcome_evidence(
                &bound,
                Err(status),
                cross_check,
                selection.certificate_limits(),
                output,
                exec,
            ) {
                Ok(evidence) => request.temporal_smt_answer(index, evidence),
                Err(error) => failure(TemporalSmtFailure::Evidence(error)),
            }
        })
    };
    let arguments = solver.arguments(request.evidence_mode());
    let TemporalQueryGroup {
        queries,
        cross_check: z3,
        failure: process_failure,
    } = execute_encoded_temporal_queries(
        prepared.queries(),
        &solver.primary.executable,
        &arguments,
        solver.z3,
        solver.budget,
        solver.cancel,
    );
    let (outcome, cross_check, version) = {
        *solver.cross_check_tool = z3.checked_tool()?;
        let version = queries
            .iter()
            .filter(|query| query.process().started)
            .find_map(|query| query.checked_version().cloned());
        let shared_stop = solver.budget.shared_stop(solver.cancel);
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
                return tool_availability_answer(request, index, cause, z3.run, version.as_ref());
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
                            if let Some(answer) =
                                check_stop(solver.budget, vec![z3.run.clone()], output, exec)
                            {
                                let mut answer = answer?;
                                retain_primary_tool(&mut answer, version.as_ref())?;
                                return Ok(answer);
                            }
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
        let outcome = map_proof_outcome(basis, &queries, request.evidence_mode().is_checked())
            .ok_or_else(|| {
                first_unproved
                    .map(|query| query.status())
                    .or_else(|| group_error.map(SolverRunError::query_status))
                    .unwrap_or(SolverStatus::MalformedResponse)
            });
        (shared_stop.map_or(outcome, Err), vec![z3.run], version)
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
        cross_check.clone(),
        selection.certificate_limits(),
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
    let mut answer = match check_stop(solver.budget, cross_check, output, exec) {
        Some(answer) => answer?,
        None => request.temporal_smt_answer(index, evidence)?,
    };
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
}

#[implements("FR-058-AC-11", "FR-058-AC-12")]
fn settle_exact_temporal_item(
    request: &ProviderRequest<'_>,
    attempt: ExactTemporalModelAttempt<'_>,
    solver: SolverGroup<'_>,
    output: &mut OutputAdmission,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let index = attempt.request_index();
    let failure = |cause| request.temporal_smt_failure(index, cause);
    let (Ok(invocation), Ok(alternate_id)) = (
        super::next_attempt(),
        solver.z3.map(|_| super::next_attempt()).transpose(),
    ) else {
        return failure(TemporalSmtFailure::Encoding(SmtEncodingRefusal::fault(
            "solver attempt identities exhausted",
        )));
    };
    let attempt = attempt.bind_solver_attempts(invocation, alternate_id);
    let encoded = [(attempt.role(), attempt.query().to_vec())];
    let TemporalQueryGroup {
        queries,
        cross_check: z3,
        failure: process_failure,
    } = execute_encoded_temporal_queries_with_attempt(
        &encoded,
        &solver.primary.executable,
        &solver.primary.arguments,
        solver.z3,
        solver.budget,
        solver.cancel,
        (Some(invocation), alternate_id),
    );
    *solver.cross_check_tool = z3.checked_tool()?;
    let primary = queries.first();
    let version = primary.and_then(|query| query.checked_version());
    let process_error = process_failure.as_ref().map(|(_, error)| error);
    let mut completion = primary
        .map(|query| query.status())
        .or_else(|| process_error.map(SolverRunError::query_status))
        .unwrap_or(SolverStatus::MalformedResponse);
    let mut proof = None;
    if let Some(cause) = solver.cancel.cause() {
        let mut answer = request.temporal_smt_failure(
            index,
            TemporalSmtFailure::Encoding(Stop::Cancelled { cause }.into()),
        )?;
        retain_primary_tool(&mut answer, version)?;
        return Ok(answer);
    }
    if let Some(status) = solver.budget.shared_stop(solver.cancel) {
        completion = status;
    } else {
        if let Some(cause) = primary_tool_unavailable(
            completion,
            primary.map(|query| query.process()),
            version,
            process_error,
        ) {
            return tool_availability_answer(request, index, cause, z3.run, version);
        }
        if completion == SolverStatus::Unsat {
            match primary
                .and_then(|query| query.process().stdout.as_deref())
                .ok_or(SolverStatus::MalformedResponse)
                .and_then(capture_exact_temporal_proof)
            {
                Ok(captured) => proof = captured.filter(|_| request.evidence_mode().is_checked()),
                Err(status) => completion = status,
            }
        }
    }
    let primary_tool = primary_backend_tool(version);
    let primary = primary.map(|query| ExactTemporalSolverObservation {
        role: query.kind(),
        query: query.query_bytes(),
        attempt: query.attempt(),
        tool: primary_tool.as_ref(),
        status: query.status(),
        started: query.process().started,
        version_refused: false,
        stdout: query.process().stdout.as_deref(),
    });
    let alternate = z3
        .queries
        .first()
        .map(|query| ExactTemporalSolverObservation {
            role: query.kind,
            query: &query.query_bytes,
            attempt: query.attempt,
            tool: solver.cross_check_tool.as_ref(),
            status: query.status,
            started: query
                .process
                .as_ref()
                .is_some_and(|process| process.started),
            version_refused: matches!(query.process_error, Some(SolverRunError::Version(_))),
            stdout: query
                .process
                .as_ref()
                .and_then(|process| process.stdout.as_deref()),
        });
    let mut answer = attempt.settle_with_late_stop(
        request,
        ExactTemporalSolverResult {
            completion,
            primary,
            alternate,
            cross_check: z3.run,
            proof,
        },
        output,
        || solver.budget.shared_stop(solver.cancel),
    )?;
    if let Some(cause) = solver.cancel.cause() {
        answer = failure(TemporalSmtFailure::Encoding(
            Stop::Cancelled { cause }.into(),
        ))?;
    }
    retain_primary_tool(&mut answer, version)?;
    Ok(answer)
}

#[implements("FR-058-AC-11", "FR-058-AC-12")]
pub(super) fn settle_refinement_item(
    request: &ProviderRequest<'_>,
    index: RequestIndex,
    selection: &RefinementSmtSelection<'_>,
    solver: SolverGroup<'_>,
    exec: &mut EvalContext<'_>,
) -> Result<ProviderAnswer, TemporalSmtAnswerRefusal> {
    let failure = |cause| request.refinement_smt_failure(index, cause);
    let mut queries = Vec::new();
    let prepared = match prepare_refinement_with(selection.query_request(), solver.cancel, |role| {
        let query = selection.encode_query(role, exec)?;
        let bytes = query.query_bytes().to_vec();
        queries.push(query);
        Ok(bytes)
    }) {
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
    let arguments = solver.arguments(request.evidence_mode());
    let cross_queries = solver
        .z3
        .map(|_| prepared.queries().to_vec())
        .unwrap_or_default();
    let executed = prepared.execute_with(|query| {
        run_solver_query_until(
            query,
            &mut primary,
            arguments.clone(),
            solver.budget,
            solver.cancel.clone(),
        )
    });
    let records_version = |records: &[super::refinement::RefinementRun<_, _>]| {
        records
            .iter()
            .filter(|query| query.process().started)
            .find_map(|query| query.checked_version().cloned())
    };
    let cross_check = |budget, tool: &mut Option<BackendTool>| {
        let comparison =
            run_z3_cross_check_with_budget(&cross_queries, solver.z3, budget, solver.cancel);
        *tool = comparison.checked_tool()?;
        Ok::<_, AccountingError>(comparison.run)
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
            let cross_check = cross_check(solver.budget, solver.cross_check_tool)?;
            let stopped_attempt = (role, error.query_status());
            let (role, status) = if let Some(status) = solver.budget.shared_stop(solver.cancel) {
                (role, status)
            } else if matches!(
                stopped_attempt.1,
                SolverStatus::StoppedAtInputLimit | SolverStatus::StoppedAtOutputLimit
            ) {
                completed
                    .records()
                    .iter()
                    .find_map(|run| {
                        matches!(run.status(), SolverStatus::StoppedAtStepLimit { .. })
                            .then_some((run.role(), run.status()))
                    })
                    .unwrap_or(stopped_attempt)
            } else {
                stopped_attempt
            };
            let version = records_version(completed.records());
            let mut answer = if let Some(cause) = solver.cancel.cause() {
                failure(RefinementSmtFailure::Encoding(
                    Stop::Cancelled { cause }.into(),
                ))?
            } else if let Some(cause) = primary_tool_unavailable(status, None, None, Some(&error)) {
                return tool_availability_answer(
                    request,
                    index,
                    cause,
                    cross_check,
                    version.as_ref(),
                );
            } else {
                failure(RefinementSmtFailure::Solver {
                    role: Some(refinement_kind(role)),
                    status,
                    cross_check,
                })?
            };
            retain_primary_tool(&mut answer, version.as_ref())?;
            return Ok(answer);
        }
    };
    let z3 = cross_check(solver.budget, solver.cross_check_tool)?;
    let version = records_version(executed.records());
    if let Some(cause) = solver.cancel.cause() {
        let mut answer = failure(RefinementSmtFailure::Encoding(
            Stop::Cancelled { cause }.into(),
        ))?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let records = match executed.associated_records() {
        Ok(records) => records,
        Err(_) => return failure(refinement_association_fault()),
    };
    if let Some(status) = solver.budget.shared_stop(solver.cancel) {
        let mut answer = failure(RefinementSmtFailure::Solver {
            role: None,
            status,
            cross_check: z3,
        })?;
        retain_primary_tool(&mut answer, version.as_ref())?;
        return Ok(answer);
    }
    let first_unproved = records
        .iter()
        .find(|query| query.status() != SolverStatus::Unsat);
    if let Some(cause) = first_unproved.and_then(|query| {
        primary_tool_unavailable(
            query.status(),
            Some(query.process()),
            query.checked_version(),
            None,
        )
    }) {
        return tool_availability_answer(request, index, cause, z3, version.as_ref());
    }
    let Some(evidence) = refinement_evidence(&queries, &records) else {
        return failure(refinement_association_fault());
    };
    let evidence = evidence
        .iter()
        .map(|run| run as &dyn RefinementSmtInvocationEvidence)
        .collect::<Vec<_>>();
    let certificate = if first_unproved.is_some() || !request.evidence_mode().is_checked() {
        None
    } else {
        match executed.handoff() {
            Ok(handoff) => match selection.query_request().assemble_smt_certificate(
                &handoff,
                selection.certificate_limits(),
                solver.cancel,
            ) {
                Ok(certificate) => Some(certificate),
                Err(error) => {
                    let mut answer = failure(RefinementSmtFailure::Certificate(error))?;
                    retain_primary_tool(&mut answer, version.as_ref())?;
                    return Ok(answer);
                }
            },
            Err(RefinementHandoffError::MissingField) => None,
            Err(_) => return failure(refinement_association_fault()),
        }
    };
    let mut answer = if let Some(cause) = solver.cancel.cause() {
        failure(RefinementSmtFailure::Encoding(
            Stop::Cancelled { cause }.into(),
        ))?
    } else if let Some(status) = solver.budget.shared_stop(solver.cancel) {
        failure(RefinementSmtFailure::Solver {
            role: None,
            status,
            cross_check: z3,
        })?
    } else {
        request.refinement_smt_answer(index, &evidence, certificate, z3)?
    };
    retain_primary_tool(&mut answer, version.as_ref())?;
    Ok(answer)
}

fn refinement_association_fault() -> RefinementSmtFailure {
    RefinementSmtFailure::Encoding(SmtEncodingRefusal::fault(
        "refinement-execution-association",
    ))
}

struct RefinementEvidence<'run> {
    query: &'run RefinementSmtQuery,
    attempt: NonZeroU64,
    query_bytes: &'run [u8],
    status: SolverStatus,
    stdout: Option<&'run [u8]>,
    proof: Option<&'run [u8]>,
}

fn refinement_evidence<'run, Item, Subjects>(
    queries: &'run [RefinementSmtQuery],
    records: &[&'run RefinementRun<Item, Subjects>],
) -> Option<Vec<RefinementEvidence<'run>>> {
    if queries.len() != records.len() {
        return None;
    }
    queries
        .iter()
        .zip(records)
        .map(|(query, run)| {
            let query_bytes = run.query_bytes()?;
            if query.kind() != refinement_kind(run.role()) || query.query_bytes() != query_bytes {
                return None;
            }
            let stdout = successful_stdout(run.process());
            Some(RefinementEvidence {
                query,
                attempt: run.attempt(),
                query_bytes,
                status: run.status(),
                stdout,
                proof: run.proof_bytes(),
            })
        })
        .collect()
}

fn successful_stdout(process: &ProcessRun) -> Option<&[u8]> {
    if process.started
        && process.memory_enforcement_error.is_none()
        && matches!(
            process.outcome,
            ProcessOutcome::Completed { success: true, .. }
        )
    {
        process.stdout.as_deref()
    } else {
        None
    }
}

impl RefinementSmtInvocationEvidence for RefinementEvidence<'_> {
    fn query(&self) -> &RefinementSmtQuery {
        self.query
    }
    fn attempt(&self) -> NonZeroU64 {
        self.attempt
    }
    fn query_bytes(&self) -> &[u8] {
        self.query_bytes
    }
    fn status(&self) -> SolverStatus {
        self.status
    }
    fn stdout(&self) -> Option<&[u8]> {
        self.stdout
    }
    fn proof(&self) -> Option<&[u8]> {
        self.proof
    }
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
        assert!(descriptor
            .advertises()
            .any(|pair| pair == (Capability::ValueValidity, Mode::Bounded)));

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

    #[test]
    #[trace("FR-058-AC-11", "FSpec-FR-331-AC-102")]
    fn linked_solver_loss_after_two_version_probes_settles_failed() {
        check_linked_scalar_settlement(ScalarExecution::PrimaryLost);
    }

    #[test]
    #[trace("FR-058-AC-10", "FR-058-AC-11")]
    fn linked_scalar_capture_depletion_prevents_the_z3_probe_and_preserves_the_primary_step_stop() {
        check_linked_scalar_settlement(ScalarExecution::PrimaryStepLimit);
    }

    #[test]
    #[trace("FR-058-AC-11", "FSpec-FR-331-AC-104")]
    fn linked_scalar_default_skips_configured_z3_and_validates_primary() {
        check_linked_scalar_settlement(ScalarExecution::AlternateConfiguredOff);
    }

    #[test]
    #[trace("FR-058-AC-11", "FSpec-FR-331-AC-104")]
    fn linked_scalar_attributes_only_started_alternate_queries() {
        for execution in [
            ScalarExecution::AlternateProbeRefused,
            ScalarExecution::AlternateLost,
            ScalarExecution::AlternateStopped,
            ScalarExecution::Disagreement,
            ScalarExecution::PrimaryLostWithAlternate,
        ] {
            check_linked_scalar_settlement(execution);
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum ScalarExecution {
        PrimaryLost,
        PrimaryStepLimit,
        AlternateConfiguredOff,
        AlternateProbeRefused,
        AlternateLost,
        AlternateStopped,
        Disagreement,
        PrimaryLostWithAlternate,
    }

    fn check_linked_scalar_settlement(execution: ScalarExecution) {
        use std::{cell::Cell, rc::Rc};

        use filament_exact::{Bounds, Origin, Role, StorageBudget, StorageClass};
        use filament_semantic_value::{
            checking::{CheckMode, CheckingLimits},
            provenance::OccurrenceKey,
        };
        use fsl_analyze::analyze::{
            analyze, analyze_with_evidence, AnalyzeLimits, AnalyzeRequest, ClaimItem,
            DeadlineSupply, NegotiatedItem, SourceProvision, SubjectBinding,
        };
        use fsl_foundation::{evidence::EvidenceMode, SourceIdentity};
        use fsl_package::CheckedPackage;
        use fsl_route::{request::ExtentClassification, routing::RouteDisposition};

        use ScalarExecution::*;
        const PRIMARY_VERSION: &[u8] = b"cvc5 1.4.2\n";
        const ALTERNATE_VERSION: &[u8] = b"Z3 version 4.16.0\n";
        const UNLISTED_VERSION: &[u8] = b"Z3 version 0.0.0\n";
        const STEP_STOP: &[u8] = b"(incomplete RESOURCEOUT)\nunknown\n";
        let step_stop = execution == PrimaryStepLimit;
        let primary_lost = matches!(execution, PrimaryLost | PrimaryLostWithAlternate);
        let alternate_started = matches!(
            execution,
            AlternateStopped | Disagreement | PrimaryLostWithAlternate
        );
        let source = b"language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function Rule using v(s: Set<Integer>): Boolean pure { forall(x in s: x > 0) }";
        let cancel = Cancel::new();
        let bounds = Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, cancel.clone());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let parsed = fsl_cst::parse(
            &fsl_cst::ParserContext::new(),
            SourceIdentity::new("qsl", "linked-loss"),
            "linked-loss.fsl",
            source,
            fsl_cst::SyntaxLimits::default(),
        )
        .unwrap();
        let graph = fsl_semantics::check::PackageDeclarations::assemble(
            parsed.source().reference().clone(),
            "linked-loss".to_owned(),
            fsl_forms::build_unit(&parsed).unwrap(),
            fsl_semantics::model::intake::SelectedModels::default(),
            Vec::new(),
            &bounds,
            &storage,
        )
        .unwrap()
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .unwrap();
        let package = CheckedPackage::link(graph);
        let graph = package.checker_record();
        let function = graph.checked().functions().callable("Rule").unwrap();
        let body = graph
            .semantic_graph()
            .node(function.identity().clone())
            .unwrap()
            .function_body()
            .unwrap();
        let origin = ["declaration", "claim"]
            .into_iter()
            .map(|role| {
                Origin::construct(
                    Role::construct(role.to_owned(), &bounds, &storage).unwrap(),
                    0,
                    &bounds,
                    &storage,
                )
                .unwrap()
            })
            .find(|origin| {
                graph
                    .checked()
                    .occurrences()
                    .resolve(&body, origin)
                    .is_some()
            })
            .unwrap();
        let (descriptor, unpaired_engine) =
            linked_smt_engine("/fixture/cvc5".into(), None).unwrap();
        let engine = if execution == PrimaryLost {
            unpaired_engine
        } else {
            let capture = if step_stop {
                2 * PRIMARY_VERSION.len() + STEP_STOP.len()
            } else {
                4096
            };
            let provider = ScalarSmtProvider::new(
                ScalarSmtSolverSelection {
                    executable: "/fixture/cvc5".into(),
                    arguments: Vec::new(),
                },
                Some(Z3SolverSelection {
                    executable: "/fixture/z3".into(),
                    arguments: Vec::new(),
                }),
                ProcessLimits {
                    input_bytes: NonZeroUsize::new(1 << 20).unwrap(),
                    output_bytes: NonZeroUsize::new(capture).unwrap(),
                    wall_clock: Duration::from_secs(30),
                    memory_bytes: None,
                },
                SmtEncodingLimits::default(),
            );
            let adapter =
                BackendTool::new("filament-contract-codegen", env!("CARGO_PKG_VERSION")).unwrap();
            Engine::external(descriptor.clone(), adapter, Box::new(provider)).unwrap()
        };
        let mut engines = Engines::fsl().unwrap();
        engines.with(engine).unwrap();
        let candidate = Candidate::new(descriptor.id().clone());
        let index = RequestIndex::new(5);
        let mut item = ClaimItem::new(
            &package,
            index,
            OccurrenceKey::new(body, origin),
            Capability::ValueValidity,
            ExtentClassification::Unbounded {
                finite_bound_available: false,
            },
            &bounds,
            &storage,
        )
        .unwrap();
        item.backend = Some(descriptor.id().clone());
        item.candidates = vec![candidate.clone()];
        let models =
            fsl_model_intake::package_input(std::iter::empty::<&[u8]>(), &bounds, &storage)
                .unwrap();
        let request = AnalyzeRequest {
            binding: SubjectBinding {
                packages: &models,
                snapshots: &Default::default(),
                initial: Vec::new(),
                universes: Vec::new(),
                universe_selectors: Vec::new(),
            },
            items: vec![NegotiatedItem {
                item,
                disposition: RouteDisposition::Supported(candidate),
                diagnostic: None,
            }],
            provision: SourceProvision::single(graph.source(), source),
            certification: Default::default(),
            invocation: None,
        };
        let calls = Rc::new(Cell::new(0));
        let observed = Rc::clone(&calls);
        let complete = || ProcessOutcome::Completed {
            success: true,
            exit_code: Some(0),
            signal: None,
        };
        let mut invocations = Vec::from([
            (false, true, true, Some(PRIMARY_VERSION), complete()),
            (false, true, true, Some(PRIMARY_VERSION), complete()),
            if primary_lost {
                (false, false, false, None, ProcessOutcome::MissingTool)
            } else {
                (
                    false,
                    false,
                    true,
                    Some(if step_stop { STEP_STOP } else { b"unsat\n" }),
                    complete(),
                )
            },
        ]);
        match execution {
            PrimaryLost | PrimaryStepLimit | AlternateConfiguredOff => {}
            AlternateProbeRefused => {
                invocations.extend([
                    (true, true, true, Some(UNLISTED_VERSION), complete()),
                    (true, true, true, Some(UNLISTED_VERSION), complete()),
                ]);
            }
            _ => {
                invocations.extend([
                    (true, true, true, Some(ALTERNATE_VERSION), complete()),
                    (true, true, true, Some(ALTERNATE_VERSION), complete()),
                ]);
                invocations.push(match execution {
                    AlternateLost => (true, false, false, None, ProcessOutcome::MissingTool),
                    AlternateStopped => (
                        true,
                        false,
                        true,
                        None,
                        ProcessOutcome::OutputOverLimit {
                            stream: filament_process_runner::launch::CaptureStream::Stdout,
                        },
                    ),
                    Disagreement | PrimaryLostWithAlternate => {
                        (true, false, true, Some(b"sat\n"), complete())
                    }
                    _ => unreachable!(),
                });
            }
        }
        let expected_calls = invocations.len();
        let mut invocations = invocations.into_iter();
        let outcome = super::super::execution::with_test_launcher(
            Box::new(move |request, _| {
                observed.set(observed.get() + 1);
                let (alternate, probe, started, stdout, outcome) =
                    invocations.next().expect("unexpected solver launch");
                assert_eq!(
                    request.executable,
                    PathBuf::from(if alternate {
                        "/fixture/z3"
                    } else {
                        "/fixture/cvc5"
                    })
                );
                assert_eq!(request.stdin.is_empty(), probe);
                if !probe {
                    assert!(request.stdin.ends_with(b"(check-sat)\n"));
                    if step_stop {
                        assert_eq!(request.limits.output_bytes.get(), STEP_STOP.len());
                    }
                }
                Ok(ProcessRun {
                    executable: request.executable,
                    arguments: request.arguments,
                    limits: request.limits,
                    started,
                    stdout: stdout.map(<[u8]>::to_vec),
                    stderr: None,
                    memory_enforcement_error: None,
                    outcome,
                })
            }),
            || {
                let limits = AnalyzeLimits::published(DeadlineSupply::Unbounded);
                if execution == AlternateConfiguredOff {
                    analyze(&package, &request, &engines, &limits, &cancel)
                } else {
                    analyze_with_evidence(
                        &package,
                        &request,
                        &engines,
                        &limits,
                        EvidenceMode::Checked,
                        &cancel,
                    )
                }
                .unwrap()
                .into_value()
            },
        );
        assert_eq!(calls.get(), expected_calls, "{execution:?}");
        let [record] = outcome.records.as_slice() else {
            panic!("one selected terminal")
        };
        assert_eq!(record.request_index(), index);
        assert!(!record.settled_by_disposition());
        if step_stop {
            assert!(matches!(
                record.value(),
                crate::replay::TerminalValue::Incomplete(crate::replay::IncompleteCause::Stopped { stop })
                    if stop.setting == Some("smt.max_solver_steps") && stop.needed.is_none()
            ));
        } else if primary_lost {
            assert!(matches!(
                record.value(),
                crate::replay::TerminalValue::Failed
            ));
            assert_eq!(record.diagnostic().unwrap().cause(), "tool-unavailable");
            assert_eq!(record.diagnostic_detail().unwrap()["absent"], "cvc5");
        } else if execution == Disagreement {
            assert!(matches!(
                record.value(),
                crate::replay::TerminalValue::Inconclusive(_)
            ));
        } else if execution == AlternateConfiguredOff {
            // The solver's UNSAT conflicts with the native check on the singleton {0}.
            assert!(matches!(
                record.value(),
                crate::replay::TerminalValue::Inconclusive(
                    fsl_replay_base::proof_result::InconclusiveCause::ReplayParity(_)
                )
            ));
            assert_eq!(outcome.details[0].checking, "not-checked");
        }
        let accounting = outcome.details[0].accounting.as_ref().unwrap();
        if alternate_started {
            let tool = accounting
                .cross_check_tool()
                .unwrap_or_else(|| panic!("{execution:?} started an alternate: {accounting:?}"));
            assert_eq!(
                (tool.name(), tool.version()),
                ("z3", "4.16.0"),
                "{execution:?}"
            );
        } else {
            assert!(accounting.cross_check_tool().is_none(), "{execution:?}");
        }
        if primary_lost {
            assert!(accounting.tool().is_none(), "{execution:?}");
        } else if execution == AlternateConfiguredOff {
            let tool = accounting.tool().expect("primary solver ran");
            assert_eq!((tool.name(), tool.version()), ("cvc5", "1.4.2"));
        }
    }
}
