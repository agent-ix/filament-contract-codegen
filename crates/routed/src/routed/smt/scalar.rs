//! CG-owned process evidence for FSL-authored linked scalar SMT queries.
//!
//! The module retains FSL's authenticated provider selection and query token.
//! It only runs the bounded process and exposes same-invocation streams back
//! through FSL's evidence traits; it does not interpret models or decide proof.

use std::{
    ffi::OsString,
    fmt,
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use filament_exact::Cancel;
use filament_process_runner::version::ToolVersionSet;
use fsl_analyze::provider::{
    InductionSelectionRefusal, ProviderAnswer, ProviderPluginInput, ProviderTarget,
    ProviderVerdict, ScalarQueryInconclusiveCause, TemporalSmtAnswerRefusal,
};
use fsl_eval::context::EvalContext;
use fsl_foundation::budget::OutputAdmission;
use fsl_foundation::RequestIndex;
use fsl_replay_base::limits::SmtRunLimits;
use fsl_replay_base::outcome::accounting::{AccountingError, BackendTool};
use ix_trace_rs::implements;

use super::execution::{CheckedSolver, CheckedSolverRun, ItemBudget, SolverRunLimits, SolverTool};
use super::provider::{
    primary_tool_unavailable, retain_primary_tool, settle_hyper_item, settle_refinement_item,
    settle_temporal_item, SolverGroup,
};
use super::z3::{checked_z3_tool, single_cross_check, Z3SolverSelection};
use super::{
    captured_alethe_proof, cvc5_proof_dump_selected, next_attempt, ProcessLimits, ProcessRun,
    SolverRunError, SolverStatus,
};

/// FSL's authenticated provider item/target selection and encoded query.
#[derive(Clone)]
pub struct ScalarInvocationSelection<'selection, 'request> {
    provider_selection: fsl_analyze::provider::ScalarQuerySelection<'selection, 'request>,
    query: crate::replay::ScalarSmtQuery,
}

impl<'selection, 'request> ScalarInvocationSelection<'selection, 'request> {
    fn from_fsl(
        provider_selection: fsl_analyze::provider::ScalarQuerySelection<'selection, 'request>,
        query: crate::replay::ScalarSmtQuery,
    ) -> Self {
        Self {
            provider_selection,
            query,
        }
    }

    /// Return FSL's authenticated request, item and paired-target selection.
    #[must_use]
    pub fn provider_selection(
        &self,
    ) -> &fsl_analyze::provider::ScalarQuerySelection<'selection, 'request> {
        &self.provider_selection
    }

    /// Return FSL's opaque query binding and immutable canonical bytes.
    #[must_use]
    pub fn fsl_query(&self) -> &crate::replay::ScalarSmtQuery {
        &self.query
    }
}

/// Why Codegen could not prepare an FSL-authenticated scalar query.
pub enum ScalarQueryPreparationError<'selection, 'request> {
    /// The provider request could not authenticate the selected item and target.
    Selection(fsl_analyze::provider::ScalarQuerySelectionRefusal),
    /// FSL refused to encode the selected source obligation.
    Encoding {
        /// The authenticated item and target that FSL selected.
        selection: fsl_analyze::provider::ScalarQuerySelection<'selection, 'request>,
        /// FSL's exact typed refusal.
        refusal: fsl_analyze::provider::ScalarQueryEncodingRefusal,
    },
}

impl fmt::Debug for ScalarQueryPreparationError<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Selection(refusal) => formatter.debug_tuple("Selection").field(refusal).finish(),
            Self::Encoding { refusal, .. } => formatter
                .debug_struct("Encoding")
                .field("refusal", refusal)
                .finish_non_exhaustive(),
        }
    }
}

impl fmt::Display for ScalarQueryPreparationError<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Selection(error) => write!(formatter, "FSL scalar selection: {error}"),
            Self::Encoding { refusal, .. } => {
                write!(formatter, "FSL scalar encoding: {refusal}")
            }
        }
    }
}

