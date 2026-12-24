// SPDX-License-Identifier: AGPL-3.0-or-later

//! Production execution and FSL settlement for one temporal SMT proof.

use std::{
    ffi::{OsStr, OsString},
    fmt,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use filament_exact::Cancel;
use filament_process_runner::process::ProcessError;
use fsl_eval::context::EvalContext;
use fsl_eval::smt::SmtQueryKind;
use fsl_foundation::budget::OutputAdmission;
use fsl_replay_base::{
    certificate::closure::vocabulary::CertificateRequest, limits::CertificateCheckLimits,
    proof_result::TerminalValue,
};
use fsl_replay_certificate_check::certificate::smt::{
    ProofFormat, RefutedQuery, SmtProofBasis, SmtProofCertificate, SmtProofOutcome,
};
use ix_trace_rs::implements;

use super::{
    captured_alethe_proof, next_attempt, parse_solver_status, ProcessLimits, ProcessOutcome,
    ProcessRequest, ProcessRun, SolverRunError, SolverStatus,
};

/// A genuine FSL query and the direct process invocation that answered it.
#[derive(Debug)]
pub struct TemporalProofQuery {
    kind: SmtQueryKind,
    attempt: NonZeroU64,
    query_bytes: Vec<u8>,
    proof_bytes: Option<Vec<u8>>,
    status: SolverStatus,
    process: ProcessRun,
}

impl TemporalProofQuery {
    /// The FR-315 query kind submitted to the solver.
    #[must_use]
    pub fn kind(&self) -> SmtQueryKind {
        self.kind
    }

    /// The distinct CG invocation identity.
    #[must_use]
    pub fn attempt(&self) -> NonZeroU64 {
        self.attempt
    }

    /// The exact canonical query bytes sent on stdin.
    #[must_use]
    pub fn query_bytes(&self) -> &[u8] {
        &self.query_bytes
    }

    /// Alethe proof bytes captured from this invocation, when present.
    #[must_use]
    pub fn proof_bytes(&self) -> Option<&[u8]> {
        self.proof_bytes.as_deref()
    }

    /// The interpreted response or typed non-success.
    #[must_use]
    pub fn status(&self) -> SolverStatus {
        self.status
    }

    /// The bounded process evidence for this query.
    #[must_use]
    pub fn process(&self) -> &ProcessRun {
        &self.process
    }
}

/// The result of running the temporal proof queries.
#[derive(Debug)]
pub enum TemporalSmtProofResult {
    /// At least one solver invocation was not a completed `Unsat` query.
    /// No FSL proof outcome or terminal value was constructed.
    NonProof {
        /// The complete typed query records, in FSL query order.
        queries: Vec<TemporalProofQuery>,
        /// The first query that did not supply an `Unsat` response.
        status: SolverStatus,
        /// The separate Z3 cross-check evidence supplied to FSL on proof outcomes.
        cross_check: super::z3::Z3CrossCheckResult,
    },
    /// FSL's certificate check reached an original typed expansion failure
    /// before producing a terminal settlement.
    Stopped {
        /// The proof outcome submitted to FSL.
        outcome: SmtProofOutcome,
        /// The original typed reason FSL stopped settlement.
        stop: fsl_eval::simulation::ExpansionFailure,
        /// The complete typed query records, in FSL query order.
        queries: Vec<TemporalProofQuery>,
        /// The separate Z3 cross-check evidence supplied to FSL settlement.
        cross_check: super::z3::Z3CrossCheckResult,
    },
    /// FSL accepted the mapped proof basis and certificate for settlement.
    Settled(Box<TemporalSmtProofSettlement>),
}

impl TemporalSmtProofResult {
    /// Query records in FSL order, for either result branch.
    #[must_use]
    pub fn queries(&self) -> &[TemporalProofQuery] {
        match self {
            Self::NonProof { queries, .. } => queries,
            Self::Stopped { queries, .. } => queries,
            Self::Settled(settlement) => &settlement.queries,
        }
    }
}

/// One solver outcome mapped to an FSL `SmtProofOutcome` and settled by FSL.
#[derive(Debug)]
pub struct TemporalSmtProofSettlement {
    /// The proof basis and certificate offered to FSL.
    pub outcome: SmtProofOutcome,
    /// The genuine solver invocations that supplied the certificate fields.
    pub queries: Vec<TemporalProofQuery>,
    /// The separate Z3 cross-check evidence supplied to FSL settlement.
    pub cross_check: super::z3::Z3CrossCheckResult,
    /// FSL's settlement carrying the same cross-check run for FR-290.
    pub fsl_settlement: crate::replay::SmtProofSettlement,
}

impl TemporalSmtProofSettlement {
    /// FSL's terminal value, borrowed from the retained settlement.
    #[must_use]
    pub fn terminal(&self) -> &TerminalValue {
        self.fsl_settlement.value()
    }
}

/// Why the production adapter could not prepare or execute a temporal query.
#[derive(Debug)]
pub enum TemporalSmtProofError {
    /// FSL refused to encode the selected query.
    Encoding {
        /// The rejected query kind.
        kind: SmtQueryKind,
        /// FSL's original refusal.
        refusal: crate::replay::SmtEncodingRefusal,
    },
    /// CG could not produce a trustworthy bounded process record.
    Solver {
        /// The query whose process failed.
        kind: SmtQueryKind,
        /// The original runner error.
        error: SolverRunError,
    },
    /// FSL could not retain the original terminal settlement under the request output budget.
    Settlement(crate::replay::ModelCheckSettlementError),
}

impl fmt::Display for TemporalSmtProofError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding { kind, refusal } => {
                write!(
                    formatter,
                    "FSL refused {} query encoding: {refusal:?}",
                    kind.name()
                )
            }
            Self::Solver { kind, error } => {
                write!(formatter, "{} query solver run: {error}", kind.name())
            }
            Self::Settlement(error) => write!(formatter, "FSL proof settlement: {error}"),
        }
    }
}

