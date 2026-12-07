// SPDX-License-Identifier: AGPL-3.0-or-later

//! Production execution and FSL settlement for one temporal SMT proof.

use std::{
    ffi::{OsStr, OsString},
    fmt,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use filament_exact::Cancel;
use fsl_foundation::budget::OutputAdmission;
use ix_trace_rs::implements;

use crate::kani::run::process::ProcessError;
use fsl_replay::{
    CertificateCheckLimits, CertificateRequest, ProofFormat, RefutedQuery, SmtProofBasis,
    SmtProofCertificate, SmtProofOutcome, SmtQueryKind, TerminalValue,
};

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
    /// FSL's certificate check reached an original typed expansion stop
    /// before producing a terminal settlement.
    Stopped {
        /// The proof outcome submitted to FSL.
        outcome: SmtProofOutcome,
        /// The original typed reason FSL stopped settlement.
        stop: fsl_eval::simulation::ExpansionStop,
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
    pub fsl_settlement: fsl_replay::SmtProofSettlement,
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
        refusal: fsl_replay::SmtEncodingRefusal,
    },
    /// CG could not produce a trustworthy bounded process record.
    Solver {
        /// The query whose process failed.
        kind: SmtQueryKind,
        /// The original runner error.
        error: SolverRunError,
    },
    /// FSL could not retain the original terminal settlement under the request output budget.
    Settlement(fsl_replay::ModelCheckSettlementError),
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
/// [`fsl_replay::settle_smt_proof_with_evidence`].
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
    cancel: &Cancel,
    mut invoke: impl FnMut(ProcessRequest) -> Result<ProcessRun, ProcessError>,
) -> Result<TemporalSmtProofResult, TemporalSmtProofError> {
    let kinds = query_kinds(basis);
    let mut encoded_queries = Vec::with_capacity(kinds.len());
    for kind in kinds {
        let query_bytes = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            kind,
            &request.smt_encoding,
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
    let fsl_settlement = fsl_replay::settle_smt_proof_with_evidence(
        request,
        &outcome,
        Some(cross_check.run.clone()),
        certificate_limits,
        output_owner,
        cancel,
    );
    project_fsl_settlement(outcome, queries, cross_check, fsl_settlement)
}

#[implements("FR-290-AC-21", "FR-045-AC-3")]
fn project_fsl_settlement(
    outcome: SmtProofOutcome,
    queries: Vec<TemporalProofQuery>,
    cross_check: super::z3::Z3CrossCheckResult,
    settlement: Result<fsl_replay::SmtProofSettlement, fsl_replay::ModelCheckSettlementError>,
) -> Result<TemporalSmtProofResult, TemporalSmtProofError> {
    let fsl_settlement = match settlement {
        Ok(settlement) => settlement,
        Err(fsl_replay::ModelCheckSettlementError::NativeConstruction(stop)) => {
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
mod tests {
    use std::{
        collections::BTreeMap,
        ffi::OsString,
        num::{NonZeroU64, NonZeroUsize},
        path::PathBuf,
        time::Duration,
    };

    use filament_exact::ScalarLimits;
    use fsl_eval::simulation::model::ExpansionLimits;
    use fsl_foundation::budget::OutputAdmissionLimits;
    use fsl_model_intake::ModelPackageInput;
    use fsl_replay::spine::{self, DependencyInput, ParseRequest};
    use fsl_replay::{
        BackendId, CertificateCheckLimits, CertificateRequest, CheckItem, CheckedSubject,
        DomainKey, DomainKind, FiniteBound, ProofBound, ProofFormat, RefutedQuery, RequestIndex,
        SmtEncodingLimits, SmtProofOutcome, SpineLimits, SubjectBinding, SubjectPackage,
        SubjectRunLimits, TerminalRecord, TerminalValue,
    };
    use ix_trace_rs::trace;

    use super::{
        map_proof_outcome, project_fsl_settlement, run_and_settle_temporal_smt_proof,
        OutputAdmission, TemporalProofQuery, TemporalSmtProofResult,
    };
    use crate::kani::run::process::{ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun};
    use crate::routed::smt::SolverStatus;

    fn output_owner() -> OutputAdmission {
        OutputAdmission::new(OutputAdmissionLimits {
            work_units: 1_000_000,
            output_bytes: 1_000_000,
        })
    }

    fn assert_uncertified_proof(actual: &TerminalValue, expected_basis: fsl_replay::ProofBasis) {
        assert_eq!(
            actual.category(),
            filament_semantic_value::catalog::Category::Success
        );
        assert_eq!(actual.proof_basis(), Some(&expected_basis));
        assert_eq!(
            actual.certification(),
            Some(fsl_replay::Certification::Uncertified)
        );
    }

    fn assert_same_proof(actual: &TerminalValue, expected: &TerminalValue) {
        assert_eq!(actual.category(), expected.category());
        assert_eq!(actual.proof_basis(), expected.proof_basis());
        assert_eq!(actual.certification(), expected.certification());
    }

    fn query(kind: fsl_replay::SmtQueryKind, response: &[u8]) -> TemporalProofQuery {
        TemporalProofQuery::new(
            kind,
            NonZeroU64::MIN,
            format!("(query {})", kind.name()).into_bytes(),
            ProcessRun {
                executable: PathBuf::from("/usr/bin/cvc5"),
                arguments: vec![
                    OsString::from("--dump-proofs"),
                    OsString::from("--proof-format-mode=alethe"),
                ],
                limits: ProcessLimits {
                    input_bytes: NonZeroUsize::new(4096).expect("positive input limit"),
                    wall_clock: Duration::from_secs(1),
                    output_bytes: NonZeroUsize::new(4096).expect("positive output limit"),
                    memory_bytes: None,
                },
                started: true,
                stdout: Some(response.to_vec()),
                stderr: Some(Vec::new()),
                outcome: ProcessOutcome::Completed {
                    success: true,
                    exit_code: Some(0),
                    signal: None,
                },
            },
        )
    }

    #[trace("TC-041", "FR-030-AC-19", "FR-045-AC-3", "FR-290-AC-21")]
    #[test]
    fn fsl_expansion_stop_is_preserved_in_the_temporal_result() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let query = query(kind, b"unsat\n");
        let query_bytes = query.query_bytes().to_vec();
        let outcome = SmtProofOutcome {
            basis: fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            certificate: None,
        };
        let stop = fsl_eval::simulation::ExpansionStop::allocation(113);
        let cross_check = super::super::z3::Z3CrossCheckResult {
            run: fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned(),
            },
            queries: Vec::new(),
        };

        let result = project_fsl_settlement(
            outcome.clone(),
            vec![query],
            cross_check,
            Err(fsl_replay::ModelCheckSettlementError::NativeConstruction(
                stop,
            )),
        )
        .expect("a native construction stop remains a typed result");
        let TemporalSmtProofResult::Stopped {
            outcome: retained_outcome,
            stop: retained_stop,
            queries,
            cross_check,
        } = result
        else {
            panic!("an FSL expansion stop remains a typed stopped result");
        };
        assert_eq!(retained_outcome, outcome);
        assert_eq!(retained_stop, stop);
        assert_eq!(retained_stop.allocation_requested, Some(113));
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].query_bytes(), query_bytes);
        assert_eq!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn bounded_complete_outcome_keeps_fsl_query_and_captured_proof() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let query_bytes = b"(query unrolling)";
        let proof_bytes = b"(step t0 (cl) :rule hole)";
        let run = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n");
        let outcome = map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[run],
        )
        .expect("a completed Unsat proof maps to an FSL proof outcome");
        assert_eq!(
            outcome,
            fsl_replay::SmtProofOutcome {
                basis: fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                certificate: Some(fsl_replay::SmtProofCertificate::BoundedComplete {
                    format: ProofFormat::Alethe,
                    unrolling: RefutedQuery {
                        query: query_bytes.to_vec(),
                        proof: proof_bytes.to_vec(),
                    },
                }),
            }
        );
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn induction_requires_both_unsat_query_roles_and_preserves_order() {
        let basis = fsl_replay::SmtProofBasis::Inductive { depth: 1 };
        let base = query(
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            b"unsat\n((step base-proof (cl) :rule hole))\n",
        );
        let step = query(
            fsl_replay::SmtQueryKind::InductionStep { depth: 1 },
            b"unsat\n((step step-proof (cl) :rule hole))\n",
        );
        let outcome =
            map_proof_outcome(basis, &[base, step]).expect("the base and step proofs map together");
        let Some(fsl_replay::SmtProofCertificate::Inductive { base, step, .. }) =
            outcome.certificate
        else {
            panic!("induction must retain both proof parts");
        };
        assert!(base.query.ends_with(b"induction-base)"));
        assert!(base.proof.starts_with(b"(step base-proof"));
        assert!(step.query.ends_with(b"induction-step)"));
        assert!(step.proof.starts_with(b"(step step-proof"));

        let base = query(
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            b"unsat\n((step base-proof (cl) :rule hole))\n",
        );
        let step_sat = query(
            fsl_replay::SmtQueryKind::InductionStep { depth: 1 },
            b"sat\n",
        );
        assert!(map_proof_outcome(basis, &[base, step_sat]).is_none());
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn proof_mode_without_certificate_maps_to_uncertified_outcome() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let run = query(kind, b"unsat\n");
        let outcome = map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[run],
        )
        .expect("a completed Unsat response remains an FSL outcome");
        assert!(outcome.certificate.is_none());

        let malformed = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n(extra)\n");
        assert_eq!(malformed.status(), SolverStatus::MalformedResponse);
        assert!(map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[malformed]
        )
        .is_none());
    }

    struct TemporalRequestFixture {
        checked: spine::CheckedUnit,
        packages: ModelPackageInput,
        snapshots: BTreeMap<fsl_replay::DocumentRef, Vec<u8>>,
        initial: Vec<fsl_replay::DocumentRef>,
        claim: filament_semantic_value::provenance::OccurrenceKey,
    }

    impl TemporalRequestFixture {
        fn new() -> Self {
            let package_name = "test/temporal-smt";
            let spec_identity = format!("ix://{package_name}/spec");
            let gadget_identity = format!("ix://{package_name}/Gadget");
            let population_identity = format!("ix://{package_name}/gadgets");
            let model = serde_json::json!({
                "contractVersion": "2.0.0",
                "canonicalization": {"algorithm": "rfc8785-v1"},
                "source": {
                    "identity": spec_identity,
                    "version": "1.0.0",
                    "dialect": "spec-bundle"
                },
                "package": {
                    "identity": package_name,
                    "version": "1.0.0",
                    "mappingVersions": [],
                    "profileVersions": []
                },
                "occurrences": [],
                "extensions": [],
                "constructs": [
                    {
                        "kind": {"module": package_name, "name": "entity"},
                        "moduleVersion": "1.0.0",
                        "construct": {
                            "identity": "none",
                            "shape": "record",
                            "members": {},
                            "meaning": "filament.meaning.model.object-type/v1"
                        }
                    },
                    {
                        "kind": {"module": package_name, "name": "population"},
                        "moduleVersion": "1.0.0",
                        "construct": {
                            "identity": "none",
                            "shape": "record",
                            "members": {},
                            "meaning": "filament.meaning.model.population/v1"
                        }
                    }
                ],
                "types": [{
                    "identity": gadget_identity,
                    "displayName": "Gadget",
                    "kind": {"module": package_name, "name": "entity"},
                    "roles": [],
                    "origin": {"generated": {
                        "generatorIdentity": spec_identity,
                        "generatorVersion": "1.0.0",
                        "inputIdentities": [gadget_identity]
                    }},
                    "constraints": [],
                    "extensions": [],
                    "unknownPolicy": "reject",
                    "supertypes": [],
                    "fields": [],
                    "operations": [],
                    "relationships": []
                }],
                "populations": [{
                    "identity": population_identity,
                    "displayName": "gadgets",
                    "kind": {"module": package_name, "name": "population"},
                    "members": [gadget_identity],
                    "extent": "closed",
                    "origin": {"generated": {
                        "generatorIdentity": spec_identity,
                        "generatorVersion": "1.0.0",
                        "inputIdentities": [population_identity]
                    }}
                }]
            })
            .to_string()
            .into_bytes();
            let source = format!(
                "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 profile ep = \"filament.temporal.event-position.false-extension/v1\";\n\
                 model M = \"{package_name}\";\n\
                 temporal Bounded using ep over (g: M::Gadget) clock \"model-steps\" on origin {{\n\
                   always[0,3] holds(true)\n\
                 }}\n"
            );
            let source_identity = fsl_replay::SourceIdentity::new("test", "temporal-smt");
            let cancel = fsl_replay::Cancel::new();
            let limits = SpineLimits::default();
            let parsed = spine::parse(
                &ParseRequest {
                    source: &source_identity,
                    path: "temporal-smt.native",
                    bytes: source.as_bytes(),
                },
                limits.source,
                &cancel,
            )
            .expect("the FSL fixture source parses")
            .into_value();
            let packages = fsl_model_intake::package_input([model.as_slice()])
                .expect("the temporal model package admits");
            let admitted = spine::select(&parsed, &packages, limits.model, &cancel)
                .expect("the FSL model package admits")
                .into_value();
            let checked = spine::check(
                &parsed,
                "temporal-smt-fixture".to_owned(),
                &admitted,
                &DependencyInput::default(),
                limits,
                &cancel,
            )
            .expect("the FSL temporal item checks")
            .into_value();
            let initial_ref = fsl_replay::DocumentRef {
                authority: "test".to_owned(),
                identity: "s0".to_owned(),
            };
            let snapshot = serde_json::json!({
                "format": "filament.state.snapshot/v1",
                "identity": {"authority": "test", "identity": "s0"},
                "observation": "current",
                "model": {"identity": package_name},
                "anchor": {"kind": "initialization", "name": "start"},
                "populations": [{
                    "population": population_identity,
                    "complete": true,
                    "objects": [{
                        "key": "g",
                        "type": gadget_identity,
                        "fields": {}
                    }]
                }]
            })
            .to_string()
            .into_bytes();
            let [clause] = checked.package().graph().temporal_clauses() else {
                panic!("the fixture contains one temporal clause")
            };
            let claim = fsl_replay::node_occurrence(clause);
            Self {
                checked,
                packages,
                snapshots: BTreeMap::from([(initial_ref.clone(), snapshot)]),
                initial: vec![initial_ref],
                claim,
            }
        }

        fn subject(&self) -> CheckedSubject<'_> {
            CheckedSubject {
                package: SubjectPackage::Source {
                    package: self.checked.package(),
                    read: None,
                },
                binding: SubjectBinding {
                    packages: &self.packages,
                    snapshots: &self.snapshots,
                    initial: self.initial.clone(),
                    universes: vec![fsl_eval::simulation::model::PopulationUniverse {
                        population: fsl_replay::DeclarationKey {
                            package: "test/temporal-smt".to_owned(),
                            node: "ix://test/temporal-smt/gadgets".to_owned(),
                        },
                        keys: vec!["g".to_owned()],
                    }],
                },
                limits: SubjectRunLimits {
                    normalization: Default::default(),
                    observation: Default::default(),
                    expansion: ExpansionLimits {
                        max_candidates: 1_000,
                    },
                    meter: ScalarLimits {
                        integer_bits: 1 << 20,
                        decimal_digits: 1 << 20,
                        scale_expansion: 1 << 20,
                        text_input_bytes: 1 << 20,
                        text_scalars: 1 << 20,
                        normalized_scalars: 1 << 20,
                        unit_edges: 1 << 20,
                        value_occurrences: 1 << 20,
                        work_units: 1 << 20,
                        result_units: 1 << 20,
                        projection_bytes: u64::MAX,
                    },
                    emit: fsl_package::EmitLimits::new(1 << 20),
                },
                proof_bounds: vec![ProofBound::new(
                    DomainKey::Node {
                        node: fsl_replay::NodeKey::new(
                            "test/temporal-smt",
                            vec![
                                fsl_replay::PathSegment::Text("relation".to_owned()),
                                fsl_replay::PathSegment::Text("population".to_owned()),
                                fsl_replay::PathSegment::Text(
                                    "ix://test/temporal-smt/gadgets".to_owned(),
                                ),
                            ],
                            0,
                        )
                        .expect("the population identity is a valid node key"),
                        path: Vec::new(),
                    },
                    Some(DomainKind::Population),
                    FiniteBound::Cardinality { maximum: 1 },
                )
                .expect("the proof subject has a finite population bound")],
                reference_budget: None,
            }
        }

        fn request_with_item<'a>(
            &'a self,
            subject: CheckedSubject<'a>,
            item: CheckItem<'a>,
        ) -> CertificateRequest<'a> {
            CertificateRequest {
                subject,
                temporal_clock_selections: &[],
                item,
                smt_encoding: SmtEncodingLimits::default(),
            }
        }

        fn request(&self) -> CertificateRequest<'_> {
            self.request_with_item(self.subject(), CheckItem::Clause { claim: &self.claim })
        }
    }

    fn fake_solver_script(stdout: &'static str) -> Vec<OsString> {
        vec![
            OsString::from("-c"),
            OsString::from(format!("cat >/dev/null; printf '%b' '{stdout}'")),
            OsString::from("fake-cvc5"),
            OsString::from("--dump-proofs"),
            OsString::from("--proof-format-mode=alethe"),
        ]
    }

    fn process_limits() -> ProcessLimits {
        ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("positive input limit"),
            wall_clock: Duration::from_secs(2),
            output_bytes: NonZeroUsize::new(1 << 20).expect("positive output limit"),
            memory_bytes: None,
        }
    }

    fn completed_process(request: ProcessRequest, stdout: &[u8]) -> ProcessRun {
        ProcessRun {
            executable: request.executable,
            arguments: request.arguments,
            limits: request.limits,
            started: true,
            stdout: Some(stdout.to_vec()),
            stderr: Some(Vec::new()),
            outcome: ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            },
        }
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_temporal_route_encodes_the_checked_clause_and_settles_uncertified_proof() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 },
            &request.smt_encoding,
        )
        .expect("the FSL clause has a canonical temporal query");
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat bounded run settles: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 1);
        assert_eq!(
            settlement.queries[0].kind(),
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 }
        );
        assert!(settlement
            .queries
            .iter()
            .all(|query| { query.status() == SolverStatus::Unsat && query.process().started }));
        assert_eq!(settlement.queries[0].query_bytes(), expected_query);
        assert!(settlement.outcome.certificate.is_none());
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        assert!(matches!(
            settlement.fsl_settlement.cross_check(),
            Some(fsl_replay::CrossCheckRun::Absent { tool }) if tool == "z3"
        ));
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
        );
    }

    #[trace("FR-045-AC-2", "FR-045-AC-3", "FR-290-AC-16", "TC-059")]
    #[test]
    fn temporal_memory_stop_is_retained_as_fsl_nonproof_status() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 },
            &request.smt_encoding,
        )
        .expect("the FSL clause has a canonical temporal query");
        let mut limits = process_limits();
        limits.memory_bytes = Some(NonZeroU64::new(1024).expect("positive memory cap"));
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            None,
            limits,
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |process_request| {
                Ok(ProcessRun {
                    executable: process_request.executable,
                    arguments: process_request.arguments,
                    limits: process_request.limits,
                    started: true,
                    stdout: Some(b"partial output".to_vec()),
                    stderr: Some(Vec::new()),
                    outcome: ProcessOutcome::MemoryLimitExceeded,
                })
            },
        )
        .expect("memory stops remain typed process evidence");
        let TemporalSmtProofResult::NonProof {
            queries,
            status,
            cross_check,
        } = result
        else {
            panic!("a memory stop cannot produce proof settlement: {result:?}");
        };

        assert_eq!(status, SolverStatus::StoppedAtMemoryLimit);
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].query_bytes(), expected_query);
        assert_eq!(queries[0].status(), SolverStatus::StoppedAtMemoryLimit);
        assert!(queries[0].proof_bytes().is_none());
        assert_eq!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
    }

    #[trace("FR-290-AC-16", "FR-290-AC-21", "TC-1642")]
    #[test]
    fn temporal_route_sends_the_same_fsl_query_bytes_to_cvc5_and_z3() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let mut limits = process_limits();
        limits.memory_bytes = Some(NonZeroU64::new(64 << 20).expect("positive memory cap"));
        let mut invocations = Vec::new();
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::Inductive { depth: 1 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            Some(&z3_selection),
            limits,
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |process_request| {
                invocations.push((
                    process_request.executable.clone(),
                    process_request.stdin.clone(),
                    process_request.limits,
                ));
                Ok(ProcessRun {
                    executable: process_request.executable,
                    arguments: process_request.arguments,
                    limits: process_request.limits,
                    started: true,
                    stdout: Some(b"unsat\n".to_vec()),
                    stderr: Some(Vec::new()),
                    outcome: ProcessOutcome::Completed {
                        success: true,
                        exit_code: Some(0),
                        signal: None,
                    },
                })
            },
        )
        .expect("the test double records both solver routes");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("unsat from both solvers yields a settlement: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 2);
        assert_eq!(settlement.cross_check.queries.len(), 2);
        assert!(settlement.cross_check.queries.iter().all(|query| {
            query
                .process
                .as_ref()
                .is_some_and(|process| process.started)
        }));
        assert!(matches!(
            settlement.cross_check.run,
            fsl_replay::CrossCheckRun::Ran(fsl_replay::CrossCheck {
                verdict: fsl_replay::CrossCheckVerdict::Proved,
                ..
            })
        ));
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::Inductive { depth: 1 },
        );
        assert_eq!(invocations.len(), 4);
        for (index, (cvc5, z3)) in settlement
            .queries
            .iter()
            .zip(&settlement.cross_check.queries)
            .enumerate()
        {
            assert!(cvc5.process().started);
            assert_eq!(cvc5.kind(), z3.kind);
            assert_eq!(cvc5.query_bytes(), z3.query_bytes);
            assert_eq!(invocations[index].0, PathBuf::from("/test/cvc5"));
            assert_eq!(invocations[index].1, cvc5.query_bytes());
            assert_eq!(invocations[index].2, limits);
            assert_eq!(invocations[index + 2].0, PathBuf::from("/test/z3"));
            assert_eq!(invocations[index + 2].1, z3.query_bytes);
            assert_eq!(invocations[index + 2].2, limits);
        }
    }

    #[trace("TC-041", "FR-030-AC-21", "FR-030-AC-22", "FR-290-AC-16")]
    #[test]
    fn temporal_route_settles_z3_agreement_disagreement_and_absence() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };

        for (z3_output, expected_verdict) in [
            (b"unsat\n".as_slice(), fsl_replay::CrossCheckVerdict::Proved),
            (b"sat\n".as_slice(), fsl_replay::CrossCheckVerdict::Refuted),
        ] {
            let result = super::run_and_settle_temporal_smt_proof_with(
                &request,
                fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                PathBuf::from("/test/cvc5").as_path(),
                &[],
                Some(&z3_selection),
                process_limits(),
                &CertificateCheckLimits::default(),
                &mut output_owner(),
                &fsl_replay::Cancel::new(),
                |request| {
                    let stdout =
                        if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                            z3_output
                        } else {
                            b"unsat\n"
                        };
                    Ok(completed_process(request, stdout))
                },
            )
            .expect("both completed solvers produce typed route evidence");
            let TemporalSmtProofResult::Settled(settlement) = result else {
                panic!("a cvc5 Unsat result settles: {result:?}");
            };
            assert!(matches!(
                &settlement.cross_check.run,
                fsl_replay::CrossCheckRun::Ran(check)
                    if check.tool == "z3" && check.verdict == expected_verdict
            ));
            assert_eq!(
                settlement.fsl_settlement.cross_check(),
                Some(&settlement.cross_check.run)
            );
            assert_same_proof(settlement.terminal(), settlement.fsl_settlement.value());
            let record = TerminalRecord::from_smt_settlement(
                RequestIndex::new(0),
                BackendId::new("cvc5"),
                settlement.fsl_settlement,
            )
            .expect("FSL's FR-290 table settles the cross-check beside its proof");
            match expected_verdict {
                fsl_replay::CrossCheckVerdict::Proved => assert_uncertified_proof(
                    record.value(),
                    fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
                ),
                fsl_replay::CrossCheckVerdict::Refuted => assert!(matches!(
                    record.value(),
                    TerminalValue::Inconclusive(
                        fsl_replay::InconclusiveCause::CrossCheckDisagreement {
                            tool,
                            primary: fsl_replay::CrossCheckVerdict::Proved,
                            cross_check: fsl_replay::CrossCheckVerdict::Refuted,
                        }
                    ) if tool == "z3"
                )),
                fsl_replay::CrossCheckVerdict::Inconclusive => {
                    panic!("the table has no inconclusive Z3 response")
                }
            }
        }

        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |request| Ok(completed_process(request, b"unsat\n")),
        )
        .expect("the missing optional Z3 input remains a settled proof");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("cvc5 Unsat settles without Z3: {result:?}");
        };
        assert_eq!(
            settlement.cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        let record = TerminalRecord::from_smt_settlement(
            RequestIndex::new(0),
            BackendId::new("cvc5"),
            settlement.fsl_settlement,
        )
        .expect("FSL preserves the proof when its optional cross-check is absent");
        assert!(matches!(
            record.cross_check_warning(),
            Some(fsl_replay::RecordedWarningView::CrossCheckAbsent { tool }) if tool == "z3"
        ));
        assert_uncertified_proof(
            record.value(),
            fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
        );
    }

    #[trace(
        "TC-041",
        "FR-030-AC-20",
        "FR-030-AC-21",
        "FR-030-AC-22",
        "FR-058-AC-7"
    )]
    #[test]
    fn temporal_route_certificate_rejection_survives_z3_agreement_and_disagreement() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let z3_cases = [
            (
                b"sat\n".as_slice(),
                SolverStatus::Sat,
                fsl_replay::CrossCheckVerdict::Refuted,
            ),
            (
                b"unsat\n".as_slice(),
                SolverStatus::Unsat,
                fsl_replay::CrossCheckVerdict::Proved,
            ),
        ];
        for (z3_stdout, expected_status, expected_verdict) in z3_cases {
            let result = super::run_and_settle_temporal_smt_proof_with(
                &request,
                fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                PathBuf::from("/test/cvc5").as_path(),
                &[
                    OsString::from("--dump-proofs"),
                    OsString::from("--proof-format-mode=alethe"),
                ],
                Some(&z3_selection),
                process_limits(),
                &CertificateCheckLimits::default(),
                &mut output_owner(),
                &fsl_replay::Cancel::new(),
                |request| {
                    let stdout =
                        if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                            z3_stdout
                        } else {
                            b"unsat\n((step t0 (cl (= x x)) :rule poly_simp))\n"
                        };
                    Ok(completed_process(request, stdout))
                },
            )
            .expect("both solvers complete with a rejected certificate");
            let TemporalSmtProofResult::Settled(settlement) = result else {
                panic!("the cvc5 proof reaches certificate checking: {result:?}");
            };

            assert_eq!(settlement.queries.len(), 1);
            assert_eq!(settlement.queries[0].status(), SolverStatus::Unsat);
            assert!(matches!(
                settlement.terminal(),
                &TerminalValue::Inconclusive(fsl_replay::InconclusiveCause::CertificateRejected {
                    rule: fsl_replay::CertificateRule::NotRefutation,
                    ..
                })
            ));
            assert!(matches!(
                &settlement.cross_check.run,
                fsl_replay::CrossCheckRun::Ran(check)
                    if check.verdict == expected_verdict
            ));
            assert_eq!(settlement.cross_check.queries.len(), 1);
            assert_eq!(settlement.cross_check.queries[0].status, expected_status);
            assert_eq!(
                settlement.fsl_settlement.cross_check(),
                Some(&settlement.cross_check.run)
            );
        }
    }

    #[trace("TC-041", "FR-030-AC-21", "FR-030-AC-22")]
    #[test]
    fn temporal_sat_without_model_replay_remains_nonproof_evidence() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            Some(&z3_selection),
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |request| {
                let stdout = if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                    b"sat\n".as_slice()
                } else {
                    b"sat\n"
                };
                Ok(completed_process(request, stdout))
            },
        )
        .expect("solver counterexample status remains typed process evidence");
        let TemporalSmtProofResult::NonProof {
            queries,
            status,
            cross_check,
        } = result
        else {
            panic!("a SAT result without a replay is never terminal Refuted: {result:?}");
        };
        assert_eq!(status, SolverStatus::Sat);
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].status(), SolverStatus::Sat);
        assert!(matches!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Ran(check)
                if check.verdict == fsl_replay::CrossCheckVerdict::Refuted
        ));
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_deadlock_induction_route_settles_without_a_certificate_as_uncertified() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            &request.smt_encoding,
        )
        .expect("the bounded FSL clause has a canonical query");
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::Inductive { depth: 1 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat bounded run settles: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 2);
        assert_eq!(settlement.queries[0].query_bytes(), expected_query);
        assert!(settlement.queries[0].process().started);
        assert!(settlement.outcome.certificate.is_none());
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::Inductive { depth: 1 },
        );
    }

    #[trace("TC-041", "FR-030-AC-20", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_temporal_route_preserves_fsl_certificate_rejection() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n((step t0 (cl (= x x)) :rule poly_simp))\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat run with a captured proof reaches FSL: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 1);
        assert!(settlement
            .queries
            .iter()
            .all(|query| query.proof_bytes().is_some()));
        assert!(matches!(
            settlement.terminal(),
            &TerminalValue::Inconclusive(fsl_replay::InconclusiveCause::CertificateRejected {
                rule: fsl_replay::CertificateRule::NotRefutation,
                ..
            })
        ));
        assert_eq!(
            settlement.outcome.basis,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 }
        );
    }
}