impl std::error::Error for ScalarQueryPreparationError<'_, '_> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Selection(error) => Some(error),
            Self::Encoding { refusal, .. } => Some(refusal),
        }
    }
}

/// Authenticate one provider item/target pair and ask FSL for its actual query.
///
/// The same mutable request owner is forwarded to FSL's encoder. Codegen does
/// not construct or rewrite the scalar formula.
#[implements("FR-058-AC-1", "FR-058-AC-3", "FR-058-AC-5")]
pub fn prepare_scalar_query<'selection, 'request>(
    request: &'selection fsl_analyze::provider::ProviderRequest<'request>,
    request_index: RequestIndex,
    limits: &crate::replay::SmtEncodingLimits,
    output_admission: &mut OutputAdmission,
    exec: &EvalContext<'_>,
) -> Result<
    ScalarInvocationSelection<'selection, 'request>,
    ScalarQueryPreparationError<'selection, 'request>,
> {
    let provider_selection = request
        .scalar_query_selection(request_index)
        .map_err(ScalarQueryPreparationError::Selection)?;
    let query = fsl_analyze::provider::encode_scalar_smt_query(
        &provider_selection,
        limits,
        output_admission,
        exec,
    )
    .map_err(|refusal| ScalarQueryPreparationError::Encoding {
        selection: provider_selection,
        refusal,
    })?;
    Ok(ScalarInvocationSelection::from_fsl(
        provider_selection,
        query,
    ))
}

/// Direct solver selection and argument vector for one scalar invocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScalarSmtSolverSelection {
    /// Absolute executable path selected by the caller.
    pub executable: PathBuf,
    /// Direct arguments passed without shell interpretation.
    pub arguments: Vec<OsString>,
}

/// Linked FSL provider using the shared bounded runner for checked SMT selections.
#[derive(Debug)]
pub struct ScalarSmtProvider {
    primary: ScalarSmtSolverSelection,
    z3: Option<Z3SolverSelection>,
    process_limits: ProcessLimits,
    encoding_limits: crate::replay::SmtEncodingLimits,
}

impl ScalarSmtProvider {
    /// Configure cvc5, optional Z3, scalar encoding limits and per-process ceilings.
    pub fn new(
        primary: ScalarSmtSolverSelection,
        z3: Option<Z3SolverSelection>,
        process_limits: ProcessLimits,
        encoding_limits: crate::replay::SmtEncodingLimits,
    ) -> Self {
        Self {
            primary,
            z3,
            process_limits,
            encoding_limits,
        }
    }
}

