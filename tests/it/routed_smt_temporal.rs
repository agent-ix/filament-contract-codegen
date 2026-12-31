use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    time::Duration,
};

use filament_checked::key::DeclarationKey;
use filament_exact::{Bounds, Cancel, NodeKey, PathSegment};
use filament_semantic_value::bound::DomainKey;
use fsl_eval::context::{EvalContext, StorageSettings};
use fsl_eval::{
    simulation::model::ExpansionLimits,
    smt::{SmtEncodingLimits, SmtQueryKind},
};
use fsl_foundation::{
    backend::BackendId,
    bound::{DomainKind, FiniteBound, ProofBound},
    budget::OutputAdmissionLimits,
    request_index::RequestIndex,
    source::SourceIdentity,
};
use fsl_model_intake::ModelPackageInput;
use fsl_replay::{encode_smt_query, settle::TerminalRecordCrossCheck, TerminalRecord};
use fsl_replay_base::{
    certificate::{
        closure::vocabulary::CertificateRequest,
        subject::vocabulary::{CheckedSubject, SubjectBinding, SubjectPackage},
    },
    limits::{spine_limits::SpineLimits, CertificateCheckLimits},
    model_check::{identity::node_occurrence, item::CheckItem},
    proof_result::{
        certificate_rule::CertificateRule, Certification, CrossCheck, CrossCheckRun,
        CrossCheckVerdict, InconclusiveCause, ProofBasis, RecordedWarningView, TerminalValue,
    },
};
use fsl_replay_certificate_check::certificate::{
    settlement::ModelCheckSettlementError,
    smt::{ProofFormat, RefutedQuery, SmtProofBasis, SmtProofCertificate, SmtProofOutcome},
};
use fsl_replay_spine::spine::{self, DependencyInput, ParseRequest};
use ix_trace_rs::trace;

use super::{
    map_proof_outcome, project_fsl_settlement, run_and_settle_temporal_smt_proof_with,
    OutputAdmission, TemporalProofQuery, TemporalSmtProofResult,
};
use crate::kani::run::process::{ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun};
use crate::routed::smt::SolverStatus;
use filament_process_runner::process::run_bounded_process;

fn output_owner() -> OutputAdmission {
    OutputAdmission::new(OutputAdmissionLimits {
        projected_nodes: 1_000_000,
    })
}

fn evaluation_context(bounds: &Bounds) -> EvalContext<'_> {
    EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    )
}

fn assert_uncertified_proof(actual: &TerminalValue, expected_basis: ProofBasis) {
    assert_eq!(
        actual.category(),
        filament_semantic_value::catalog::Category::Success
    );
    assert_eq!(actual.proof_basis(), Some(&expected_basis));
    assert_eq!(actual.certification(), Some(Certification::Uncertified));
}

fn assert_same_proof(actual: &TerminalValue, expected: &TerminalValue) {
    assert_eq!(actual.category(), expected.category());
    assert_eq!(actual.proof_basis(), expected.proof_basis());
    assert_eq!(actual.certification(), expected.certification());
}

fn query(kind: SmtQueryKind, response: &[u8]) -> TemporalProofQuery {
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
            memory_enforcement_error: None,
            outcome: ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            },
        },
    )
}

#[test]
#[trace("FR-058-AC-11")]
fn ordinary_temporal_smt_requires_complete_ordered_unsat_without_a_certificate() {
    let basis = SmtProofBasis::BoundedComplete { depth: 3 };
    let kind = SmtQueryKind::Unrolling { depth: 3 };
    let complete = map_proof_outcome(basis, &[query(kind, b"unsat\n")], false).unwrap();
    assert_eq!(complete.basis, basis);
    assert!(complete.certificate.is_none());
    assert!(map_proof_outcome(basis, &[], false).is_none());
    assert!(map_proof_outcome(basis, &[query(kind, b"sat\n")], false).is_none());
    let other_horizon = query(SmtQueryKind::Unrolling { depth: 4 }, b"unsat\n");
    assert!(map_proof_outcome(basis, &[other_horizon], false).is_none());
}

