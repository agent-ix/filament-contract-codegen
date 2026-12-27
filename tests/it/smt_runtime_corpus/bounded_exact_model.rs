// SPDX-License-Identifier: AGPL-3.0-or-later
//! Registered TP-2 members of the FR-355 corpus.

use std::{num::NonZeroUsize, path::PathBuf, time::Duration};

use filament_checked::{key::DeclarationKey, model::capability::Capability};
use filament_contract_codegen as cg;
use filament_contract_codegen::smt::scalar::{ScalarSmtProvider, ScalarSmtSolverSelection};
use filament_exact::Cancel;
use fsl_analyze::analyze::document::Negotiate;
use fsl_analyze::analyze::{
    analyze, AnalysisSettlement, AnalyzeLimits, AnalyzeRequest, BackendTool, ClaimItem,
    Counterexample, DeadlineSupply, Engine, Engines, ItemForm, NegotiatedItem, SourceProvision,
    SubjectBinding, TemporalItem,
};
use fsl_eval::simulation::model::PopulationUniverse;
use fsl_foundation::{BackendId, RequestIndex};
use fsl_replay::{
    CertificateCheckLimits, Certification, CertificationPolicy, CounterexampleKind,
    IncompleteCause, InconclusiveCause, ModelCheckLimit, ProofBasis, RunStats, SmtEncodingLimits,
    TerminalRecord, TerminalValue,
};
use fsl_route::{request::ExtentClassification, Candidate, CandidateOutcome, Registry};
use fsl_semantics::model::observation::{document_reference, DocumentProvision};
use ix_trace_rs::trace;
use serde_json::{json, Value};

use super::{account_cases, BoundedDomain, Disposition, NativeObservation, Observation, Parity};
use crate::qsl4148_analyze_integration::{
    checked_solver_model, framed_slot_model, temporal_negotiator,
};