impl fsl_analyze::provider::ExternalProvider for ScalarSmtProvider {
    #[implements(
        "FR-058-AC-1",
        "FR-058-AC-3",
        "FR-058-AC-5",
        "FR-058-AC-6",
        "FR-058-AC-9",
        "FR-058-AC-11"
    )]
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        let deadline = Instant::now().checked_add(Duration::from_millis(request.deadline_ms()));
        let caller = request.exec();
        let mut answers = Vec::with_capacity(request.items().len());
        for item in request.items() {
            let index = item.index();
            let mut cross_check_tool = None;
            let publish = |answers: &mut Vec<_>,
                           answer: Result<ProviderAnswer, TemporalSmtAnswerRefusal>,
                           tool: Option<BackendTool>| {
                match answer.and_then(|mut answer| {
                    if let Some(tool) = tool {
                        request.attach_smt_cross_check_tool(index, &mut answer, tool)?;
                    }
                    Ok(answer)
                }) {
                    Ok(answer) => {
                        answers.push(answer);
                        Ok(true)
                    }
                    Err(TemporalSmtAnswerRefusal::Accounting(
                        AccountingError::OutputAdmission(failure),
                    )) => Err(failure),
                    Err(_) => Ok(false),
                }
            };
            let query_limits = request
                .smt_run_limits(index)
                .expect("each selected provider item has an admitted SMT limit pair");
            let enclosing_memory = caller
                .builder()
                .bound()
                .saturating_sub(caller.builder().live());
            let mut budget = ItemBudget::under(
                SolverRunLimits {
                    process: self.process_limits,
                    deadline,
                    query: query_limits,
                },
                caller.bounds().cancel(),
                Some(enclosing_memory),
            );
            let bounds = budget
                .proof()
                .scoped_bounds(caller.bounds().limits().clone());
            let mut exec =
                EvalContext::route_root_with_owner(&bounds, budget.proof().memory().clone());
            let group = SolverGroup {
                primary: &self.primary,
                z3: self.z3.as_ref(),
                budget: &mut budget,
                cross_check_tool: &mut cross_check_tool,
                cancel,
            };
            let native_answer = match request.targets().get(index.get()) {
                Some(ProviderTarget::Temporal(selection)) => Some(settle_temporal_item(
                    request,
                    index,
                    selection,
                    group,
                    output_admission,
                    &mut exec,
                )),
                Some(ProviderTarget::Refinement(selection)) => Some(settle_refinement_item(
                    request, index, selection, group, &mut exec,
                )),
                Some(ProviderTarget::Hyper(selection)) => Some(settle_hyper_item(
                    request, index, selection, group, &mut exec,
                )),
                _ => None,
            };
            if let Some(answer) = native_answer {
                if !publish(&mut answers, answer, cross_check_tool)? {
                    return Ok(answers);
                }
                continue;
            }
            match request.induction_selection(index) {
                Ok(selection) => {
                    match super::induction::settle(
                        request,
                        &selection,
                        SolverGroup {
                            primary: &self.primary,
                            z3: self.z3.as_ref(),
                            budget: &mut budget,
                            cross_check_tool: &mut cross_check_tool,
                            cancel: caller.bounds().cancel(),
                        },
                        &self.encoding_limits,
                        output_admission,
                        &mut exec,
                    )? {
                        Some(answer) => {
                            if !publish(&mut answers, Ok(answer), cross_check_tool)? {
                                return Ok(answers);
                            }
                        }
                        None => return Ok(answers),
                    }
                    continue;
                }
                Err(
                    InductionSelectionRefusal::NoInduction
                    | InductionSelectionRefusal::Selection(_),
                ) => {}
                Err(refusal) => {
                    match request.induction_selection_refusal_answer(index, &refusal) {
                        Ok(answer) => answers.push(answer),
                        Err(_) => return Ok(answers),
                    }
                    continue;
                }
            }
            let selection = match prepare_scalar_query(
                request,
                index,
                &self.encoding_limits,
                output_admission,
                &exec,
            ) {
                Ok(selection) => selection,
                Err(ScalarQueryPreparationError::Selection(refusal)) => {
                    match fsl_analyze::provider::scalar_query_selection_refusal_answer(
                        index, refusal, &exec,
                    ) {
                        Ok(answer) => answers.push(answer),
                        Err(_) => return Ok(answers),
                    }
                    continue;
                }
                Err(ScalarQueryPreparationError::Encoding { selection, refusal }) => {
                    match fsl_analyze::provider::scalar_smt_encoding_refusal_answer(
                        &selection, refusal, &exec,
                    ) {
                        Ok(answer) => answers.push(answer),
                        Err(
                            fsl_analyze::provider::ScalarQueryEncodingRefusal::OutputAdmission(
                                failure,
                            ),
                        ) => return Err(failure),
                        Err(fsl_analyze::provider::ScalarQueryEncodingRefusal::Stopped(_)) => {
                            return Ok(answers);
                        }
                        Err(fsl_analyze::provider::ScalarQueryEncodingRefusal::Encoding(_)) => {
                            return Ok(answers);
                        }
                    }
                    continue;
                }
            };

            let provider_selection = *selection.provider_selection();
            let query = selection.fsl_query().clone();
            let mut primary = match run_scalar_query_with_limits(
                selection.clone(),
                fsl_analyze::provider::ScalarSmtInvocationRole::Primary,
                &self.primary.executable,
                &self.primary.arguments,
                &mut budget,
                cancel.clone(),
            ) {
                Ok(execution) => execution,
                Err(ScalarSmtRunError::Association(refusal)) => {
                    match fsl_analyze::provider::scalar_smt_association_refusal_answer(
                        index, refusal, &exec,
                    ) {
                        Ok(answer) => answers.push(answer),
                        Err(_) => return Ok(answers),
                    }
                    continue;
                }
                Err(ScalarSmtRunError::Solver(_)) => {
                    match fsl_analyze::provider::scalar_smt_attempt_unavailable_answer(
                        &provider_selection,
                        &exec,
                    ) {
                        Ok(answer) => answers.push(answer),
                        Err(_) => return Ok(answers),
                    }
                    continue;
                }
            };
            let z3 = self.z3.as_ref().and_then(|solver| {
                run_scalar_query_with_limits(
                    selection,
                    fsl_analyze::provider::ScalarSmtInvocationRole::Z3,
                    &solver.executable,
                    &solver.arguments,
                    &mut budget,
                    cancel.clone(),
                )
                .ok()
                .filter(|run| {
                    run.checked_version().is_some()
                        && !(matches!(
                            run.status(),
                            SolverStatus::StoppedAtInputLimit | SolverStatus::StoppedAtOutputLimit
                        ) && !run.process().is_some_and(|process| process.started))
                })
            });
            let Ok(cross_check_tool) =
                checked_z3_tool(z3.iter().map(|run| (run.process(), run.checked_version())))
            else {
                return Ok(answers);
            };
            if let Some(stop) = budget.shared_stop() {
                primary.status = stop;
            }
            if let Some(cause) = primary_tool_unavailable(
                primary.status(),
                primary.process(),
                primary.checked_version(),
                primary.process_error(),
            ) {
                let comparison = single_cross_check(z3.as_ref().map(ScalarSmtExecution::status));
                if let Ok(answer) = request.smt_tool_unavailable(index, cause, Some(comparison)) {
                    if !publish(&mut answers, Ok(answer), cross_check_tool)? {
                        return Ok(answers);
                    }
                    continue;
                }
            }
            let evidence = ScalarSmtExecutionPair::new(primary, z3);
            let settled = fsl_analyze::provider::settle_scalar_smt_provider_answer(
                &provider_selection,
                &query,
                &evidence,
                &mut exec,
            );
            let mut answer = match admit_scalar_handoff(settled, &budget) {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => return Ok(answers),
                Err(cause) => {
                    let Ok(answer) =
                        ProviderAnswer::new(index, item.kind(), ProviderVerdict::Unknown)
                    else {
                        return Ok(answers);
                    };
                    answer.with_plugin_input(ProviderPluginInput::ScalarSmtInconclusive(cause))
                }
            };
            if evidence
                .primary
                .process()
                .is_some_and(|process| process.started)
                && retain_primary_tool(&mut answer, evidence.primary.checked_version()).is_err()
            {
                return Ok(answers);
            }
            if !publish(&mut answers, Ok(answer), cross_check_tool)? {
                return Ok(answers);
            }
        }
        Ok(answers)
    }
}