#[trace("TC-041", "FR-030-AC-19", "FR-045-AC-3", "FR-290-AC-21")]
#[test]
fn fsl_expansion_stop_is_preserved_in_the_temporal_result() {
    let kind = SmtQueryKind::Unrolling { depth: 3 };
    let query = query(kind, b"unsat\n");
    let query_bytes = query.query_bytes().to_vec();
    let outcome = SmtProofOutcome {
        basis: SmtProofBasis::BoundedComplete { depth: 3 },
        certificate: None,
    };
    let stop = fsl_eval::simulation::ExpansionFailure::allocation(113);
    let cross_check = super::super::z3::Z3CrossCheckResult {
        run: CrossCheckRun::Absent {
            tool: "z3".to_owned(),
        },
        queries: Vec::new(),
    };

    let result = project_fsl_settlement(
        outcome.clone(),
        vec![query],
        cross_check,
        Err(ModelCheckSettlementError::NativeConstruction(stop)),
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
    assert_eq!(retained_stop.allocation_requested(), Some(113));
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].query_bytes(), query_bytes);
    assert_eq!(
        cross_check.run,
        CrossCheckRun::Absent {
            tool: "z3".to_owned()
        }
    );
}

#[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
#[test]
fn bounded_complete_outcome_keeps_fsl_query_and_captured_proof() {
    let kind = SmtQueryKind::Unrolling { depth: 3 };
    let query_bytes = b"(query unrolling)";
    let proof_bytes = b"(step t0 (cl) :rule hole)";
    let run = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n");
    let outcome = map_proof_outcome(SmtProofBasis::BoundedComplete { depth: 3 }, &[run], true)
        .expect("a completed Unsat proof maps to an FSL proof outcome");
    assert_eq!(
        outcome,
        SmtProofOutcome {
            basis: SmtProofBasis::BoundedComplete { depth: 3 },
            certificate: Some(SmtProofCertificate::BoundedComplete {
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
    let basis = SmtProofBasis::Inductive { depth: 1 };
    let base = query(
        SmtQueryKind::InductionBase { depth: 1 },
        b"unsat\n((step base-proof (cl) :rule hole))\n",
    );
    let step = query(
        SmtQueryKind::InductionStep { depth: 1 },
        b"unsat\n((step step-proof (cl) :rule hole))\n",
    );
    let outcome =
        map_proof_outcome(basis, &[base, step], true).expect("the base and step proofs map together");
    let Some(SmtProofCertificate::Inductive { base, step, .. }) = outcome.certificate else {
        panic!("induction must retain both proof parts");
    };
    assert!(base.query.ends_with(b"induction-base)"));
    assert!(base.proof.starts_with(b"(step base-proof"));
    assert!(step.query.ends_with(b"induction-step)"));
    assert!(step.proof.starts_with(b"(step step-proof"));

    let base = query(
        SmtQueryKind::InductionBase { depth: 1 },
        b"unsat\n((step base-proof (cl) :rule hole))\n",
    );
    let step_sat = query(SmtQueryKind::InductionStep { depth: 1 }, b"sat\n");
    assert!(map_proof_outcome(basis, &[base, step_sat], true).is_none());
}

#[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
#[test]
fn proof_mode_without_certificate_maps_to_uncertified_outcome() {
    let kind = SmtQueryKind::Unrolling { depth: 3 };
    let run = query(kind, b"unsat\n");
    let outcome = map_proof_outcome(SmtProofBasis::BoundedComplete { depth: 3 }, &[run], true)
        .expect("a completed Unsat response remains an FSL outcome");
    assert!(outcome.certificate.is_none());

    let malformed = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n(extra)\n");
    assert_eq!(malformed.status(), SolverStatus::MalformedResponse);
    assert!(map_proof_outcome(SmtProofBasis::BoundedComplete { depth: 3 }, &[malformed], true).is_none());
}

struct TemporalRequestFixture {
    checked: spine::CheckedUnit,
    packages: ModelPackageInput,
    snapshots: BTreeMap<fsl_semantics::model::observation::DocumentRef, Vec<u8>>,
    initial: Vec<fsl_semantics::model::observation::DocumentRef>,
    claim: filament_semantic_value::provenance::OccurrenceKey,
}

impl TemporalRequestFixture {
    fn new() -> Self {
        Self::build(false)
    }

    fn wide_parameter() -> Self {
        Self::build(true)
    }

    fn build(wide_parameter: bool) -> Self {
        let package_name = "test/temporal-smt";
        let spec_identity = format!("ix://{package_name}/spec");
        let gadget_identity = format!("ix://{package_name}/Gadget");
        let wide_identity = format!("ix://{package_name}/Wide");
        let population_identity = format!("ix://{package_name}/gadgets");
        let origin = serde_json::json!({"source": {
            "sourceIdentity": spec_identity,
            "path": "temporal-smt.native",
            "startLine": 1,
            "startColumn": 1
        }});
        let mut types = vec![serde_json::json!({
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
        })];
        let mut gadget_fields = Vec::new();
        let mut gadget_operations = Vec::new();
        let source = if wide_parameter {
            let constraint = |keyword: &str, value: &str| serde_json::json!({
                "identity": format!("{wide_identity}/{keyword}"),
                "keyword": keyword,
                "operands": {"value": value},
                "appliesTo": "ix://filament/native/Integer",
                "diagnosticCode": format!("wide.{keyword}"),
                "origin": origin
            });
            types.insert(
                0,
                serde_json::json!({
                    "identity": wide_identity,
                    "displayName": "Wide",
                    "kind": {"module": package_name, "name": "value_type"},
                    "scalar": "integer",
                    "roles": [],
                    "origin": origin,
                    "constraints": [constraint("min", "0"), constraint("max", "70000")],
                    "extensions": [],
                    "unknownPolicy": "reject"
                }),
            );
            gadget_fields.push(serde_json::json!({
                "identity": format!("{gadget_identity}/hit"),
                "name": "hit",
                "typeRef": "ix://filament/native/Boolean",
                "presence": "required",
                "nullable": false,
                "defaultKind": "none",
                "origin": origin,
                "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true}
            }));
            gadget_operations.push(serde_json::json!({
                "identity": format!("{gadget_identity}/widen"),
                "name": "widen",
                "params": [{
                    "identity": format!("{gadget_identity}/widen/n"),
                    "name": "n",
                    "typeRef": wide_identity,
                    "presence": "required",
                    "nullable": false,
                    "defaultKind": "none",
                    "origin": origin,
                    "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true}
                }],
                "pre": [],
                "post": [],
                "origin": origin,
                "frame": {
                    "modifies": [],
                    "modifies_receiver": [format!("{gadget_identity}/hit")],
                    "creates": [],
                    "deletes": []
                }
            }));
            "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 profile ep = \"filament.temporal.event-position.false-extension/v1\";\n\
                 profile m = \"filament.model.complete/v1\";\n\
                 model M = \"test/temporal-smt\";\n\
                 post Widen using v on M::Gadget::widen { self.hit = (n = 70000) }\n\
                 abstraction A using m { operation M::Gadget::widen to \"Gadget::widen\" receiver \"self\" (n to \"n\" means Int[0,70000]); }\n\
                 temporal Bounded using ep over (g: M::Gadget) clock \"model-steps\" on origin {\n\
                   always[0,1] holds(not g.hit)\n\
                 }\n"
        } else {
            "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 profile ep = \"filament.temporal.event-position.false-extension/v1\";\n\
                 model M = \"test/temporal-smt\";\n\
                 temporal Bounded using ep over (g: M::Gadget) clock \"model-steps\" on origin {\n\
                   always[0,3] holds(true)\n\
                 }\n"
        };
        if wide_parameter {
            types[1]["fields"] = serde_json::json!(gadget_fields);
            types[1]["operations"] = serde_json::json!(gadget_operations);
        }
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
                },
                {
                    "kind": {"module": package_name, "name": "value_type"},
                    "moduleVersion": "1.0.0",
                    "construct": {
                        "identity": "none",
                        "shape": "record",
                        "members": {},
                        "meaning": "filament.meaning.model.value-type/v1"
                    }
                }
            ],
            "types": types,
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
        let source_identity = SourceIdentity::new("test", "temporal-smt");
        let cancel = Cancel::new();
        let bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            cancel.clone(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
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
        let packages = fsl_model_intake::package_input([model.as_slice()], &bounds, &storage)
            .expect("the temporal model package admits");
        let admitted = spine::select(&parsed, &packages, limits.model, &bounds, &storage)
            .expect("the FSL model package admits")
            .into_value();
        let checked = spine::check::<fsl_package::UseEmissionBudget>(
            spine::CheckSubject {
                parsed: &parsed,
                execution_points: None,
            },
            spine::UnitCheckOptions::new(
                "temporal-smt-fixture".to_owned(),
                &admitted,
                &DependencyInput::default(),
                limits,
                &bounds,
                &storage,
            ),
        )
        .expect("the FSL temporal item checks")
        .into_value();
        let initial_ref = fsl_semantics::model::observation::DocumentRef {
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
                    "fields": if wide_parameter {
                        serde_json::json!({"hit": {"boolean": false}})
                    } else {
                        serde_json::json!({})
                    }
                }]
            }]
        })
        .to_string()
        .into_bytes();
        let [clause] = checked.package().checked().temporal_clauses() else {
            panic!("the fixture contains one temporal clause")
        };
        let claim = node_occurrence(clause);
        Self {
            checked,
            packages,
            snapshots: BTreeMap::from([(initial_ref.clone(), snapshot)]),
            initial: vec![initial_ref],
            claim,
        }
    }

    fn subject(&self) -> CheckedSubject<'_> {
        let bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
        CheckedSubject {
            package: SubjectPackage::Source {
                package: self.checked.package(),
                read: None,
            },
            binding: SubjectBinding {
                packages: &self.packages,
                snapshots: &self.snapshots,
                initial: self.initial.clone(),
                universe_selectors: Vec::new(),
                universes: vec![fsl_eval::simulation::model::PopulationUniverse {
                    population: DeclarationKey {
                        package: "test/temporal-smt".to_owned(),
                        node: "ix://test/temporal-smt/gadgets".to_owned(),
                    },
                    keys: vec!["g".to_owned()],
                }],
            },
            limits: fsl_eval::simulation::model::SubjectRunLimits {
                normalization: Default::default(),
                observation: Default::default(),
                expansion: ExpansionLimits {
                    max_candidates: 1_000,
                },
                emit: fsl_package::EmitLimits::new(1 << 20),
            },
            proof_bounds: vec![ProofBound::new(
                DomainKey::Node {
                    node: NodeKey::construct(
                        "test/temporal-smt".to_owned(),
                        vec![
                            PathSegment::Text("relation".to_owned()),
                            PathSegment::Text("population".to_owned()),
                            PathSegment::Text("ix://test/temporal-smt/gadgets".to_owned()),
                        ],
                        0,
                        &bounds,
                        &storage,
                    )
                    .expect("the population identity is a valid node key"),
                    path: Vec::new(),
                },
                Some(DomainKind::Population),
                FiniteBound::Cardinality { maximum: 1 },
            )
            .expect("the proof subject has a finite population bound")],
            reference_budget: None,
            expansions: Default::default(),
        }
    }

    fn request_with_item<'a>(
        &'a self,
        subject: CheckedSubject<'a>,
        item: CheckItem<'a>,
    ) -> CertificateRequest<'a> {
        CertificateRequest {
            subject,
            package_provision: Ok(None),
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
        memory_enforcement_error: None,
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
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let expected_query = encode_smt_query(
        &request.subject,
        request.item,
        SmtQueryKind::Unrolling { depth: 3 },
        &request.smt_encoding,
        &mut eval,
    )
    .expect("the FSL clause has a canonical temporal query");
    let result = run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/bin/sh").as_path(),
        &fake_solver_script("unsat\\n"),
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        run_bounded_process,
    )
    .expect("the bounded solver invocation returns typed evidence");
    let TemporalSmtProofResult::Settled(settlement) = result else {
        panic!("an Unsat bounded run settles: {result:?}");
    };
    assert_eq!(settlement.queries.len(), 1);
    assert_eq!(
        settlement.queries[0].kind(),
        SmtQueryKind::Unrolling { depth: 3 }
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
        Some(CrossCheckRun::Absent { tool }) if tool == "z3"
    ));
    assert_uncertified_proof(
        settlement.terminal(),
        ProofBasis::BoundedComplete { depth: 3 },
    );
}