impl std::error::Error for TemporalSmtProofError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Encoding { refusal, .. } => Some(refusal),
            Self::Solver { error, .. } => Some(error),
            Self::Settlement(error) => Some(error),
        }
    }
}

/// Run FR-315's temporal query or query pair, map complete solver evidence to
/// `SmtProofOutcome`, and pass that outcome through FSL's certificate checker.
///
/// CG creates no terminal value itself: non-proof process results remain
/// typed evidence, and every proof outcome is settled by
/// [`crate::replay::settle_smt_proof_with_evidence`].
#[implements("FR-290-AC-21", "FR-045-AC-3")]
pub fn run_and_settle_temporal_smt_proof(
    request: &CertificateRequest<'_>,
    basis: SmtProofBasis,
    executable: &Path,
    arguments: &[OsString],
    z3_selection: Option<&super::z3::Z3SolverSelection>,
    process_limits: ProcessLimits,
    certificate_limits: &CertificateCheckLimits,
    output_owner: &mut OutputAdmission,
    eval: &mut EvalContext<'_>,
    cancel: &Cancel,
) -> Result<TemporalSmtProofResult, TemporalSmtProofError> {
    run_and_settle_temporal_smt_proof_with(
        request,
        basis,
        executable,
        arguments,
        z3_selection,
        process_limits,
        certificate_limits,
        output_owner,
        eval,
        cancel,
        super::run_bounded_process,
    )
}