fn admit_scalar_handoff<T>(
    settled: T,
    budget: &ItemBudget,
) -> Result<T, ScalarQueryInconclusiveCause> {
    if let Some(cause) = budget.cancellation() {
        return Err(ScalarQueryInconclusiveCause::Cancelled(cause));
    }
    budget.shared_stop().map_or(Ok(settled), |status| {
        Err(ScalarQueryInconclusiveCause::Solver(status))
    })
}

/// Why an FSL query could not be associated with a bounded process attempt.
#[derive(Debug)]
pub enum ScalarSmtRunError {
    /// CG's process attempt counter or bounded runner failed.
    Solver(SolverRunError),
    /// FSL rejected the selection/query/attempt association before spawn.
    Association(fsl_analyze::provider::ScalarSmtAssociationRefusal),
}

impl fmt::Display for ScalarSmtRunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Solver(error) => write!(formatter, "scalar SMT solver: {error}"),
            Self::Association(error) => write!(formatter, "scalar SMT association: {error}"),
        }
    }
}

impl std::error::Error for ScalarSmtRunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Solver(error) => Some(error),
            Self::Association(error) => Some(error),
        }
    }
}

impl From<SolverRunError> for ScalarSmtRunError {
    fn from(error: SolverRunError) -> Self {
        Self::Solver(error)
    }
}