#[trace("FR-045-AC-2", "FR-045-AC-3", "FR-290-AC-16", "TC-059")]
#[test]
fn temporal_memory_stop_is_retained_as_fsl_nonproof_status() {
    let fixture = TemporalRequestFixture::new();
    let request = fixture.request();
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let expected_query = encode_smt_query(
        &request.subject,
        request.item,
        SmtQueryKind::Unrolling { depth: 3 },
        &request.smt_encoding,
        &mut eval,
    )
    .expect("the FSL clause has a canonical temporal query");
    let mut limits = process_limits();
    limits.memory_bytes = Some(NonZeroU64::new(1024).expect("positive memory cap"));
    let result = super::run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/test/cvc5").as_path(),
        &[],
        None,
        limits,
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        |process_request| {
            Ok(ProcessRun {
                executable: process_request.executable,
                arguments: process_request.arguments,
                limits: process_request.limits,
                started: true,
                stdout: Some(b"partial output".to_vec()),
                stderr: Some(Vec::new()),
                memory_enforcement_error: None,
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
        CrossCheckRun::Absent {
            tool: "z3".to_owned()
        }
    );
}

#[trace("FR-045-AC-3", "FR-290-AC-16", "TC-1642")]
#[test]
fn temporal_memory_enforcement_unavailable_stays_visible_in_the_process_record() {
    let fixture = TemporalRequestFixture::new();
    let request = fixture.request();
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let result = super::run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/test/cvc5").as_path(),
        &[],
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        |process_request| {
            Ok(ProcessRun {
                executable: process_request.executable,
                arguments: process_request.arguments,
                limits: process_request.limits,
                started: false,
                stdout: None,
                stderr: None,
                memory_enforcement_error: None,
                outcome: ProcessOutcome::MemoryEnforcementUnavailable {
                    detail: "no hard process-group memory scope".into(),
                },
            })
        },
    )
    .expect("host refusal is a typed non-proof result");

    let TemporalSmtProofResult::NonProof {
        queries, status, ..
    } = result
    else {
        panic!("unavailable memory enforcement cannot produce proof evidence");
    };
    assert_eq!(status, SolverStatus::MemoryEnforcementUnavailable);
    assert_eq!(queries.len(), 1);
    assert_eq!(
        queries[0].status(),
        SolverStatus::MemoryEnforcementUnavailable
    );
    assert!(matches!(
        queries[0].process().outcome,
        ProcessOutcome::MemoryEnforcementUnavailable { ref detail }
            if detail == "no hard process-group memory scope"
    ));
}

#[trace("FR-290-AC-16", "FR-290-AC-21", "TC-1642")]
#[test]
fn temporal_route_sends_the_same_fsl_query_bytes_to_cvc5_and_z3() {
    let fixture = TemporalRequestFixture::new();
    let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let z3_selection = super::super::z3::Z3SolverSelection {
        executable: PathBuf::from("/test/z3"),
        arguments: Vec::new(),
    };
    let mut limits = process_limits();
    limits.memory_bytes = Some(NonZeroU64::new(64 << 20).expect("positive memory cap"));
    let mut invocations = Vec::new();
    let result = super::run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::Inductive { depth: 1 },
        PathBuf::from("/test/cvc5").as_path(),
        &[],
        Some(&z3_selection),
        limits,
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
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
                memory_enforcement_error: None,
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
        CrossCheckRun::Ran(CrossCheck {
            verdict: CrossCheckVerdict::Proved,
            ..
        })
    ));
    assert_eq!(
        settlement.fsl_settlement.cross_check(),
        Some(&settlement.cross_check.run)
    );
    assert_uncertified_proof(settlement.terminal(), ProofBasis::Inductive { depth: 1 });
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
        (b"unsat\n".as_slice(), CrossCheckVerdict::Proved),
        (b"sat\n".as_slice(), CrossCheckVerdict::Refuted),
    ] {
        let cancel = Cancel::new();
        let bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            cancel.clone(),
        );
        let mut eval = evaluation_context(&bounds);
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            Some(&z3_selection),
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &mut eval,
            &cancel,
            |request| {
                let stdout = if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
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
            CrossCheckRun::Ran(check)
                if check.tool == "z3" && check.verdict == expected_verdict
        ));
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        assert_same_proof(settlement.terminal(), settlement.fsl_settlement.value());
        let record = <TerminalRecord as TerminalRecordCrossCheck>::from_smt_settlement(
            RequestIndex::new(0),
            BackendId::new("cvc5"),
            settlement.fsl_settlement,
        )
        .expect("FSL's FR-290 table settles the cross-check beside its proof");
        match expected_verdict {
            CrossCheckVerdict::Proved => {
                assert_uncertified_proof(record.value(), ProofBasis::BoundedComplete { depth: 3 })
            }
            CrossCheckVerdict::Refuted => assert!(matches!(
                record.value(),
                TerminalValue::Inconclusive(
                    InconclusiveCause::CrossCheckDisagreement {
                        tool,
                        primary: CrossCheckVerdict::Proved,
                        cross_check: CrossCheckVerdict::Refuted,
                    }
                ) if tool == "z3"
            )),
            CrossCheckVerdict::Inconclusive => {
                panic!("the table has no inconclusive Z3 response")
            }
        }
    }

    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let result = super::run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/test/cvc5").as_path(),
        &[],
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        |request| Ok(completed_process(request, b"unsat\n")),
    )
    .expect("the missing optional Z3 input remains a settled proof");
    let TemporalSmtProofResult::Settled(settlement) = result else {
        panic!("cvc5 Unsat settles without Z3: {result:?}");
    };
    assert_eq!(
        settlement.cross_check.run,
        CrossCheckRun::Absent {
            tool: "z3".to_owned()
        }
    );
    assert_eq!(
        settlement.fsl_settlement.cross_check(),
        Some(&settlement.cross_check.run)
    );
    let record = <TerminalRecord as TerminalRecordCrossCheck>::from_smt_settlement(
        RequestIndex::new(0),
        BackendId::new("cvc5"),
        settlement.fsl_settlement,
    )
    .expect("FSL preserves the proof when its optional cross-check is absent");
    assert!(matches!(
        record.cross_check_warning(),
        Some(RecordedWarningView::CrossCheckAbsent { tool }) if tool == "z3"
    ));
    assert_uncertified_proof(record.value(), ProofBasis::BoundedComplete { depth: 3 });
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
            CrossCheckVerdict::Refuted,
        ),
        (
            b"unsat\n".as_slice(),
            SolverStatus::Unsat,
            CrossCheckVerdict::Proved,
        ),
    ];
    for (z3_stdout, expected_status, expected_verdict) in z3_cases {
        let cancel = Cancel::new();
        let bounds = Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            cancel.clone(),
        );
        let mut eval = evaluation_context(&bounds);
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[
                OsString::from("--dump-proofs"),
                OsString::from("--proof-format-mode=alethe"),
            ],
            Some(&z3_selection),
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &mut eval,
            &cancel,
            |request| {
                let stdout = if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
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
            &TerminalValue::Inconclusive(InconclusiveCause::CertificateRejected {
                rule: CertificateRule::NotRefutation,
                ..
            })
        ));
        assert!(matches!(
            &settlement.cross_check.run,
            CrossCheckRun::Ran(check)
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
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let result = super::run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/test/cvc5").as_path(),
        &[],
        Some(&z3_selection),
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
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
        CrossCheckRun::Ran(check)
            if check.verdict == CrossCheckVerdict::Refuted
    ));
}