#[allow(clippy::too_many_arguments)] // The production inputs and injected runner stay explicit.
#[implements("FR-290-AC-21", "FR-045-AC-3", "FR-290-AC-16")]
fn run_and_settle_temporal_smt_proof_with(
    request: &CertificateRequest<'_>,
    basis: SmtProofBasis,
    executable: &Path,
    arguments: &[OsString],
    z3_selection: Option<&super::z3::Z3SolverSelection>,
    process_limits: ProcessLimits,
    certificate_limits: &CertificateCheckLimits,
    output_owner: &mut OutputAdmission,
    eval: &mut EvalContext<'_>,
    cancel: &Cancel,
    mut invoke: impl FnMut(ProcessRequest) -> Result<ProcessRun, ProcessError>,
) -> Result<TemporalSmtProofResult, TemporalSmtProofError> {
    let kinds = query_kinds(basis);
    let mut encoded_queries = Vec::with_capacity(kinds.len());
    for kind in kinds {
        let query_bytes = crate::replay::encode_smt_query(
            &request.subject,
            request.item,
            kind,
            &request.smt_encoding,
            eval,
        )
        .map_err(|refusal| TemporalSmtProofError::Encoding { kind, refusal })?;
        encoded_queries.push((kind, query_bytes));
    }
    let mut queries = Vec::with_capacity(encoded_queries.len());
    for (kind, query_bytes) in &encoded_queries {
        let attempt =
            next_attempt().map_err(|error| TemporalSmtProofError::Solver { kind: *kind, error })?;
        let process = invoke(ProcessRequest {
            executable: PathBuf::from(executable),
            arguments: arguments.to_vec(),
            stdin: query_bytes.clone(),
            limits: process_limits,
            cancel: cancel.clone(),
        })
        .map_err(|error| TemporalSmtProofError::Solver {
            kind: *kind,
            error: SolverRunError::Process(error),
        })?;
        queries.push(TemporalProofQuery::new(
            *kind,
            attempt,
            query_bytes.clone(),
            process,
        ));
    }
    let cross_check = super::z3::run_z3_cross_check_with(
        &encoded_queries,
        z3_selection,
        process_limits,
        cancel,
        invoke,
    );

    let Some(outcome) = map_proof_outcome(basis, &queries) else {
        let status = queries
            .iter()
            .find(|query| query.status != SolverStatus::Unsat)
            .map_or(SolverStatus::ProcessFailed, |query| query.status);
        return Ok(TemporalSmtProofResult::NonProof {
            queries,
            status,
            cross_check,
        });
    };
    let fsl_settlement = crate::replay::settle_smt_proof_with_evidence(
        request,
        &outcome,
        Some(cross_check.run.clone()),
        certificate_limits,
        output_owner,
        eval,
    );
    project_fsl_settlement(outcome, queries, cross_check, fsl_settlement)
}

#[implements("FR-290-AC-21", "FR-045-AC-3")]
fn project_fsl_settlement(
    outcome: SmtProofOutcome,
    queries: Vec<TemporalProofQuery>,
    cross_check: super::z3::Z3CrossCheckResult,
    settlement: Result<crate::replay::SmtProofSettlement, crate::replay::ModelCheckSettlementError>,
) -> Result<TemporalSmtProofResult, TemporalSmtProofError> {
    let fsl_settlement = match settlement {
        Ok(settlement) => settlement,
        Err(crate::replay::ModelCheckSettlementError::NativeConstruction(stop)) => {
            return Ok(TemporalSmtProofResult::Stopped {
                outcome,
                stop,
                queries,
                cross_check,
            });
        }
        Err(error) => return Err(TemporalSmtProofError::Settlement(error)),
    };
    Ok(TemporalSmtProofResult::Settled(Box::new(
        TemporalSmtProofSettlement {
            outcome,
            queries,
            cross_check,
            fsl_settlement,
        },
    )))
}