/// An FSL scalar selection paired with its FSL-issued invocation token.
pub struct ScalarQueryAssociation<'selection, 'request> {
    selection: ScalarInvocationSelection<'selection, 'request>,
    invocation: fsl_analyze::provider::ScalarSmtInvocation<'selection, 'request>,
}

impl<'selection, 'request> ScalarQueryAssociation<'selection, 'request> {
    /// The FSL selection and query retained for settlement.
    #[must_use]
    pub fn selection(&self) -> &ScalarInvocationSelection<'selection, 'request> {
        &self.selection
    }

    /// FSL's opaque token binding the selection, query, role and CG attempt.
    #[must_use]
    pub fn invocation(&self) -> &fsl_analyze::provider::ScalarSmtInvocation<'selection, 'request> {
        &self.invocation
    }

    /// The unique CG attempt assigned to this solver invocation.
    #[must_use]
    pub fn attempt(&self) -> std::num::NonZeroU64 {
        self.invocation.attempt()
    }
}

/// One completed bounded solver invocation and its associated FSL token.
pub struct ScalarSmtExecution<'selection, 'request> {
    association: ScalarQueryAssociation<'selection, 'request>,
    status: SolverStatus,
    process: Option<ProcessRun>,
    proof_range: Option<Range<usize>>,
    process_error: Option<SolverRunError>,
    version: Option<ToolVersionSet>,
}

impl<'selection, 'request> ScalarSmtExecution<'selection, 'request> {
    /// Return the FSL-authenticated selection, query and invocation token.
    #[must_use]
    pub fn association(&self) -> &ScalarQueryAssociation<'selection, 'request> {
        &self.association
    }

    /// Return the interpreted status from this invocation's bounded stdout.
    #[must_use]
    pub fn status(&self) -> SolverStatus {
        self.status
    }

    /// Return the retained bounded child record, including both raw streams.
    #[must_use]
    pub fn process(&self) -> Option<&ProcessRun> {
        self.process.as_ref()
    }

    /// Return the bounded-runner mechanism error when no process record exists.
    #[must_use]
    pub fn process_error(&self) -> Option<&SolverRunError> {
        self.process_error.as_ref()
    }

    /// The version independently checked before launching this associated query.
    #[must_use]
    pub fn checked_version(&self) -> Option<&ToolVersionSet> {
        self.version.as_ref()
    }

    /// Return this invocation's raw stdout when it is a complete solver response.
    #[must_use]
    pub fn response_stdout(&self) -> Option<&[u8]> {
        matches!(self.status, SolverStatus::Sat | SolverStatus::Unsat)
            .then_some(())
            .and_then(|()| self.process.as_ref()?.stdout.as_deref())
    }
}

impl fsl_analyze::provider::ScalarSmtInvocationEvidence for ScalarSmtExecution<'_, '_> {
    #[implements("FR-058-AC-3")]
    fn invocation(&self) -> &fsl_analyze::provider::ScalarSmtInvocation<'_, '_> {
        self.association.invocation()
    }

    #[implements("FR-058-AC-3", "FR-058-AC-5")]
    fn status(&self) -> crate::replay::SolverStatus {
        self.status
    }

    #[implements("FR-058-AC-3", "FR-058-AC-4")]
    fn stdout(&self) -> Option<&[u8]> {
        self.process
            .as_ref()
            .and_then(|process| process.stdout.as_deref())
    }

    #[implements("FR-058-AC-3", "FR-058-AC-4")]
    fn model(&self) -> Option<&[u8]> {
        (self.status == SolverStatus::Sat)
            .then_some(())
            .and_then(|()| self.process.as_ref()?.stdout.as_deref())
    }