#[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
#[test]
fn public_deadlock_induction_route_settles_without_a_certificate_as_uncertified() {
    let fixture = TemporalRequestFixture::new();
    let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let expected_query = encode_smt_query(
        &request.subject,
        request.item,
        SmtQueryKind::InductionBase { depth: 1 },
        &request.smt_encoding,
        &mut eval,
    )
    .expect("the bounded FSL clause has a canonical query");
    let result = run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::Inductive { depth: 1 },
        PathBuf::from("/bin/sh").as_path(),
        &fake_solver_script("unsat\\n"),
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        run_bounded_process,
    )
    .expect("the bounded solver invocation returns typed evidence");
    let TemporalSmtProofResult::Settled(settlement) = result else {
        panic!("an Unsat bounded run settles: {result:?}");
    };
    assert_eq!(settlement.queries.len(), 2);
    assert_eq!(settlement.queries[0].query_bytes(), expected_query);
    assert!(settlement.queries[0].process().started);
    assert!(settlement.outcome.certificate.is_none());
    assert_uncertified_proof(settlement.terminal(), ProofBasis::Inductive { depth: 1 });
}

#[trace("TC-041", "FR-030-AC-20", "FSpec-FR-127-AC-14")]
#[test]
fn public_temporal_route_preserves_fsl_certificate_rejection() {
    let fixture = TemporalRequestFixture::new();
    let request = fixture.request();
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let expected_query = encode_smt_query(
        &request.subject,
        request.item,
        SmtQueryKind::Unrolling { depth: 3 },
        &request.smt_encoding,
        &mut eval,
    )
    .expect("the FSL clause has a canonical temporal query");
    let result = run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 3 },
        PathBuf::from("/bin/sh").as_path(),
        &fake_solver_script("unsat\\n((step t0 (cl (= x x)) :rule poly_simp))\\n"),
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        run_bounded_process,
    )
    .expect("the bounded solver invocation returns typed evidence");
    let TemporalSmtProofResult::Settled(settlement) = result else {
        panic!("an Unsat run with a captured proof reaches FSL: {result:?}");
    };
    assert_eq!(settlement.queries.len(), 1);
    assert_eq!(settlement.queries[0].query_bytes(), expected_query);
    assert!(settlement
        .queries
        .iter()
        .all(|query| query.proof_bytes().is_some()));
    assert!(matches!(
        settlement.terminal(),
        &TerminalValue::Inconclusive(InconclusiveCause::CertificateRejected {
            rule: CertificateRule::NotRefutation,
            ..
        })
    ));
    assert_eq!(
        settlement.outcome.basis,
        SmtProofBasis::BoundedComplete { depth: 3 }
    );
}