const MODEL: &str = "ir33/slots";
const SLOT: &str = "ix://ir33/slots/Slot";
const POPULATION: &str = "ix://ir33/slots/slots";
const HORIZON: u64 = 2;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Family {
    Rational,
    Decimal,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Expected {
    Holds,
    Refutes,
    OperationHolds,
    DecimalCoefficientRefusal,
    DecimalInexactRefusal,
    HelperRefusal,
}

impl Expected {
    fn is_semantic_refusal(self) -> bool {
        matches!(
            self,
            Self::DecimalCoefficientRefusal | Self::DecimalInexactRefusal
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Member(Family, Expected);

const MEMBERS: [Member; 8] = [
    Member(Family::Rational, Expected::Holds),
    Member(Family::Rational, Expected::Refutes),
    Member(Family::Rational, Expected::OperationHolds),
    Member(Family::Decimal, Expected::Holds),
    Member(Family::Decimal, Expected::Refutes),
    Member(Family::Decimal, Expected::OperationHolds),
    Member(Family::Decimal, Expected::DecimalCoefficientRefusal),
    Member(Family::Decimal, Expected::DecimalInexactRefusal),
];

const RATIONAL_OPERATIONS: &str = concat!(
    "(let b: Rational[-24,24;1,16] = s.held - rational(1,2) in ",
    "if s.held = rational(1,2) then b = rational(0,1) else b = rational(1,1)) ",
    "and (let p: Rational[-10,9;1,16] = s.held * s.held in ",
    "if s.held = rational(1,2) then p = rational(1,4) else p = rational(9,4)) ",
    "and (let q: Rational[-13,12;1,13] = s.held / s.held in q = rational(1,1)) ",
    "and (let n: Rational[-3,2;1,4] = -s.held in ",
    "if s.held = rational(1,2) then n = rational(-1,2) else n = rational(-3,2)) ",
    "and (s.flag implies (let q: Rational[-4,4;1,4] = 1 / 2 in q = rational(1,2))) ",
    "and (s.flag or (let q: Rational[-4,4;1,4] = 1 / 1 in q = rational(1,1)))",
);

const DECIMAL_OPERATIONS: &str = concat!(
    "(s.held = decimal(50,2) or s.held = decimal(150,2)) ",
    "and (if s.held = decimal(50,2) then ",
    "(let d: Decimal[-30,30;0,2;exact] = decimal(5,1) in ",
    "d - decimal(2,1) = decimal(3,1) and d * d = decimal(25,2) ",
    "and d / decimal(2,0) = decimal(25,2) and -d = decimal(-5,1)) ",
    "else (let d: Decimal[-30,30;0,2;exact] = decimal(4,1) in ",
    "d - decimal(2,1) = decimal(2,1) and d * d = decimal(16,2) ",
    "and d / decimal(2,0) = decimal(2,1) and -d = decimal(-4,1)))",
);

#[derive(Debug, Eq, PartialEq)]
struct BoundedUnrolling;

fn model_document(family: Family) -> Vec<u8> {
    let mut model: Value = serde_json::from_slice(&framed_slot_model()).unwrap();
    let mut ratio = model["types"][0].clone();
    let held = &mut model["types"][1]["fields"][0];
    held["presence"] = json!("required");
    match family {
        Family::Rational => {
            const RATIO: &str = "ix://ir33/slots/Ratio";
            held["typeRef"] = json!(RATIO);
            ratio["identity"] = json!(RATIO);
            ratio["displayName"] = json!("Ratio");
            ratio["scalar"] = json!("rational");
            let origin = ratio["origin"].clone();
            ratio["constraints"] = json!([
                ("minNumerator", 1),
                ("maxNumerator", 3),
                ("minDenominator", 2),
                ("maxDenominator", 4),
            ]
            .map(|(keyword, value)| json!({
                "identity": format!("{RATIO}/{keyword}"), "keyword": keyword,
                "operands": {"value": value}, "appliesTo": RATIO,
                "diagnosticCode": format!("rational.{keyword}"), "origin": origin,
            })));
            model["types"].as_array_mut().unwrap().push(ratio);
        }
        Family::Decimal => {
            held["typeRef"] = json!("ix://filament/native/Decimal");
            held["decimal"] = json!({"precision": 3, "scale": 2});
        }
    }
    serde_json::to_vec(&model).unwrap()
}

fn source(member: Member) -> String {
    let body = match member {
        Member(_, Expected::HelperRefusal) => {
            "s.flag and (s.held = s.held) and TrustedFlag(s.flag)"
        }
        Member(Family::Rational, Expected::Holds) => {
            "s.flag and (let d: Rational[-24,24;1,16] = s.held + s.held in d <= rational(3,1))"
        }
        Member(Family::Rational, Expected::Refutes) => {
            "s.flag and (let d: Rational[-24,24;1,16] = s.held + s.held in d <= rational(2,1))"
        }
        Member(Family::Rational, Expected::OperationHolds) => RATIONAL_OPERATIONS,
        Member(Family::Decimal, Expected::Holds) => "s.flag and s.held + s.held <= decimal(300,2)",
        Member(Family::Decimal, Expected::Refutes) => {
            "s.flag and s.held + s.held <= decimal(200,2)"
        }
        Member(Family::Decimal, Expected::OperationHolds) => DECIMAL_OPERATIONS,
        Member(_, Expected::DecimalCoefficientRefusal) => {
            "if s.flag then s.held * decimal(702,2) <= decimal(999,2) else true"
        }
        Member(_, Expected::DecimalInexactRefusal) => concat!(
            "if s.flag then ",
            "(let d: Decimal[0,20;0,2;exact] = decimal(1,0) in d / decimal(3,0) = d) ",
            "else true",
        ),
    };
    // These rows reach the flip successor before the always cover closes.
    let formula = if member.1 == Expected::OperationHolds || member.1.is_semantic_refusal() {
        format!("always[0,1] holds({body})")
    } else {
        format!("eventually[0,{HORIZON}] holds({body})")
    };
    format!(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
profile t = "filament.temporal.event-position.false-extension/v1";
model M = "{MODEL}";
function TrustedFlag using v(flag: Boolean): Boolean pure {{ flag or not flag }}
pre MayFlip using v on M::Slot::flip {{ not self.flag }}
post Flip using v on M::Slot::flip {{ self.flag }}
temporal Bounded using t over (s: M::Slot) clock "model-steps" on origin {{
    {formula}
}}
"#
    )
}

fn snapshots(
    family: Family,
) -> (
    Vec<fsl_semantics::model::observation::DocumentRef>,
    DocumentProvision,
) {
    let mut initial = Vec::new();
    let mut snapshots = DocumentProvision::new();
    for (index, held) in match family {
        Family::Rational => ["1", "3"].map(|numerator| json!({"kind": "rational", "numerator": numerator, "denominator": "2"})),
        Family::Decimal => [("5", "1"), ("150", "2")].map(|(coefficient, scale)| json!({"kind": "decimal", "coefficient": coefficient, "scale": scale})),
    }.into_iter().enumerate() {
        let snapshot = json!({
            "format": "filament.state.snapshot/v1",
            "identity": {"authority": "test", "identity": format!("exact-model-start-{index}")},
            "observation": "current", "model": {"identity": MODEL},
            "anchor": {"kind": "initialization", "name": "start"},
            "populations": [{"population": POPULATION, "complete": true,
                "objects": [{"key": "s", "type": SLOT, "fields": {"held": held, "flag": {"boolean": false}}}]}],
        }).to_string().into_bytes();
        let reference = document_reference(&snapshot).expect("the original snapshot has an identity");
        initial.push(reference.clone());
        snapshots.insert(reference, snapshot);
    }
    (initial, snapshots)
}

#[derive(Debug)]
struct Leg {
    record: TerminalRecord,
    route: String,
    exploration: Option<RunStats>,
    bound: bool,
    solver_ran: bool,
    no_solver_accounting: bool,
    replayed: bool,
    has_counterexamples: bool,
}

struct PolicyObservations {
    ordinary_authenticated: bool,
    ordinary_route: String,
    required: Leg,
    capped: Leg,
}

fn check_linked_policy(ordinary: &TerminalRecord, observations: PolicyObservations) {
    let PolicyObservations {
        ordinary_authenticated,
        ordinary_route,
        required,
        capped,
    } = observations;
    let basis = ProofBasis::BoundedComplete { depth: HORIZON };
    assert!(
        ordinary_authenticated,
        "ordinary Decimal hold did not settle via authenticated cvc5: {ordinary:?}; {ordinary_route}"
    );
    assert_eq!(ordinary.value().proof_basis(), Some(&basis));
    assert_eq!(
        ordinary.value().certification(),
        Some(Certification::Uncertified)
    );

    assert!(required.bound && required.solver_ran, "{required:?}");
    let TerminalValue::Inconclusive(InconclusiveCause::RetainedProofNotCertified(proof)) =
        required.record.value().native_value()
    else {
        panic!(
            "the caller's certification policy must withhold the proof: {:?}",
            required.record
        );
    };
    assert_eq!(proof.basis(), &basis);
    assert_eq!(proof.certification(), Certification::Uncertified);

    assert!(capped.bound, "{capped:?}");
    assert!(
        capped.no_solver_accounting && !capped.has_counterexamples,
        "{capped:?}"
    );
    let Some(IncompleteCause::Stopped { stop }) = capped.record.value().incomplete_cause() else {
        panic!(
            "the exact script ceiling must return the original typed stop: {:?}",
            capped.record
        );
    };
    let expected = ModelCheckLimit::SmtEncodingMaxScriptBytes.stop_record(1, None);
    assert_eq!(stop.cause, expected.cause);
    assert_eq!(stop.setting, expected.setting);
    assert_eq!(stop.bound, expected.bound);
}

fn run_member(
    member: Member,
    engines: &Engines,
    solver: &BackendId,
    closed_registrations: &[(&str, &Engines)],
    policy: &mut Option<PolicyObservations>,
) -> Observation<AnalysisSettlement, Member, BoundedUnrolling> {
    let source = source(member);
    let (package, models) = checked_solver_model(&source, &model_document(member.0));
    let (initial, snapshots) = snapshots(member.0);
    let keys = vec![String::from("s")];
    let binding = SubjectBinding {
        packages: &models,
        snapshots: &snapshots,
        initial: initial.clone(),
        universes: vec![PopulationUniverse {
            population: DeclarationKey {
                package: MODEL.to_owned(),
                node: POPULATION.to_owned(),
            },
            keys: keys.clone(),
        }],
        universe_selectors: Vec::new(),
    };
    let [node] = package.checked().temporal_clauses() else {
        panic!("one checked bounded item")
    };
    let claim = fsl_replay::node_occurrence(node);
    let clocks =
        fsl_replay_spine::spine::request_model_selections::<fsl_package::UseEmissionBudget>(
            &package,
        )
        .expect("the bounded claim has an admitted event clock");
    let index = RequestIndex::new(0);
    let run = |engines: &Engines, backend: &BackendId, certification, smt_encoding| {
        let mut registry = Registry::new();
        for registration in engines.registrations() {
            registry.register(registration.clone()).unwrap();
        }
        let descriptor = registry
            .descriptor(backend)
            .expect("the selected backend exists");
        let candidates = registry.candidates(Capability::TemporalSatisfaction, Some(backend));
        let CandidateOutcome::Candidates(set) = &candidates else {
            panic!("registered temporal candidate")
        };
        let cancel = Cancel::new();
        let limits = AnalyzeLimits::published(DeadlineSupply::Unbounded);
        let root = limits.route_root(&cancel);
        let exec = root.exec();
        let mut item = ClaimItem::new(
            &package,
            index,
            claim.clone(),
            Capability::TemporalSatisfaction,
            ExtentClassification::Bounded,
            exec.bounds(),
            exec.builder(),
        )
        .unwrap();
        item.backend = Some(backend.clone());
        item.candidates = set.candidates().to_vec();
        item.form = Some(ItemForm::Temporal(TemporalItem {
            max_depth: Some(HORIZON as usize),
            smt_encoding,
            ..Default::default()
        }));
        let (disposition, diagnostic) = temporal_negotiator(descriptor)
            .negotiate(&item, &candidates, exec.bounds(), exec.builder(), &cancel)
            .unwrap();
        let selection = format!("{disposition:?}, diagnostic={diagnostic:?}");
        let selected = disposition.target().map(Candidate::id) == Some(backend);
        let outcome = analyze(
            &package,
            &AnalyzeRequest {
                binding: binding.clone(),
                provision: SourceProvision::single(
                    package.checker_record().source(),
                    source.as_bytes(),
                )
                .with_temporal_selections(clocks.clone()),
                items: vec![NegotiatedItem {
                    item,
                    disposition,
                    diagnostic,
                }],
                certification,
                invocation: None,
            },
            engines,
            &limits,
            &cancel,
        )
        .expect("both routes admit the same original bounded model")
        .into_value();
        let Ok([record]) = <[_; 1]>::try_from(outcome.records) else {
            panic!("one terminal record")
        };
        let detail = outcome.details.first();
        let accounting = detail.and_then(|detail| detail.accounting.as_ref().ok());
        let tool = accounting.and_then(|accounting| accounting.tool());
        Leg {
            route: format!(
                "requested backend={backend:?}, item={index:?}; {selection}; accounting={:?}",
                detail.map(|detail| &detail.accounting)
            ),
            bound: selected && record.request_index() == index && record.backend() == Some(backend),
            solver_ran: tool.map(BackendTool::name) == Some("cvc5"),
            no_solver_accounting: accounting.is_some_and(|accounting| {
                accounting.tool().is_none() && accounting.cross_check_tool().is_none()
            }),
            has_counterexamples: !outcome.counterexamples.is_empty(),
            replayed: outcome.counterexamples.iter().any(|witness| {
                if witness.request_index != index || &witness.backend != backend {
                    return false;
                }
                let Counterexample::Temporal { counterexample, .. } = &witness.counterexample
                else {
                    return false;
                };
                counterexample.kind == CounterexampleKind::Formula
                    && counterexample.initial_state == 1
                    && counterexample.prefix.len() == 1
                    && counterexample
                        .over_binding
                        .as_ref()
                        .is_some_and(|instance| instance.key == "s")
            }),
            exploration: detail.and_then(|detail| detail.exploration),
            record,
        }
    };
    let ordinary = |engines: &Engines, backend: &BackendId| {
        run(engines, backend, CertificationPolicy::AdmitAny, None)
    };
    let native = ordinary(engines, &BackendId::new("en-1"));
    let smt = ordinary(engines, solver);
    if member == Member(Family::Decimal, Expected::Holds) {
        *policy = Some(PolicyObservations {
            ordinary_authenticated: smt.bound && smt.solver_ran,
            ordinary_route: smt.route.clone(),
            required: run(engines, solver, CertificationPolicy::RequireCertified, None),
            capped: run(
                engines,
                solver,
                CertificationPolicy::AdmitAny,
                Some(SmtEncodingLimits {
                    max_script_bytes: 1,
                    ..SmtEncodingLimits::default()
                }),
            ),
        });
    }
    if member.1 == Expected::OperationHolds {
        let stats = native
            .exploration
            .expect("the native leg explores the checked model");
        assert_eq!(
            stats.generated_model_initial_states, 2,
            "{member:?} must reach both original numeric rows"
        );
        assert!(
            stats.depth >= 1,
            "{member:?} must reach the live flip successor"
        );
    }
    for &(control, engines) in closed_registrations {
        let denied = ordinary(engines, solver);
        assert!(
            denied.bound,
            "{control} selects the original {member:?} item"
        );
        assert!(
            matches!(
                denied.record.value().native_value(),
                TerminalValue::Unsupported(_)
            ),
            "{control} must refuse {member:?}: {:?}",
            denied.record
        );
        assert!(
            !denied.solver_ran,
            "{control} must stop before launching cvc5"
        );
    }
    if member.1 == Expected::HelperRefusal {
        assert!(
            native.bound && smt.bound,
            "both backends must select the original helper item: {native:?}; {smt:?}"
        );
        assert!(
            matches!(smt.record.value(), TerminalValue::Unsupported(_)),
            "{member:?}: {smt:?}"
        );
        let detail = smt
            .record
            .disposition_detail()
            .or_else(|| smt.record.diagnostic_detail())
            .unwrap_or_else(|| {
                panic!("the rejected helper must have a typed disposition: {smt:?}")
            });
        assert_eq!(
            detail.get("form").and_then(Value::as_str),
            Some("out-of-fragment"),
            "{detail:?}"
        );
        assert_eq!(
            detail
                .get("locus")
                .and_then(|locus| locus.get("operation"))
                .and_then(Value::as_str),
            Some("call"),
            "{detail:?}"
        );
        assert!(
            !smt.solver_ran,
            "the helper must refuse before cvc5: {smt:?}"
        );
        assert!(native.record.value().proof_basis().is_some());
    }
    let replay_matches = match member.1 {
        Expected::Refutes => native.replayed && smt.replayed,
        expected if expected.is_semantic_refusal() => {
            !native.has_counterexamples
                && !smt.has_counterexamples
                && native.record.replay_result().is_none()
                && smt.record.replay_result().is_none()
        }
        _ => true,
    };
    let authenticated = native.bound && smt.bound && smt.solver_ran && replay_matches;
    let native = if member.1.is_semantic_refusal() {
        NativeObservation::SemanticRefusal(Box::new(native.record))
    } else {
        NativeObservation::Exhaustion {
            value: native.record.into_parts().1,
            exploration: native.exploration,
        }
    };
    Observation {
        member,
        claim,
        form: BoundedUnrolling,
        domain: BoundedDomain::TemporalUnrolling {
            initials: initial,
            keys,
            depth: HORIZON,
        },
        smt: AnalysisSettlement::Terminal(Box::new(smt.record)),
        native,
        authenticated,
    }
}

fn generic_provider(cvc5: PathBuf) -> ScalarSmtProvider {
    let encoding = SmtEncodingLimits::default();
    let certificate = CertificateCheckLimits::default();
    let bytes = |limit| NonZeroUsize::new(usize::try_from(limit).unwrap()).unwrap();
    ScalarSmtProvider::new(
        ScalarSmtSolverSelection {
            executable: cvc5,
            arguments: ["--lang=smt2", "--produce-models", "--dump-models"]
                .map(Into::into)
                .into(),
        },
        None,
        cg::smt::ProcessLimits {
            input_bytes: bytes(encoding.max_script_bytes),
            output_bytes: bytes(certificate.max_certificate_bytes),
            wall_clock: Duration::MAX,
            memory_bytes: None,
        },
        encoding,
    )
}

#[test]
#[ignore = "requires qualified registered exact bounded model support, cvc5 and hard process-group memory enforcement"]
#[trace(
    "FSpec-TC-270",
    "FSpec-FR-355-AC-1",
    "FSpec-FR-355-AC-2",
    "FSpec-FR-355-AC-3",
    "FSpec-FR-355-AC-4",
    "FSpec-FR-837-AC-2",
    "FSpec-FR-837-AC-4",
    "FSpec-FR-837-AC-5"
)]
fn real_cvc5_registered_bounded_exact_model_parity_corpus() {
    let cvc5 = PathBuf::from(std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN"));
    let (descriptor, normal) = cg::smt::linked_smt_engine(cvc5.clone(), None).unwrap();
    let (_, qualified) = cg::smt::linked_smt_engine(cvc5.clone(), None).unwrap();
    let qualified = qualified.qualify_linked_exact_model_for_test();
    let generic = Engine::external(
        descriptor.clone(),
        BackendTool::new("filament-contract-codegen", env!("CARGO_PKG_VERSION")).unwrap(),
        Box::new(generic_provider(cvc5)),
    )
    .unwrap()
    .qualify_linked_exact_model_for_test();
    assert_eq!(normal.manifest_wire(), qualified.manifest_wire());
    assert_eq!(normal.manifest_wire(), generic.manifest_wire());
    let install = |engine| {
        let mut engines = Engines::fsl().unwrap();
        engines.with(engine).unwrap();
        engines
    };
    let engines = install(qualified);
    let normal = install(normal);
    let generic = install(generic);
    let closed = [
        ("ordinary linked registration", &normal),
        ("generic registration", &generic),
    ];
    let mut policy = None;
    let observations = MEMBERS
        .iter()
        .map(|&member| run_member(member, &engines, descriptor.id(), &closed, &mut policy))
        .collect();
    let rows = account_cases(&MEMBERS, observations, |_| BoundedUnrolling)
        .expect("each bounded member is retained once");
    for row in &rows {
        row.report();
    }
    let ordinary = rows
        .iter()
        .find(|row| row.observation.member == Member(Family::Decimal, Expected::Holds))
        .expect("the ordinary Decimal hold is an ordered member");
    let AnalysisSettlement::Terminal(ordinary) = &ordinary.observation.smt else {
        panic!("the ordinary Decimal hold has a terminal record");
    };
    check_linked_policy(
        ordinary,
        policy.expect("the Decimal hold exercised both policies"),
    );
    for (row, member) in rows.iter().zip(MEMBERS) {
        assert_eq!(row.observation.member, member);
        let expected = match member.1 {
            Expected::Holds | Expected::OperationHolds => Disposition::Proved,
            Expected::Refutes => Disposition::Refuted,
            Expected::DecimalCoefficientRefusal => Disposition::DecimalOutOfDomain,
            Expected::DecimalInexactRefusal => Disposition::InexactDecimal,
            Expected::HelperRefusal => unreachable!("helpers are outside the admitted corpus"),
        };
        assert_eq!(row.parity, Parity::Agreement(expected), "{member:?}");
        if expected == Disposition::Proved {
            let AnalysisSettlement::Terminal(record) = &row.observation.smt else {
                panic!("bounded proof is terminal")
            };
            assert_eq!(
                record.value().proof_basis(),
                Some(&ProofBasis::BoundedComplete { depth: HORIZON })
            );
            assert_eq!(
                record.value().certification(),
                Some(Certification::Uncertified)
            );
        }
    }

    for family in [Family::Rational, Family::Decimal] {
        let unavailable = run_member(
            Member(family, Expected::HelperRefusal),
            &engines,
            descriptor.id(),
            &[],
            &mut None,
        );
        assert!(
            !unavailable.authenticated,
            "an unsupported helper is outside the parity members"
        );
    }

    let original = &rows[0].observation;
    let mutation = Observation {
        member: original.member,
        claim: original.claim.clone(),
        form: BoundedUnrolling,
        domain: original.domain.clone(),
        smt: &original.smt,
        native: NativeObservation::Exhaustion {
            value: TerminalValue::Refuted,
            exploration: None,
        },
        authenticated: original.authenticated,
    };
    let mutated = account_cases(&[original.member], vec![mutation], |_| BoundedUnrolling).unwrap();
    mutated[0].report();
    assert_eq!(mutated[0].parity, Parity::Failure);
    assert_eq!(mutated[0].observation.claim, original.claim);
    assert!(std::ptr::eq(mutated[0].observation.smt, &original.smt));
    assert_eq!(
        super::smt_disposition(mutated[0].observation.smt),
        Some(Disposition::Proved)
    );
    assert_eq!(
        super::native_disposition(
            &mutated[0].observation.native,
            &mutated[0].observation.domain
        ),
        Some(Disposition::Refuted)
    );
    assert_eq!(rows[0].parity, Parity::Agreement(Disposition::Proved));
}