    #[implements("FR-058-AC-3", "FR-058-AC-4")]
    fn proof(&self) -> Option<&[u8]> {
        let Some(process) = &self.process else {
            return None;
        };
        if self.status != SolverStatus::Unsat || !cvc5_proof_dump_selected(&process.arguments) {
            return None;
        }
        let range = self.proof_range.as_ref()?;
        process.stdout.as_deref()?.get(range.clone())
    }
}

/// Primary cvc5 evidence and the optional independent Z3 evidence.
pub struct ScalarSmtExecutionPair<'selection, 'request> {
    primary: ScalarSmtExecution<'selection, 'request>,
    z3: Option<ScalarSmtExecution<'selection, 'request>>,
}

impl<'selection, 'request> ScalarSmtExecutionPair<'selection, 'request> {
    /// Build the pair from completed Codegen runner results.
    pub fn new(
        primary: ScalarSmtExecution<'selection, 'request>,
        z3: Option<ScalarSmtExecution<'selection, 'request>>,
    ) -> Self {
        Self { primary, z3 }
    }
}

impl fsl_analyze::provider::ScalarSmtExecutionEvidence for ScalarSmtExecutionPair<'_, '_> {
    #[implements("FR-058-AC-6")]
    fn primary(&self) -> &dyn fsl_analyze::provider::ScalarSmtInvocationEvidence {
        &self.primary
    }

    #[implements("FR-058-AC-6")]
    fn z3(&self) -> Option<&dyn fsl_analyze::provider::ScalarSmtInvocationEvidence> {
        self.z3
            .as_ref()
            .map(|execution| execution as &dyn fsl_analyze::provider::ScalarSmtInvocationEvidence)
    }
}

/// Invoke one solver for exactly the bytes retained by FSL's scalar query.
///
/// This uses the shared attempt allocator, bounded child process and status
/// parser. FSL first issues an opaque invocation token; mismatched selections
/// or query bindings return before a process can start.
#[implements("FR-058-AC-3", "FR-058-AC-5")]
pub fn run_scalar_query<'selection, 'request>(
    selection: ScalarInvocationSelection<'selection, 'request>,
    role: fsl_analyze::provider::ScalarSmtInvocationRole,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
) -> Result<ScalarSmtExecution<'selection, 'request>, ScalarSmtRunError> {
    run_scalar_query_with_limits(
        selection,
        role,
        &executable,
        &arguments,
        &mut ItemBudget::new(
            SolverRunLimits {
                process: limits,
                deadline: None,
                query: SmtRunLimits::default(),
            },
            &cancel,
        ),
        cancel,
    )
}

#[implements("FR-058-AC-3", "FR-058-AC-5", "FR-058-AC-11")]
fn run_scalar_query_with_limits<'selection, 'request>(
    selection: ScalarInvocationSelection<'selection, 'request>,
    role: fsl_analyze::provider::ScalarSmtInvocationRole,
    executable: &Path,
    arguments: &[OsString],
    budget: &mut ItemBudget,
    cancel: Cancel,
) -> Result<ScalarSmtExecution<'selection, 'request>, ScalarSmtRunError> {
    use fsl_analyze::provider::ScalarSmtInvocationRole;
    let attempt = next_attempt()?;
    let invocation = fsl_analyze::provider::scalar_smt_invocation(
        selection.provider_selection(),
        selection.fsl_query(),
        attempt,
        role,
    )
    .map_err(ScalarSmtRunError::Association)?;
    let CheckedSolverRun {
        status,
        process,
        version,
        process_error,
        ..
    } = CheckedSolver::new(
        match role {
            ScalarSmtInvocationRole::Primary => SolverTool::Cvc5,
            ScalarSmtInvocationRole::Z3 => SolverTool::Z3,
        },
        executable,
    )
    .run_query(
        arguments.to_vec(),
        invocation.query_bytes(),
        budget,
        cancel.clone(),
    )
    .unwrap_or_else(|error| CheckedSolverRun::refused(error, &cancel));
    let (status, proof_range) = match &process {
        Some(process) => {
            captured_proof_range(status, &process.arguments, process.stdout.as_deref())
        }
        None => (status, None),
    };
    Ok(ScalarSmtExecution {
        association: ScalarQueryAssociation {
            selection,
            invocation,
        },
        status,
        process,
        proof_range,
        process_error,
        version,
    })
}