#[trace("TC-041", "FR-030-AC-20", "FSpec-FR-127-AC-14")]
#[test]
fn public_temporal_route_checks_wide_query_before_rejecting_certificate() {
    let fixture = TemporalRequestFixture::wide_parameter();
    let request = fixture.request();
    let cancel = Cancel::new();
    let bounds = Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        cancel.clone(),
    );
    let mut eval = evaluation_context(&bounds);
    let expected_query = encode_smt_query(
        &request.subject,
        request.item,
        SmtQueryKind::Unrolling { depth: 1 },
        &request.smt_encoding,
        &mut eval,
    )
    .expect("the wide-parameter FSL clause has a canonical temporal query");
    assert!(
        expected_query
            .windows(b"70000".len())
            .any(|window| window == b"70000"),
        "the standalone query contains the wide parameter bound"
    );

    let result = run_and_settle_temporal_smt_proof_with(
        &request,
        SmtProofBasis::BoundedComplete { depth: 1 },
        PathBuf::from("/bin/sh").as_path(),
        &fake_solver_script("unsat\\n((step t0 (cl (= x x)) :rule poly_simp))\\n"),
        None,
        process_limits(),
        &CertificateCheckLimits::default(),
        &mut output_owner(),
        &mut eval,
        &cancel,
        run_bounded_process,
    )
    .expect("the wide-parameter route query reaches FSL certificate checking");
    let TemporalSmtProofResult::Settled(settlement) = result else {
        panic!("the wide-parameter route returns typed settlement: {result:?}");
    };
    assert_eq!(settlement.queries.len(), 1);
    assert_eq!(
        settlement.queries[0].query_bytes(),
        expected_query,
        "the routed query is byte-identical to the independently encoded wide query"
    );
    assert!(settlement.queries[0].proof_bytes().is_some());
    assert!(
        matches!(
            settlement.terminal(),
            &TerminalValue::Inconclusive(InconclusiveCause::CertificateRejected {
                rule: CertificateRule::QueryMismatch,
                ..
            })
        ),
        "unexpected FSL rejection after byte-parity check: {:?}",
        settlement.terminal()
    );
}