impl TemporalProofQuery {
    #[implements("FR-045-AC-3", "FR-290-AC-16")]
    fn new(
        kind: SmtQueryKind,
        attempt: NonZeroU64,
        query_bytes: Vec<u8>,
        process: ProcessRun,
    ) -> Self {
        let mut status = match &process.outcome {
            ProcessOutcome::MissingTool => SolverStatus::MissingTool,
            ProcessOutcome::InputOverLimit => SolverStatus::StoppedAtInputLimit,
            ProcessOutcome::TimedOut => SolverStatus::StoppedAtWallClockLimit,
            ProcessOutcome::OutputOverLimit { .. } => SolverStatus::StoppedAtOutputLimit,
            ProcessOutcome::MemoryLimitExceeded => SolverStatus::StoppedAtMemoryLimit,
            ProcessOutcome::MemoryEnforcementUnavailable { .. } => SolverStatus::ProcessFailed,
            ProcessOutcome::MemoryObservationFailed { .. } => SolverStatus::ProcessFailed,
            ProcessOutcome::Cancelled { .. } => SolverStatus::Cancelled,
            ProcessOutcome::Completed { success: true, .. } if process.started => process
                .stdout
                .as_deref()
                .map(parse_solver_status)
                .unwrap_or(SolverStatus::MalformedResponse),
            ProcessOutcome::Completed { .. }
            | ProcessOutcome::OutputUnread { .. }
            | ProcessOutcome::InputUnread { .. } => SolverStatus::ProcessFailed,
        };
        let proof_bytes =
            if status == SolverStatus::Unsat && cvc5_proof_dump_selected(&process.arguments) {
                match process.stdout.as_deref().map(captured_alethe_proof) {
                    Some(Ok(Some(proof))) => Some(proof.to_vec()),
                    Some(Err(error)) => {
                        status = error;
                        None
                    }
                    Some(Ok(None)) | None => None,
                }
            } else {
                None
            };
        Self {
            kind,
            attempt,
            query_bytes,
            proof_bytes,
            status,
            process,
        }
    }
}

fn query_kinds(basis: SmtProofBasis) -> Vec<SmtQueryKind> {
    match basis {
        SmtProofBasis::BoundedComplete { depth } => {
            vec![SmtQueryKind::Unrolling { depth }]
        }
        SmtProofBasis::Inductive { depth } => vec![
            SmtQueryKind::InductionBase { depth },
            SmtQueryKind::InductionStep { depth },
        ],
    }
}

fn map_proof_outcome(
    basis: SmtProofBasis,
    queries: &[TemporalProofQuery],
) -> Option<SmtProofOutcome> {
    let expected = query_kinds(basis);
    if queries.len() != expected.len()
        || queries
            .iter()
            .zip(expected.iter())
            .any(|(query, expected)| query.kind != *expected || query.status != SolverStatus::Unsat)
    {
        return None;
    }
    let certificate =
        match (basis, queries) {
            (SmtProofBasis::BoundedComplete { .. }, [unrolling]) => unrolling
                .proof_bytes
                .as_ref()
                .map(|proof| SmtProofCertificate::BoundedComplete {
                    format: ProofFormat::Alethe,
                    unrolling: RefutedQuery {
                        query: unrolling.query_bytes.clone(),
                        proof: proof.clone(),
                    },
                }),
            (SmtProofBasis::Inductive { .. }, [base, step]) => {
                match (base.proof_bytes.as_ref(), step.proof_bytes.as_ref()) {
                    (Some(base_proof), Some(step_proof)) => Some(SmtProofCertificate::Inductive {
                        format: ProofFormat::Alethe,
                        base: RefutedQuery {
                            query: base.query_bytes.clone(),
                            proof: base_proof.clone(),
                        },
                        step: RefutedQuery {
                            query: step.query_bytes.clone(),
                            proof: step_proof.clone(),
                        },
                    }),
                    _ => None,
                }
            }
            _ => return None,
        };
    Some(SmtProofOutcome { basis, certificate })
}

fn cvc5_proof_dump_selected(arguments: &[OsString]) -> bool {
    arguments
        .iter()
        .any(|argument| argument.as_os_str() == OsStr::new("--dump-proofs"))
        && arguments
            .iter()
            .any(|argument| argument.as_os_str() == OsStr::new("--proof-format-mode=alethe"))
}

#[cfg(test)]
#[path = "../../../../../tests/it/routed_smt_temporal.rs"]
mod tests;