#[cfg(test)]
mod tests {
    use super::{captured_proof_range, SolverStatus};
    use ix_trace_rs::trace;
    use std::ffi::OsString;

    #[test]
    #[trace("FR-058-AC-5")]
    fn late_scalar_publication_keeps_expiry_and_original_cancellation_distinct() {
        use super::{
            admit_scalar_handoff, ItemBudget, ProviderAnswer, ProviderVerdict, RequestIndex,
            ScalarQueryInconclusiveCause, SolverRunLimits,
        };
        use filament_checked::model::capability::Capability;
        use filament_exact::{Cancel, CancelCause};
        use std::{
            num::NonZeroUsize,
            time::{Duration, Instant},
        };

        let cancel = Cancel::new();
        let mut limits = SolverRunLimits {
            process: super::ProcessLimits {
                input_bytes: NonZeroUsize::new(4096).unwrap(),
                output_bytes: NonZeroUsize::new(4096).unwrap(),
                wall_clock: Duration::from_secs(60),
                memory_bytes: None,
            },
            deadline: None,
            query: Default::default(),
        };
        let proof = || {
            ProviderAnswer::new(
                RequestIndex::new(0),
                Capability::ValueValidity,
                ProviderVerdict::Proved,
            )
            .unwrap()
        };
        assert!(admit_scalar_handoff(proof(), &ItemBudget::new(limits, &cancel)).is_ok());
        limits.deadline = Some(Instant::now());
        let budget = ItemBudget::new(limits, &cancel);
        assert!(matches!(
            admit_scalar_handoff(proof(), &budget),
            Err(ScalarQueryInconclusiveCause::Cancelled(
                CancelCause::Deadline
            ))
        ));
        cancel.cancel(CancelCause::Requested);
        assert!(matches!(
            admit_scalar_handoff(proof(), &budget),
            Err(ScalarQueryInconclusiveCause::Cancelled(
                CancelCause::Deadline
            ))
        ));
        let new_item = ItemBudget::new(limits, &cancel);
        assert!(matches!(
            admit_scalar_handoff(proof(), &new_item),
            Err(ScalarQueryInconclusiveCause::Cancelled(
                CancelCause::Requested
            ))
        ));
    }

    fn proof_arguments() -> Vec<OsString> {
        ["--dump-proofs", "--proof-format-mode=alethe"]
            .into_iter()
            .map(OsString::from)
            .collect()
    }

    #[trace("FR-058-AC-7")]
    #[test]
    fn malformed_selected_proof_is_not_flattened_to_absent_proof() {
        let arguments = proof_arguments();
        assert_eq!(
            captured_proof_range(SolverStatus::Unsat, &arguments, Some(b"unsat\n")),
            (SolverStatus::Unsat, None),
            "a valid unsat response with no proof remains distinct"
        );
        assert_eq!(
            captured_proof_range(
                SolverStatus::Unsat,
                &arguments,
                Some(b"unsat\n((step s0 (cl) :rule resolution) trailing"),
            ),
            (SolverStatus::MalformedResponse, None),
            "malformed proof framing becomes an explicit typed response status"
        );
    }
}

#[implements("FR-058-AC-7")]
fn captured_proof_range(
    status: SolverStatus,
    arguments: &[OsString],
    stdout: Option<&[u8]>,
) -> (SolverStatus, Option<Range<usize>>) {
    if status != SolverStatus::Unsat || !cvc5_proof_dump_selected(arguments) {
        return (status, None);
    }
    let Some(stdout) = stdout else {
        return (SolverStatus::MalformedResponse, None);
    };
    match captured_alethe_proof(stdout) {
        Ok(Some(proof)) => {
            let start = (proof.as_ptr() as usize).saturating_sub(stdout.as_ptr() as usize);
            (status, Some(start..start.saturating_add(proof.len())))
        }
        Ok(None) => (status, None),
        Err(_) => (SolverStatus::MalformedResponse, None),
    }
}
