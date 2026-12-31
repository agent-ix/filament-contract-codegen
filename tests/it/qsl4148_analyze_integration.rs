//! Codegen-to-analyzer integration checks whose implementation belongs to
//! Codegen but whose observable disposition is settled by FSL.

use filament_contract_codegen as cg;
use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass};
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{
    analyze_items, value_item, AnalysisSettlement, DispositionDiagnostic, DispositionKind, Engines,
};
use fsl_analyze::value_check::ValueRequest;
use fsl_foundation::{
    budget::{OutputAdmission, OutputAdmissionLimits},
    BackendId, RequestIndex, SourceIdentity,
};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::{BackendDescriptor, Candidate, ManifestMembers, ProviderOrigin, Registry};
use ix_trace_rs::trace;
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use super::smt_runtime_corpus::{BoundedDomain, Member, NativeObservation, Observation};

fn negotiate_item(
    manifest: &[cg::NegotiationDescriptor],
    item: &cg::RequestItem,
) -> Result<cg::SettlementDisposition, Box<cg::EnvelopeRefusal>> {
    let mut context = cg::kani::generate::context::GenerationContext::new(
        filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536),
    );
    cg::negotiate_item(&mut context, manifest, item)
}

const BACKEND: &str = "qsl4148-kani";

fn bounds_storage(cancel: &Cancel) -> (Bounds, StorageBudget) {
    let bounds = Bounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        cancel.clone(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
    (bounds, storage)
}

fn test_owners() -> (Cancel, Bounds, StorageBudget) {
    let cancel = Cancel::new();
    let (bounds, storage) = bounds_storage(&cancel);
    (cancel, bounds, storage)
}

fn eval_context(bounds: &Bounds) -> fsl_eval::context::EvalContext<'_> {
    fsl_eval::context::EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        fsl_eval::context::StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    )
}

fn package_with_integer_division() -> CheckedPackage {
    let (_cancel, bounds, storage) = test_owners();
    let text = "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function quotient using v(a: Integer, b: Integer): Integer pure {\
             if b != 0 then a div b else 0 }\n";
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-4148", "division-bound"),
        "division-bound.native",
        text.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the division source parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the division unit builds");
    let mut declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "qsl-4148-division".to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the package declarations assemble");
    declarations.integer_division = Some(
        fsl_semantics::check::admit_integer_division(
            &[fsl_semantics::value::DefinitionRole::IntegerDivisionEuclidean.reference()],
            None,
        )
        .expect("the Euclidean division declaration is admitted"),
    );
    let graph = declarations
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the source forms a checked package");
    CheckedPackage::link(graph)
}

fn package_with_bounded_value() -> CheckedPackage {
    let (_cancel, bounds, storage) = test_owners();
    let text = "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function IsAtLeastOne using v(n: Int[0, 1]): Boolean pure { n >= 1 }\n";
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-4148", "bounded-value"),
        "bounded-value.native",
        text.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the bounded source parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the bounded unit builds");
    let declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "qsl-4148-bounded".to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the package declarations assemble");
    let graph = declarations
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the source forms a checked package");
    CheckedPackage::link(graph)
}

fn solver_model_package(source: &str) -> (CheckedPackage, fsl_model_intake::ModelPackageInput) {
    let model_id = "qsl4148/model";
    let model_uri = format!("ix://{model_id}");
    let cell_uri = format!("{model_uri}/Cell");
    let cells_uri = format!("{model_uri}/cells");
    let provenance = || {
        json!({"source": {"sourceIdentity": format!("{model_uri}/spec"),
            "path": "model.fspec", "startLine": 1, "startColumn": 1}})
    };
    let model_document = json!({
        "contractVersion": "2.0.0",
        "canonicalization": {"algorithm": "rfc8785-v1"},
        "source": {"identity": format!("{model_uri}/spec"), "version": "1.0.0", "dialect": "spec-bundle"},
        "package": {"identity": model_id, "version": "1.0.0", "mappingVersions": [], "profileVersions": []},
        "occurrences": [], "extensions": [],
        "constructs": [
            {"kind": {"module": model_id, "name": "object_type"}, "moduleVersion": "1.0.0",
                "construct": {"identity": "none", "shape": "record", "members": {},
                    "meaning": fsl_semantics::model::intake::meaning::OBJECT_TYPE}},
            {"kind": {"module": model_id, "name": "population"}, "moduleVersion": "1.0.0",
                "construct": {"identity": "none", "shape": "record", "members": {},
                    "meaning": fsl_semantics::model::intake::meaning::POPULATION}}
        ],
        "types": [{"identity": cell_uri, "displayName": "Cell",
            "kind": {"module": model_id, "name": "object_type"}, "roles": [],
            "origin": provenance(), "constraints": [], "extensions": [], "unknownPolicy": "reject",
            "supertypes": [], "fields": [], "operations": [], "relationships": []}],
        "populations": [{"identity": cells_uri, "displayName": "cells",
            "kind": {"module": model_id, "name": "population"}, "members": [cell_uri],
            "extent": "closed", "origin": provenance()}]
    }).to_string().into_bytes();
    checked_solver_model(source, &model_document)
}

pub(super) fn checked_solver_model(
    source: &str,
    model_document: &[u8],
) -> (CheckedPackage, fsl_model_intake::ModelPackageInput) {
    let (_cancel, bounds, storage) = test_owners();
    let model_input = fsl_model_intake::package_input([model_document], &bounds, &storage)
        .expect("the model package input admits");
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-4148", "temporal-proof"),
        "temporal-proof.native",
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the temporal unit parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the temporal unit builds");
    let selections = fsl_semantics::model::intake::admit_unit(
        &unit.selections().models,
        &model_input,
        fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
        &bounds,
        &storage,
    )
    .expect("the model selection admits");
    let graph = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "qsl4148-temporal-proof".to_owned(),
        unit,
        selections,
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the package assembles")
    .check(
        CheckMode::Linked,
        CheckingLimits::default(),
        &fsl_eval::value::S6aRewardEvaluator,
    )
    .expect("the temporal package checks");
    (CheckedPackage::link(graph), model_input)
}

pub(super) fn framed_slot_model() -> Vec<u8> {
    let model_id = "ir33/slots";
    let slot = "ix://ir33/slots/Slot";
    let level = "ix://ir33/slots/Level";
    let population = "ix://ir33/slots/slots";
    let origin = json!({"source":{"sourceIdentity":"ix://ir33/slots/spec",
        "path":"slots.fspec","startLine":1,"startColumn":1}});
    let kind = |name| json!({"module":model_id,"name":name});
    let constraints = [("min", "0"), ("max", "1")].map(|(keyword, value)| {
        json!({"identity":format!("{level}/{keyword}"),"keyword":keyword,
            "operands":{"value":value},"appliesTo":"ix://filament/native/Integer",
            "diagnosticCode":format!("bound.{keyword}"),"origin":origin})
    });
    let field = |name, type_ref, presence| {
        json!({"identity":format!("{slot}/{name}"),"name":name,"typeRef":type_ref,
            "presence":presence,"nullable":false,"defaultKind":"none",
            "multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true},"origin":origin})
    };
    let constructs = [
        (
            "object_type",
            fsl_semantics::model::intake::meaning::OBJECT_TYPE,
        ),
        (
            "population",
            fsl_semantics::model::intake::meaning::POPULATION,
        ),
        (
            "value_type",
            fsl_semantics::model::intake::meaning::VALUE_TYPE,
        ),
    ]
    .map(|(name, meaning)| {
        json!({"kind":kind(name),"moduleVersion":"1.0.0",
            "construct":{"identity":"none","shape":"record","members":{},"meaning":meaning}})
    });
    json!({
        "contractVersion":"2.0.0",
        "canonicalization":{"algorithm":"rfc8785-v1"},
        "source":{"identity":"ix://ir33/slots/spec","version":"1.0.0","dialect":"spec-bundle"},
        "package":{"identity":model_id,"version":"1.0.0","mappingVersions":[],"profileVersions":[]},
        "occurrences":[],"extensions":[],"constructs":constructs,
        "types":[
            {"identity":level,"displayName":"Level","kind":kind("value_type"),"scalar":"integer",
                "roles":[],"origin":origin,"constraints":constraints,"extensions":[],"unknownPolicy":"reject"},
            {"identity":slot,"displayName":"Slot","kind":kind("object_type"),"roles":[],
                "origin":origin,"constraints":[],"extensions":[],"unknownPolicy":"reject",
                "supertypes":[],"relationships":[],
                "fields":[field("held",level,"optional"),
                    field("flag","ix://filament/native/Boolean","required")],
                "operations":[{"identity":format!("{slot}/flip"),"name":"flip",
                    "params":[],"pre":[],"post":[],"origin":origin,
                    "frame":{"modifies":[],"creates":[],"deletes":[],
                        "modifies_receiver":[format!("{slot}/flag")]}}]}
        ],
        "populations":[{"identity":population,"displayName":"slots","kind":kind("population"),
            "members":[slot],"extent":"closed","origin":origin}]
    })
    .to_string()
    .into_bytes()
}

#[test]
#[trace("FSpec-TC-270", "FSpec-FR-355-AC-1", "FSpec-FR-355-AC-2")]
#[ignore = "requires qualified cvc5 and hard process-group memory enforcement"]
fn temporal_induction_matches_native_exhaustion_of_the_framed_population() {
    use fsl_replay::ProofBasis;
    use fsl_semantics::model::observation::{document_reference, DocumentProvision};

    let source = r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
profile t = "filament.temporal.infinite-trace/v1";
model M = "ir33/slots";
pre MayFlip using v on M::Slot::flip { present(self.held) }
post Flip using v on M::Slot::flip { self.flag = not pre(self.flag) }
temporal Safe using t over (s: M::Slot) clock "model-steps" on origin {
    always holds(not present(s.held) implies not s.flag)
}
"#;
    // A slot without a value cannot flip. Keeping its flag false detects an
    // operation that writes another member's flag outside the receiver frame.
    let bytes = json!({
        "format":"filament.state.snapshot/v1",
        "identity":{"authority":"test","identity":"ir33-slots-start"},
        "observation":"current","model":{"identity":"ir33/slots"},
        "anchor":{"kind":"initialization","name":"start"},
        "populations":[{"population":"ix://ir33/slots/slots","complete":true,"objects":[
            {"key":"a","type":"ix://ir33/slots/Slot","fields":{
                "held":{"absent":{}},"flag":{"boolean":false}}},
            {"key":"b","type":"ix://ir33/slots/Slot","fields":{
                "held":{"present":{"integer":"0"}},"flag":{"boolean":false}}}
        ]}]
    })
    .to_string()
    .into_bytes();
    let initial = document_reference(&bytes).expect("snapshot has a document reference");
    let snapshots = DocumentProvision::from([(initial.clone(), bytes)]);
    let cvc5 = std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN");
    let z3 = std::env::var_os("FILAMENT_Z3_BIN").map(Into::into);
    let (descriptor, smt) = cg::smt::linked_smt_engine(cvc5.into(), z3).unwrap();
    let mut engines = Engines::fsl().unwrap();
    engines.with(smt).unwrap();
    let observation =
        run_framed_population(source, vec![initial], &snapshots, &descriptor, &engines);
    assert!(observation.authenticated);
    let NativeObservation::Exhaustion { value: native, .. } = &observation.native else {
        panic!("the native route exhausts the framed population");
    };
    let AnalysisSettlement::Terminal(smt) = &observation.smt else {
        panic!("the SMT route settles the original claim");
    };
    assert_eq!(native.proof_basis(), Some(&ProofBasis::Exhaustive));
    assert_eq!(
        smt.value().proof_basis(),
        Some(&ProofBasis::Inductive { depth: 1 }),
        "{smt:?}"
    );
}

fn run_framed_population(
    source: &str,
    initial: Vec<fsl_semantics::model::observation::DocumentRef>,
    snapshots: &fsl_semantics::model::observation::DocumentProvision,
    descriptor: &BackendDescriptor,
    engines: &Engines,
) -> Observation {
    use filament_checked::model::capability::Capability;
    use filament_semantic_value::provenance::OccurrenceKey;
    use fsl_analyze::analyze::document::Negotiate;
    use fsl_analyze::analyze::{
        analyze, AnalyzeLimits, AnalyzeRequest, BackendTool, ClaimItem, DeadlineSupply, ItemForm,
        NegotiatedItem, SourceProvision, SubjectBinding, TemporalItem,
    };
    use fsl_eval::simulation::model::PopulationUniverse;
    use fsl_route::{request::ExtentClassification, ObligationForm};

    let (package, models) = checked_solver_model(source, &framed_slot_model());
    let [clause] = package.checked().temporal_clauses() else {
        panic!("expected exactly one checked temporal clause");
    };
    let claim = OccurrenceKey::new(clause.identity().clone(), clause.claim().clone());
    let universe = PopulationUniverse {
        population: filament_checked::key::DeclarationKey {
            package: "ir33/slots".into(),
            node: "ix://ir33/slots/slots".into(),
        },
        keys: ["a".into(), "b".into()].into(),
    };
    let mut registry = Registry::new();
    for registration in engines.registrations() {
        registry.register(registration.clone()).unwrap();
    }
    let (cancel, bounds, storage) = test_owners();
    let eval = eval_context(&bounds);
    let index = RequestIndex::new(0);
    let run = |backend: &BackendId| {
        let registered = registry.descriptor(backend).expect("backend is registered");
        let candidates = registry.candidates(Capability::TemporalSatisfaction, Some(backend));
        let fsl_route::CandidateOutcome::Candidates(set) = &candidates else {
            panic!("expected candidates for {backend:?}");
        };
        let mut item = ClaimItem::new(
            &package,
            index,
            claim.clone(),
            Capability::TemporalSatisfaction,
            // Induction selects an unbounded trace. The object keys, field domains
            // and initial states of the transition system below are finite.
            ExtentClassification::Unbounded {
                finite_bound_available: false,
            },
            eval.bounds(),
            eval.builder(),
        )
        .unwrap();
        item.backend = Some(backend.clone());
        item.candidates = set.candidates().to_vec();
        item.form = Some(ItemForm::Temporal(TemporalItem::default()));
        let mut negotiator = CodegenNegotiator {
            descriptor: codegen_descriptor(registered),
            calls: AtomicUsize::new(0),
        };
        let (disposition, diagnostic) = negotiator
            .negotiate(&item, &candidates, &bounds, &storage, &cancel)
            .unwrap();
        let selected = disposition.target().map(Candidate::id) == Some(backend);
        let outcome = analyze(
            &package,
            &AnalyzeRequest {
                binding: SubjectBinding {
                    packages: &models,
                    snapshots,
                    initial: initial.clone(),
                    universes: vec![universe.clone()],
                    universe_selectors: Vec::new(),
                },
                provision: SourceProvision::single(
                    package.checker_record().source(),
                    source.as_bytes(),
                ),
                items: vec![NegotiatedItem {
                    item,
                    disposition,
                    diagnostic,
                }],
                certification: Default::default(),
                invocation: None,
            },
            engines,
            &AnalyzeLimits::published(DeadlineSupply::Unbounded),
            &cancel,
        )
        .expect("both routes admit the same finite model")
        .into_value();
        let Ok([record]) = <[_; 1]>::try_from(outcome.records) else {
            panic!("expected one result from {backend:?}");
        };
        let correct_binding =
            selected && record.request_index() == index && record.backend() == Some(backend);
        let detail = outcome.details.first();
        let exploration = detail.and_then(|detail| detail.exploration);
        let tool = detail
            .and_then(|detail| detail.accounting.as_ref().ok())
            .and_then(|accounting| accounting.tool())
            .map(BackendTool::name);
        (record, correct_binding, tool == Some("cvc5"), exploration)
    };
    let (native, native_bound, _, exploration) = run(&BackendId::new("en-1"));
    let (smt, smt_bound, cvc5_ran, _) = run(descriptor.id());
    Observation {
        member: Member::FrameInduction,
        claim,
        form: ObligationForm::Induction,
        domain: BoundedDomain::FramedPopulation {
            initials: initial,
            keys: universe.keys,
        },
        smt: AnalysisSettlement::Terminal(Box::new(smt)),
        native: NativeObservation::Exhaustion {
            value: native.into_parts().1,
            exploration,
        },
        authenticated: native_bound && smt_bound && cvc5_ran,
    }
}

pub(super) fn observe_framed_induction(
    descriptor: &BackendDescriptor,
    engines: &Engines,
) -> Observation {
    use fsl_semantics::model::observation::{document_reference, DocumentProvision};

    let source = r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
profile t = "filament.temporal.infinite-trace/v1";
model M = "ir33/slots";
pre MayFlip using v on M::Slot::flip { present(self.held) }
post Flip using v on M::Slot::flip { self.flag = not pre(self.flag) }
temporal Safe using t over (s: M::Slot) clock "model-steps" on origin {
    always holds((present(s.held) implies value(s.held) = 0) and (not present(s.held) implies not s.flag))
}
"#;
    // These are all slot values satisfying the property. A permitted flip
    // only changes the receiver's flag and keeps it in this set.
    let states = [(None, false), (Some("0"), false), (Some("0"), true)];
    let object = |key: &str, (held, flag): (Option<&str>, bool)| {
        let held = match held {
            Some(value) => json!({"present":{"integer":value}}),
            None => json!({"absent":{}}),
        };
        json!({"key":key,"type":"ix://ir33/slots/Slot","fields":{
            "held":held,"flag":{"boolean":flag}
        }})
    };
    let mut initial = Vec::new();
    let mut snapshots = DocumentProvision::new();
    for (a, left) in states.into_iter().enumerate() {
        for (b, right) in states.into_iter().enumerate() {
            let snapshot = json!({
                "format":"filament.state.snapshot/v1",
                "identity":{"authority":"test","identity":format!("ir33-slots-start-{a}-{b}")},
                "observation":"current","model":{"identity":"ir33/slots"},
                "anchor":{"kind":"initialization","name":"start"},
                "populations":[{"population":"ix://ir33/slots/slots","complete":true,
                    "objects":[object("a", left),object("b", right)]}]
            })
            .to_string()
            .into_bytes();
            let reference = document_reference(&snapshot).expect("snapshot has a reference");
            initial.push(reference.clone());
            snapshots.insert(reference, snapshot);
        }
    }
    assert_eq!(snapshots.len(), 9);
    run_framed_population(source, initial, &snapshots, descriptor, engines)
}

fn single_cell_initial() -> (
    fsl_semantics::model::observation::DocumentProvision,
    fsl_semantics::model::observation::DocumentRef,
    fsl_eval::simulation::model::PopulationUniverse,
) {
    let snapshot = json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": "test", "identity": "initial"},
        "observation": "current", "model": {"identity": "qsl4148/model"},
        "anchor": {"kind": "initialization", "name": "start"},
        "populations": [{"population": "ix://qsl4148/model/cells", "complete": true,
            "objects": [{"key": "cell-1", "type": "ix://qsl4148/model/Cell", "fields": {}}]}]
    })
    .to_string()
    .into_bytes();
    let initial = fsl_semantics::model::observation::document_reference(&snapshot)
        .expect("the initialization snapshot identifies itself");
    let snapshots =
        fsl_semantics::model::observation::DocumentProvision::from([(initial.clone(), snapshot)]);
    let universe = fsl_eval::simulation::model::PopulationUniverse {
        population: filament_checked::key::DeclarationKey {
            package: "qsl4148/model".to_owned(),
            node: "ix://qsl4148/model/cells".to_owned(),
        },
        keys: vec!["cell-1".to_owned()],
    };
    (snapshots, initial, universe)
}

#[trace("FR-290-AC-21", "FR-045-AC-3", "FR-058-AC-11", "FR-621-AC-29")]
#[test]
#[ignore = "requires qualified cvc5 and Z3 and hard process-group memory enforcement"]
fn codegen_temporal_smt_proof_is_settled_by_fsl() {
    use std::{ffi::OsString, num::NonZeroUsize, path::Path, time::Duration};

    use filament_semantic_value::provenance::OccurrenceKey;
    use fsl_analyze::analyze::{
        checked_model_subject, ClaimItem, ItemForm, ItemOptions, TemporalItem,
    };
    use fsl_analyze::model_check::smt::BoundSmtProofRequest;
    use fsl_foundation::RequestIndex;
    use fsl_replay::{CertificateCheckLimits, CheckItem, SmtProofBasis};

    let source = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        profile t = \"filament.temporal.event-position.false-extension/v1\";\n\
        model M = \"qsl4148/model\";\n\
        temporal Safe using t over (x: M::Cell) clock \"model-steps\" on origin { always[0,0] holds(true) }\n";
    let (package, model_documents) = solver_model_package(source);
    let clause_node = &package.checked().temporal_clauses()[0];
    let occurrence =
        OccurrenceKey::new(clause_node.identity().clone(), clause_node.claim().clone());
    let backend = BackendId::new("qsl4148-smt");
    let clocks =
        fsl_replay_spine::spine::request_model_selections::<fsl_package::UseEmissionBudget>(
            &package,
        )
        .expect("the source temporal clock selection resolves");
    let (snapshots, initial_ref, universe) = single_cell_initial();
    let subject = fsl_eval::model_subject::ModelSubject {
        simulation: fsl_eval::simulation::model::ModelSimulationRequest {
            input: fsl_eval::simulation::model::ModelCheckInput::source(&package),
            packages: &model_documents,
            snapshots: &snapshots,
            initial: vec![initial_ref],
            universes: vec![universe],
            limits: fsl_eval::simulation::model::SubjectRunLimits {
                normalization: fsl_semantics::model::accounting::ModelNormalizationLimits::default(
                ),
                observation: fsl_semantics::model::observation::ObservationLimits::default(),
                expansion: fsl_eval::simulation::model::ExpansionLimits {
                    max_candidates: 100,
                },
                emit: fsl_package::EmitLimits::fixture(),
            },
        },
        proof_bounds: Vec::new(),
    };
    let (cancel, bounds, _storage) = test_owners();
    let mut eval = eval_context(&bounds);
    let request = fsl_replay::CertificateRequest {
        subject: checked_model_subject(&subject, &eval)
            .expect("the FSL source subject fits its owners")
            .expect("the FSL source subject is constructible"),
        package_provision: Ok(None),
        temporal_clock_selections: &clocks,
        item: CheckItem::Clause { claim: &occurrence },
        smt_encoding: fsl_replay::SmtEncodingLimits::default(),
    };
    let routed_item = ClaimItem {
        request_index: RequestIndex::new(0),
        claim: occurrence.clone(),
        kind: filament_checked::model::capability::Capability::TemporalSatisfaction,
        extent: fsl_route::request::ExtentClassification::Bounded,
        backend: Some(backend),
        candidates: Vec::new(),
        options: ItemOptions {
            required: true,
            ..ItemOptions::default()
        },
        form: Some(ItemForm::Temporal(TemporalItem::default())),
    };
    let bound =
        BoundSmtProofRequest::new(&routed_item, BackendId::new("qsl4148-smt"), request, &eval)
            .expect("the source subject fits the evaluation owner")
            .expect("the Codegen solver run binds to the exact FSL claim");
    let executable = std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN");
    let z3 = cg::smt::z3::Z3SolverSelection {
        executable: std::env::var_os("FILAMENT_Z3_BIN")
            .expect("set FILAMENT_Z3_BIN")
            .into(),
        arguments: ["-in".into(), "-smt2".into()].into(),
    };
    let settled = cg::smt::temporal::run_and_settle_temporal_smt_proof(
        bound.certificate_request(),
        SmtProofBasis::BoundedComplete { depth: 0 },
        Path::new(&executable),
        &[OsString::from("--lang=smt2")],
        Some(&z3),
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("positive input limit"),
            wall_clock: Duration::from_secs(60),
            output_bytes: NonZeroUsize::new(1 << 20).expect("positive output limit"),
            memory_bytes: None,
        },
        &CertificateCheckLimits::default(),
        &mut OutputAdmission::new(OutputAdmissionLimits {
            projected_nodes: 1_000_000,
        }),
        &mut eval,
        &cancel,
    )
    .expect("the Codegen run returns typed solver settlement");
    let cg::smt::temporal::TemporalSmtProofResult::Settled(settlement) = settled else {
        panic!("the unsatisfiable query settles through FSL: {settled:?}");
    };
    assert!(matches!(
        settlement.terminal(),
        &fsl_replay::TerminalValue::Proved { .. }
    ));
    assert!(
        !settlement.queries.is_empty(),
        "the solver settlement contains at least one query"
    );
    assert!(settlement
        .queries
        .iter()
        .all(|query| query.process().started));
    assert!(settlement
        .queries
        .iter()
        .all(|query| query.checked_version().is_some()));
    assert!(settlement.cross_check.queries.iter().any(|query| {
        query.process.as_ref().is_some_and(|run| run.started) && query.checked_version.is_some()
    }));
}

fn ir1709_wide_transition_model() -> Vec<u8> {
    let package = "ir1709/wide-transition";
    let gadget = format!("ix://{package}/Gadget");
    let wide = format!("ix://{package}/Wide");
    let population = format!("ix://{package}/gadgets");
    let origin = json!({"source":{"sourceIdentity":format!("ix://{package}/spec"),
        "path":"wide-transition.fspec","startLine":1,"startColumn":1}});
    let kind = |name| json!({"module":package,"name":name});
    let constraint = |keyword: &str, value: &str| {
        json!({"identity":format!("{wide}/{keyword}"),"keyword":keyword,
            "operands":{"value":value},"appliesTo":"ix://filament/native/Integer",
            "diagnosticCode":format!("wide.{keyword}"),"origin":origin})
    };
    let field = json!({"identity":format!("{gadget}/hit"),"name":"hit","typeRef":"ix://filament/native/Boolean",
        "presence":"required","nullable":false,"defaultKind":"none","origin":origin,
        "multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
    let parameter = json!({"identity":format!("{gadget}/widen/n"),"name":"n","typeRef":wide,
        "presence":"required","nullable":false,"defaultKind":"none","origin":origin,
        "multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
    json!({
        "contractVersion":"2.0.0",
        "canonicalization":{"algorithm":"rfc8785-v1"},
        "source":{"identity":format!("ix://{package}/spec"),"version":"1.0.0","dialect":"spec-bundle"},
        "package":{"identity":package,"version":"1.0.0","mappingVersions":[],"profileVersions":[]},
        "occurrences":[],"extensions":[],
        "constructs":[
            {"kind":kind("object_type"),"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.object-type/v1"}},
            {"kind":kind("population"),"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.population/v1"}},
            {"kind":kind("value_type"),"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.value-type/v1"}}
        ],
        "types":[
            {"identity":wide,"displayName":"Wide","kind":kind("value_type"),"scalar":"integer","roles":[],"origin":origin,
                "constraints":[constraint("min","0"),constraint("max","70000")],"extensions":[],"unknownPolicy":"reject"},
            {"identity":gadget,"displayName":"Gadget","kind":kind("object_type"),"roles":[],"origin":origin,
                "constraints":[],"extensions":[],"unknownPolicy":"reject","supertypes":[],"relationships":[],
                "fields":[field],"operations":[{"identity":format!("{gadget}/widen"),"name":"widen","params":[parameter],
                    "pre":[],"post":[],"origin":origin,"frame":{"modifies":[],"modifies_receiver":[format!("{gadget}/hit")],"creates":[],"deletes":[]}}]}
        ],
        "populations":[{"identity":population,"displayName":"gadgets","kind":kind("population"),
            "members":[gadget],"extent":"closed","origin":origin}]
    }).to_string().into_bytes()
}

#[test]
#[ignore = "requires qualified cvc5 and hard process-group memory enforcement"]
#[trace("TC-900", "FR-315-AC-71")]
fn codegen_smt_returns_a_real_large_parameter_transition_witness() {
    use filament_checked::model::capability::Capability;
    use filament_semantic_value::provenance::OccurrenceKey;
    use fsl_analyze::analyze::document::Negotiate;
    use fsl_analyze::analyze::{
        analyze, AnalyzeLimits, AnalyzeRequest, ClaimItem, DeadlineSupply, Engines, ItemForm,
        NegotiatedItem, SourceProvision, SubjectBinding, TemporalItem,
    };
    use fsl_eval::simulation::model::PopulationUniverse;
    use fsl_semantics::model::observation::{document_reference, DocumentProvision};
    use fsl_route::request::ExtentClassification;

    let source = r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
profile m = "filament.model.complete/v1";
profile ep = "filament.temporal.event-position.false-extension/v1";
model M = "ir1709/wide-transition";
post Widen using v on M::Gadget::widen { self.hit = (n = 70000) }
abstraction A using m {
    operation M::Gadget::widen to "Gadget::widen" receiver "self" (n to "n" means Int[0,70000]);
}
temporal Fault using ep over (g: M::Gadget) clock "model-steps" on origin {
    always[0,1] holds(not g.hit)
}
"#;
    let (package, models) = checked_solver_model(source, &ir1709_wide_transition_model());
    let [clause] = package.checked().temporal_clauses() else {
        panic!("the checked fixture has one temporal clause");
    };
    let claim = OccurrenceKey::new(clause.identity().clone(), clause.claim().clone());
    let snapshot = json!({
        "format":"filament.state.snapshot/v1",
        "identity":{"authority":"test","identity":"ir1709-wide-start"},
        "observation":"current","model":{"identity":"ir1709/wide-transition"},
        "anchor":{"kind":"initialization","name":"start"},
        "populations":[{"population":"ix://ir1709/wide-transition/gadgets","complete":true,
            "objects":[{"key":"g","type":"ix://ir1709/wide-transition/Gadget","fields":{"hit":{"boolean":false}}}]}]
    }).to_string().into_bytes();
    let initial = document_reference(&snapshot).expect("the initial snapshot has a reference");
    let snapshots = DocumentProvision::from([(initial.clone(), snapshot)]);
    let universe = PopulationUniverse {
        population: filament_checked::key::DeclarationKey {
            package: "ir1709/wide-transition".into(),
            node: "ix://ir1709/wide-transition/gadgets".into(),
        },
        keys: vec!["g".into()],
    };
    let cvc5 = std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN");
    let (descriptor, smt) = cg::smt::linked_smt_engine(cvc5.into(), None).unwrap();
    let mut engines = Engines::fsl().unwrap();
    engines.with(smt).unwrap();
    let mut registry = Registry::new();
    for registration in engines.registrations() {
        registry.register(registration.clone()).unwrap();
    }
    let (cancel, bounds, storage) = test_owners();
    let eval = eval_context(&bounds);
    let index = RequestIndex::new(0);
    let candidates = registry.candidates(Capability::TemporalSatisfaction, Some(descriptor.id()));
    let fsl_route::CandidateOutcome::Candidates(set) = &candidates else {
        panic!("the linked Codegen SMT provider is a candidate");
    };
    let mut item = ClaimItem::new(
        &package,
        index,
        claim,
        Capability::TemporalSatisfaction,
        ExtentClassification::Bounded,
        eval.bounds(),
        eval.builder(),
    )
    .expect("the one-step claim admits");
    item.backend = Some(descriptor.id().clone());
    item.candidates = set.candidates().to_vec();
    item.form = Some(ItemForm::Temporal(TemporalItem::default()));
    let (disposition, diagnostic) = temporal_negotiator(&descriptor)
        .negotiate(&item, &candidates, &bounds, &storage, &cancel)
        .expect("Codegen negotiates the selected SMT provider");
    let outcome = analyze(
        &package,
        &AnalyzeRequest {
            binding: SubjectBinding {
                packages: &models,
                snapshots: &snapshots,
                initial: vec![initial],
                universes: vec![universe],
                universe_selectors: Vec::new(),
            },
            provision: SourceProvision::single(
                package.checker_record().source(),
                source.as_bytes(),
            ),
            items: vec![NegotiatedItem {
                item,
                disposition,
                diagnostic,
            }],
            certification: Default::default(),
            invocation: None,
        },
        &engines,
        &AnalyzeLimits::published(DeadlineSupply::Unbounded),
        &cancel,
    )
    .expect("the Codegen SMT consumer runs the one-step temporal request")
    .into_value();
    let [record] = outcome.records.as_slice() else {
        panic!("the analysis returns one temporal item");
    };
    assert!(
        matches!(record.value(), fsl_replay::TerminalValue::Refuted),
        "the FSL checker must accept the wide model before witness replay: {:?}",
        record.value()
    );
    assert!(record.replay_result().is_some());
    let witness = outcome
        .counterexamples
        .iter()
        .find(|witness| witness.request_index == RequestIndex::new(0));
    let Some(witness) = witness else {
        panic!("FSL reproduces the refuted temporal item as a counterexample");
    };
    let fsl_analyze::analyze::Counterexample::Temporal { counterexample, .. } =
        &witness.counterexample
    else {
        panic!("the counterexample is a typed temporal model witness");
    };
    assert_eq!(counterexample.kind, fsl_replay::CounterexampleKind::Formula);
    assert_eq!(counterexample.initial_state, 0);
    assert_eq!(
        counterexample
            .over_binding
            .as_ref()
            .map(|instance| instance.key.as_str()),
        Some("g")
    );
    let [step] = counterexample.prefix.as_slice() else {
        panic!("the one-step transition witness contains exactly one transition");
    };
    let operation: serde_json::Value = serde_json::from_str(step.transition.operation())
        .expect("the operation identity is canonical JSON");
    assert_eq!(
        operation["node"]
            .as_str()
            .and_then(|node| node.rsplit('/').next()),
        Some("widen")
    );
    let receiver: serde_json::Value = serde_json::from_str(
        step.transition
            .receiver()
            .expect("the operation is applied to the bound receiver"),
    )
    .expect("the receiver identity is canonical JSON");
    assert_eq!(receiver["identity"], "g");
    assert_eq!(
        step.transition.arguments(),
        &[r#"{"type":"integer","value":"70000"}"#.to_owned()]
    );
}

#[test]
#[ignore = "requires qualified cvc5 and Z3 and hard process-group memory enforcement"]
#[trace("FR-058-AC-11", "FR-058-AC-12", "FSpec-FR-331-AC-104")]
fn linked_hyper_smt_checks_the_selected_product() {
    use filament_checked::model::capability::Capability;
    use fsl_analyze::analyze::{
        analyze_with_evidence, AnalyzeLimits, AnalyzeRequest, ClaimItem, DeadlineSupply, ItemForm,
        NegotiatedItem, SourceProvision, SubjectBinding, TemporalItem,
    };
    use fsl_foundation::evidence::EvidenceMode;
    use fsl_route::request::ExtentClassification;
    use fsl_route::routing::RouteDisposition;

    let source = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        profile h = \"filament.temporal.infinite-trace/v1\";\n\
        model M = \"qsl4148/model\";\n\
        hyper Joint using h over behaviours () forall trace a of M forall trace b of M { always holds(true) }\n";
    let (package, model_documents) = solver_model_package(source);
    let claim = package.checked().hyper_clauses()[0]
        .occurrence()
        .unwrap()
        .clone();
    let (snapshots, initial, universe) = single_cell_initial();
    let (cancel, bounds, _) = test_owners();
    let exec = eval_context(&bounds);
    let cvc5 = std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN");
    let z3 = std::env::var_os("FILAMENT_Z3_BIN").expect("set FILAMENT_Z3_BIN");
    let (descriptor, engine) = cg::smt::linked_smt_engine(cvc5.into(), Some(z3.into())).unwrap();
    let mut engines = Engines::fsl().unwrap();
    engines.with(engine).unwrap();
    let candidate = Candidate::new(descriptor.id().clone());
    let index = RequestIndex::new(3);
    let mut item = ClaimItem::new(
        &package,
        index,
        claim,
        Capability::TemporalSatisfaction,
        ExtentClassification::Unbounded {
            finite_bound_available: false,
        },
        exec.bounds(),
        exec.builder(),
    )
    .unwrap();
    item.backend = Some(descriptor.id().clone());
    item.candidates = vec![candidate.clone()];
    item.form = Some(ItemForm::Temporal(TemporalItem::default()));
    let result = analyze_with_evidence(
        &package,
        &AnalyzeRequest {
            binding: SubjectBinding {
                universe_selectors: Vec::new(),
                packages: &model_documents,
                snapshots: &snapshots,
                initial: vec![initial],
                universes: vec![universe],
            },
            provision: SourceProvision::single(
                package.checker_record().source(),
                source.as_bytes(),
            ),
            items: vec![NegotiatedItem {
                item,
                disposition: RouteDisposition::Supported(candidate),
                diagnostic: None,
            }],
            certification: Default::default(),
            invocation: None,
        },
        &engines,
        &AnalyzeLimits::published(DeadlineSupply::Unbounded),
        EvidenceMode::Checked,
        &cancel,
    )
    .unwrap()
    .into_value();
    assert_eq!(result.records[0].request_index(), index);
    assert!(
        matches!(
            result.records[0].value(),
            fsl_replay::TerminalValue::Proved { .. }
        ),
        "{:?}",
        result.records[0].value()
    );
    let tool = result.details[0]
        .accounting
        .as_ref()
        .unwrap()
        .cross_check_tool()
        .unwrap();
    assert_eq!((tool.name(), tool.version()), ("z3", "4.16.0"));
}

#[test]
#[ignore = "requires installed cvc5 and Z3 with host process-group memory enforcement"]
#[trace(
    "FR-058-AC-11",
    "FR-058-AC-12",
    "FSpec-FR-331-AC-104",
    "FSpec-FR-346-AC-3",
    "FR-621-AC-34"
)]
fn linked_smt_integer_set_universals_prove_and_replay_refutation() {
    use fsl_command::command::{self, AnalyzeReadLimits, CommandLimits, RunLimits};

    let directory = super::scratch_crate::TemporaryDirectory::new("codegen-set-universal");
    std::fs::write(
        directory.path.join("program.fsl"),
        r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
function Holding using v(s: Set<Integer>): Boolean pure { forall(x in s: x + 1 > x) }
function Violated using v(s: Set<Integer>): Boolean pure { forall(x in s: x > 0) }
"#,
    )
    .unwrap();
    let path = directory.path.join("analyze.json");
    std::fs::write(
        &path,
        json!({"format":"native-analyze/1", "request": {
            "program": {"source": {"file":"program.fsl", "authority":"qsl", "identity":"set-universal", "document":"SetUniversal", "formal_revision":1}},
            "evidence": "checked",
            "items": [
                {"claim":"Holding", "kind":"value-validity", "backend":"smt"},
                {"claim":"Violated", "kind":"value-validity", "backend":"smt"}
            ]
        }}).to_string(),
    ).unwrap();
    let cvc5 = std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN");
    let z3 = std::env::var_os("FILAMENT_Z3_BIN").expect("set FILAMENT_Z3_BIN");
    let (descriptor, engine) = cg::smt::linked_smt_engine(cvc5.into(), Some(z3.into())).unwrap();
    let mut negotiate = CodegenNegotiator {
        descriptor: codegen_descriptor(&descriptor),
        calls: AtomicUsize::new(0),
    };
    let limits = AnalyzeReadLimits {
        bytes: 16_777_216,
        items: 4,
        replay_cases: 1_000,
    };
    let (fresh, bytes) = command::with_analyze_execution(
        &path,
        RunLimits::default(),
        &CommandLimits::analyze(),
        &mut negotiate,
        vec![engine],
        &Default::default(),
        &Cancel::new(),
        |execution| {
            let (reader, compute) = execution.into_parts();
            let (fresh, facts) = compute.execute_with_facts().unwrap();
            assert_eq!(facts.origins, [Some(ProviderOrigin::Linked); 2]);
            assert!(matches!(
                facts.records[0].value(),
                fsl_replay::TerminalValue::Proved {
                    certification: fsl_replay::Certification::Uncertified,
                    ..
                }
            ));
            assert!(matches!(
                facts.records[1].value(),
                fsl_replay::TerminalValue::Refuted
            ));
            let document = fresh.value.as_value();
            for item in document["items"].as_array().unwrap() {
                assert_eq!(
                    item["accounting"]["tool"],
                    json!({"name":"cvc5","version":"1.4.2"})
                );
                assert_eq!(
                    item["accounting"]["cross_check_tool"],
                    json!({"name":"z3","version":"4.16.0"})
                );
            }
            let elements = document["items"][1]["counterexample"]["values"][0]["value"]["elements"]
                .as_array()
                .expect("the refutation carries a replayed singleton set");
            let [element] = elements.as_slice() else {
                panic!("expected a singleton: {document}")
            };
            let number = element["value"].as_str().expect("an exact integer");
            assert!(
                number == "0" || number.starts_with('-'),
                "the model must violate the selected predicate: {document}"
            );
            let bytes = reader.encode(&fresh, limits).unwrap();
            (fresh, bytes)
        },
    )
    .unwrap();

    let (_, unavailable) = cg::smt::linked_smt_engine(directory.path.join("absent"), None).unwrap();
    let replay = command::with_analyze_execution(
        &path,
        RunLimits::default(),
        &CommandLimits::analyze(),
        &mut negotiate,
        vec![unavailable],
        &Default::default(),
        &Cancel::new(),
        |execution| {
            let (reader, compute) = execution.into_parts();
            let persisted = reader
                .read(&bytes, limits)
                .expect("native replay validates the persisted singleton");
            compute.finish(&reader, persisted).unwrap()
        },
    )
    .unwrap();
    assert_eq!(replay.value.as_value(), fresh.value.as_value());
}

fn descriptor() -> BackendDescriptor {
    fsl_route::descriptor_from_manifest(
        Candidate::new(BackendId::new(BACKEND)),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
        [(Some("value-validity"), Some("bounded"))],
        ManifestMembers {
            domains: Some(&["integer"]),
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the Codegen backend descriptor is valid")
}

#[derive(Debug)]
struct CountingValueProvider(Arc<AtomicUsize>);

impl fsl_analyze::provider::ExternalProvider for CountingValueProvider {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        _cancel: &filament_exact::Cancel,
        _output_admission: &mut fsl_foundation::budget::OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(request
            .items()
            .iter()
            .map(|item| {
                fsl_analyze::provider::ProviderAnswer::new(
                    item.index(),
                    item.kind(),
                    fsl_analyze::provider::ProviderVerdict::Unknown,
                )
                .expect("an ordinary verdict answer is well formed")
            })
            .collect())
    }
}

fn external_provider_descriptor() -> BackendDescriptor {
    fsl_route::descriptor_from_manifest(
        Candidate::new(BackendId::new(BACKEND)),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
        [
            (Some("value-validity"), Some("bounded")),
            (Some("value-validity"), Some("unbounded")),
        ],
        ManifestMembers {
            domains: Some(&["integer"]),
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the native value provider descriptor is valid")
}

fn codegen_descriptor(descriptor: &BackendDescriptor) -> cg::NegotiationDescriptor {
    descriptor.clone().into()
}

#[trace("TC-1284", "FR-495-AC-7", "FSpec-TC-192")]
#[test]
fn codegen_requires_bound_settles_in_fsl_without_running_the_value_arm() {
    let package = package_with_integer_division();
    let descriptor = descriptor();
    let mut registry = Registry::new();
    registry
        .register(descriptor.clone())
        .expect("one registered Codegen backend");
    let requirements = fsl_route::request::items_from_requirements(
        package.checker_record().requirements(),
        &registry,
        None,
    );
    let division = requirements
        .iter()
        .find(|item| item.unbounded().len() == 2)
        .expect("the division request retains both unbounded Integer inputs");
    let fsl_route::CandidateOutcome::Candidates(candidates) = division.candidates() else {
        panic!("the bounded backend is a candidate for a finite-bound request");
    };
    let [candidate] = candidates.candidates() else {
        panic!("the fixture has exactly one candidate");
    };
    let request = cg::RequestItem {
        kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
        extent: Some(cg::ExtentClassification {
            extent: cg::Mode::Unbounded,
            finite_bound_available: true,
            domains: division
                .unbounded()
                .iter()
                .map(|(domain, kind)| cg::ExtentDomain {
                    domain: domain.clone(),
                    kind: *kind,
                })
                .collect(),
            bounds: Vec::new(),
        }),
        named_backend: None,
        candidates: cg::Candidates::Set(vec![cg::Candidate::new(candidate.id().clone())]),
        kani_input: None,
        requirements: cg::ItemRequirements::default(),
    };
    let disposition = negotiate_item(&[codegen_descriptor(&descriptor)], &request)
        .expect("the actual Codegen negotiator accepts the request");
    let fsl_disposition = match disposition {
        cg::SettlementDisposition::Supported { backend } => {
            fsl_route::routing::RouteDisposition::Supported(Candidate::new(BackendId::new(backend)))
        }
        cg::SettlementDisposition::RequiresBound { .. } => {
            fsl_route::routing::RouteDisposition::RequiresBound
        }
        cg::SettlementDisposition::Unsupported { .. } => {
            fsl_route::routing::RouteDisposition::Unsupported
        }
        cg::SettlementDisposition::InvalidRequest { .. } => {
            fsl_route::routing::RouteDisposition::InvalidRequest
        }
    };
    assert_eq!(
        fsl_disposition,
        fsl_route::routing::RouteDisposition::RequiresBound,
        "the actual Codegen disposition must be the FSL settlement input"
    );

    let (cancel, bounds, storage) = test_owners();
    let eval = eval_context(&bounds);
    let occurrence = division.occurrence().clone();
    let target = fsl_analyze::value_check::NativeValueTarget::new(
        ValueTarget::select(&package, "quotient", &occurrence, &bounds, &storage)
            .expect("the fixture has a selectable value target that would run if admitted"),
    );
    let item = value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
    )
    .disposed(fsl_disposition, None);
    let provider_calls = Arc::new(AtomicUsize::new(0));
    let mut engines = Engines::default();
    engines
        .with(
            fsl_analyze::analyze::Engine::external(
                external_provider_descriptor(),
                fsl_analyze::analyze::BackendTool::new("qsl-4148", "spy")
                    .expect("the backend tool identity is valid"),
                Box::new(CountingValueProvider(Arc::clone(&provider_calls))),
            )
            .expect("the FSL engine accepts the Codegen backend identity"),
        )
        .expect("the Codegen engine identity is unique");
    let records = analyze_items(
        &engines,
        vec![item],
        &cancel,
        &eval,
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut crate::test_output_owner(),
    )
    .expect("FSL accepts the request-owned analyze budget");
    let AnalysisSettlement::Disposed(settled) = &records[0].settlement else {
        panic!("requires-bound must stop before value evaluation");
    };
    assert_eq!(settled.kind, DispositionKind::RequiresBound);
    assert_eq!(
        provider_calls.load(Ordering::SeqCst),
        0,
        "FSL must not invoke the selected value provider for RequiresBound"
    );
    assert!(records[0].value_check.is_none());
}

#[trace("FR-620-AC-18", "FR-620-AC-19", "FR-621-AC-34")]
#[test]
fn codegen_selection_and_native_fsl_check_use_the_same_bounded_package_target() {
    let package = package_with_bounded_value();
    let descriptor = descriptor();
    let mut registry = Registry::new();
    registry
        .register(descriptor.clone())
        .expect("one registered Codegen backend");
    let requests = fsl_route::request::items_from_requirements(
        package.checker_record().requirements(),
        &registry,
        None,
    );
    let request = requests
        .iter()
        .find(|item| item.kind() == filament_checked::model::capability::Capability::ValueValidity)
        .expect("the checked package asks for value validity");
    let fsl_route::CandidateOutcome::Candidates(candidates) = request.candidates() else {
        panic!("the linked Codegen backend is a candidate");
    };
    let [candidate] = candidates.candidates() else {
        panic!("one candidate owns this request");
    };
    let disposition = negotiate_item(
        &[codegen_descriptor(&descriptor)],
        &cg::RequestItem {
            kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
            extent: Some(cg::ExtentClassification {
                extent: cg::Mode::Bounded,
                finite_bound_available: false,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: cg::Candidates::Set(vec![cg::Candidate::new(candidate.id().clone())]),
            kani_input: None,
            requirements: cg::ItemRequirements::default(),
        },
    )
    .expect("Codegen accepts the routed request");
    assert!(matches!(
        disposition,
        cg::SettlementDisposition::Supported { .. }
    ));

    let (_cancel, bounds, storage) = test_owners();
    let mut eval = eval_context(&bounds);
    let occurrence = request.occurrence().clone();
    let target = fsl_analyze::value_check::NativeValueTarget::new(
        ValueTarget::select(&package, "IsAtLeastOne", &occurrence, &bounds, &storage)
            .expect("the package selects the same value occurrence"),
    );
    let outcome = fsl_analyze::value_check::check_value(
        &ValueRequest {
            target,
            max_cases: None,
            reported: None,
        },
        std::num::NonZeroU64::new(8).expect("positive case bound"),
        &mut eval,
    )
    .expect("the native FSL value checker accepts its bounded input");
    assert!(matches!(
        outcome,
        fsl_analyze::value_check::ValueOutcome::Proved { cases: 4 }
    ));
}

#[derive(Debug)]
struct NativeValueProvider(Arc<AtomicUsize>);

impl fsl_analyze::provider::ExternalProvider for NativeValueProvider {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &filament_exact::Cancel,
        _output_admission: &mut fsl_foundation::budget::OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        self.0.fetch_add(1, Ordering::SeqCst);
        let (bounds, _storage) = bounds_storage(cancel);
        let mut eval = eval_context(&bounds);
        Ok(request
            .targets()
            .iter()
            .zip(request.items())
            .map(|(target, item)| {
                let fsl_analyze::provider::ProviderTarget::Value(target) = target else {
                    panic!("the source and package routes select one value target");
                };
                let verdict = match fsl_analyze::value_check::check_value_target(
                    target,
                    std::num::NonZeroU64::new(8).expect("positive case bound"),
                    &mut eval,
                )
                .expect("the native bounded checker completes")
                {
                    fsl_analyze::value_check::ValueOutcome::Proved { .. } => {
                        fsl_analyze::provider::ProviderVerdict::Proved
                    }
                    fsl_analyze::value_check::ValueOutcome::Refuted(found) => {
                        fsl_analyze::provider::ProviderVerdict::Refuted {
                            counterexample: found
                                .assignment()
                                .iter()
                                .map(|value| {
                                    value
                                        .checked_copy(&bounds)
                                        .expect("bounded fixture assignment copies")
                                })
                                .collect(),
                        }
                    }
                    other => panic!("unexpected bounded result: {other:?}"),
                };
                fsl_analyze::provider::ProviderAnswer::new(item.index(), item.kind(), verdict)
                    .expect("an ordinary verdict answer is well formed")
            })
            .collect())
    }
}

#[derive(Debug)]
struct CodegenNegotiator {
    descriptor: cg::NegotiationDescriptor,
    calls: AtomicUsize,
}

pub(super) fn temporal_negotiator(
    descriptor: &BackendDescriptor,
) -> impl fsl_analyze::analyze::document::Negotiate {
    CodegenNegotiator {
        descriptor: codegen_descriptor(descriptor),
        calls: AtomicUsize::new(0),
    }
}

impl fsl_analyze::analyze::document::Negotiate for CodegenNegotiator {
    fn negotiate(
        &mut self,
        item: &fsl_analyze::analyze::ClaimItem,
        candidates: &fsl_route::CandidateOutcome,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
        _cancel: &filament_exact::Cancel,
    ) -> Result<
        (
            fsl_route::routing::RouteDisposition,
            Option<DispositionDiagnostic>,
        ),
        filament_exact::Stop,
    > {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let candidates = match candidates {
            fsl_route::CandidateOutcome::Candidates(set) => cg::Candidates::Set(
                set.candidates()
                    .iter()
                    .map(|candidate| cg::Candidate::new(candidate.id().clone()))
                    .collect(),
            ),
            fsl_route::CandidateOutcome::UnknownBackend(backend) => {
                cg::Candidates::UnknownBackend(backend.to_string())
            }
        };
        let kind = match item.kind {
            filament_checked::model::capability::Capability::ValueValidity => {
                cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity)
            }
            filament_checked::model::capability::Capability::TemporalSatisfaction => {
                cg::RequestedKind::Known(cg::CapabilityKind::TemporalSatisfaction)
            }
            _ => panic!("the fixture requests value or temporal validity only"),
        };
        let extent = match item.extent {
            fsl_route::request::ExtentClassification::Bounded => cg::Mode::Bounded,
            fsl_route::request::ExtentClassification::Unbounded { .. } => cg::Mode::Unbounded,
        };
        let request = cg::RequestItem {
            kind,
            extent: Some(cg::ExtentClassification {
                extent,
                finite_bound_available: false,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: item
                .backend
                .as_ref()
                .map(|backend| backend.as_str().to_owned()),
            candidates,
            kani_input: None,
            requirements: cg::ItemRequirements::default(),
        };
        let mut context =
            cg::kani::generate::context::GenerationContext::new(bounds.clone(), storage.clone());
        let disposition = cg::negotiate_item(
            &mut context,
            std::slice::from_ref(&self.descriptor),
            &request,
        )
        .expect("the public Codegen negotiation API returns a disposition");
        let disposition = match disposition {
            cg::SettlementDisposition::Supported { backend } => {
                fsl_route::routing::RouteDisposition::Supported(fsl_route::Candidate::new(
                    fsl_foundation::BackendId::new(backend),
                ))
            }
            cg::SettlementDisposition::RequiresBound { .. } => {
                fsl_route::routing::RouteDisposition::RequiresBound
            }
            cg::SettlementDisposition::Unsupported { .. } => {
                fsl_route::routing::RouteDisposition::Unsupported
            }
            cg::SettlementDisposition::InvalidRequest { .. } => {
                fsl_route::routing::RouteDisposition::InvalidRequest
            }
        };
        Ok((disposition, None))
    }
}

#[trace(
    "FR-058-AC-9",
    "FR-058-AC-10",
    "FR-058-AC-11",
    "FSpec-FR-331-AC-104",
    "FSpec-FR-347-AC-3",
    "FSpec-FR-347-AC-5",
    "FSpec-FR-347-AC-6"
)]
#[test]
#[ignore = "requires installed cvc5 with Alethe support, Z3 and host process-group memory enforcement"]
fn authored_induction_uses_cvc5_and_core_readback_for_both_input_routes() {
    use cg::smt::scalar::{ScalarSmtProvider, ScalarSmtSolverSelection};
    use fsl_analyze::analyze::{AnalyzeRefusal, BackendTool};
    use fsl_analyze::provider::{ExternalProvider, ProviderAnswer, ProviderRequest};
    use fsl_command::command::{self, CommandLimits, RunLimits};
    use fsl_foundation::budget::OutputAdmissionFailure;
    use std::num::{NonZeroU64, NonZeroUsize};
    use std::time::Duration;

    const SMT_BACKEND: &str = "codegen-authored-induction";

    #[derive(Debug)]
    struct FillCallerStorage {
        inner: ScalarSmtProvider,
        caller_bound: Arc<std::sync::OnceLock<u64>>,
    }

    impl ExternalProvider for FillCallerStorage {
        fn settle(
            &self,
            request: &ProviderRequest<'_>,
            cancel: &Cancel,
            output: &mut OutputAdmission,
        ) -> Result<Vec<ProviderAnswer>, OutputAdmissionFailure> {
            let caller = request.exec().builder();
            self.caller_bound.set(caller.bound()).unwrap();
            let _occupied = caller.reserve(caller.bound() - caller.live()).unwrap();
            self.inner.settle(request, cancel, output)
        }
    }

    let executable = std::env::var_os("FILAMENT_CVC5_BIN")
        .expect("FILAMENT_CVC5_BIN must name the installed cvc5 executable");
    let z3 = cg::smt::z3::Z3SolverSelection {
        executable: std::env::var_os("FILAMENT_Z3_BIN")
            .expect("set FILAMENT_Z3_BIN")
            .into(),
        arguments: ["-in".into(), "-smt2".into()].into(),
    };
    let directory = super::scratch_crate::TemporaryDirectory::new("codegen-authored-induction");
    let write_json = |name: &str, value: serde_json::Value| {
        let path = directory.path.join(name);
        std::fs::write(&path, value.to_string()).expect("write request");
        path
    };
    std::fs::write(
        directory.path.join("program.fsl"),
        r#"language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
predicate Good using v(x: Integer): Boolean { x <= 0 or 1 <= x }
predicate Broken using v(x: Integer): Boolean { x <= 2 }
predicate Nonlinear using v(x: Integer): Boolean { x * x >= 0 }
predicate FlatRank using v(x: Integer): Boolean { x <= 0 or 1 <= x }
predicate Base using v(x: Integer): Boolean { x <= 0 }
predicate Step using v(x: Integer, y: Integer): Boolean { 0 <= x and y = x + 1 }
function Rank using v(x: Integer): Integer pure { if 0 <= x then x else 0 }
function MixedRank using v(x: Integer): Integer pure { if x <= 3 then x else 0 }
function ConstantRank using v(x: Integer): Integer pure { 0 }
induction GoodProof of Good { base Base; step Step; order Rank; }
induction BrokenProof of Broken { base Base; step Step; order MixedRank; }
induction NonlinearProof of Nonlinear { base Base; step Step; order Rank; }
induction FlatRankProof of FlatRank { base Base; step Step; order ConstantRank; }
"#,
    )
    .expect("write authored induction source");
    let program = json!({
        "source": {"file":"program.fsl", "authority":"qsl", "identity":"qsl4480",
                   "document":"IntegerInduction", "formal_revision":1}
    });
    let compile = write_json(
        "compile.json",
        json!({
            "format":"native-compile/1", "request":{
                "program":program, "models":[],
                "output":{"package":"package.json"},
                "handoff":{"directory":"handoff","package_name":"integer-induction",
                           "native_join":{"storage":16777216}}
            }
        }),
    );
    command::compile(&command::CompileRequest::new(&compile))
        .expect("compile checked induction declarations");

    let descriptor = BackendDescriptor::new(
        Candidate::new(BackendId::new(SMT_BACKEND)),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
        [(
            filament_checked::model::capability::Capability::ValueValidity,
            fsl_route::Mode::Unbounded,
        )],
        None,
        None,
    )
    .expect("the solver descriptor is valid")
    .with_obligation_forms([fsl_route::ObligationForm::Induction]);
    let mut negotiate = CodegenNegotiator {
        descriptor: codegen_descriptor(&descriptor),
        calls: AtomicUsize::new(0),
    };
    let cancel = Cancel::new();
    let solver = |executable, input_bytes| {
        ScalarSmtProvider::new(
            ScalarSmtSolverSelection {
                executable,
                arguments: Vec::new(),
            },
            Some(z3.clone()),
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(input_bytes).unwrap(),
                output_bytes: NonZeroUsize::new(1 << 20).unwrap(),
                wall_clock: Duration::from_secs(60),
                memory_bytes: NonZeroU64::new(16_000_000_000),
            },
            fsl_eval::smt::SmtEncodingLimits::default(),
        )
    };
    let provider = |inner: Box<dyn ExternalProvider>| {
        fsl_analyze::analyze::Engine::external(
            descriptor.clone(),
            BackendTool::new("cvc5", "1.4.2").unwrap(),
            inner,
        )
        .expect("register the linked induction provider")
    };
    for (name, subject) in [
        ("source-prove.json", json!({"program":program})),
        (
            "compiled-prove.json",
            json!({"package":{"directory":"handoff"}}),
        ),
    ] {
        let mut request = subject;
        request["evidence"] = json!("checked");
        request["items"] = json!([
            {"claim":"Good","kind":"value-validity","backend":SMT_BACKEND},
            {"claim":"Nonlinear","kind":"value-validity","backend":SMT_BACKEND},
            {"claim":"Broken","kind":"value-validity","backend":SMT_BACKEND},
            {"claim":"FlatRank","kind":"value-validity","backend":SMT_BACKEND}
        ]);
        let path = write_json(name, json!({"format":"native-prove/1","request":request}));
        let result = command::prove_with_providers_and_limits(
            &path,
            RunLimits::default(),
            &CommandLimits::prove(),
            &mut negotiate,
            vec![provider(Box::new(solver(
                executable.clone().into(),
                1 << 20,
            )))],
            &fsl_analyze::provider::ProviderOptions::default(),
            &cancel,
        )
        .expect("prove and read back the strict public result");
        let document = result.outcome.as_json();
        let items = document["items"].as_array().expect("ordered results");
        assert_eq!(items[0]["record"]["backend"], SMT_BACKEND, "{document}");
        assert_eq!(items[0]["record"]["result"], "proved", "{document}");
        assert_eq!(
            items[0]["accounting"]["cross_check_tool"],
            json!({"name":"z3","version":"4.16.0"}),
            "{document}"
        );
        assert_eq!(
            items[0]["record"]["certification"], "certified",
            "{document}"
        );
        assert_eq!(items[0]["certificate"]["accepted"], true, "{document}");
        assert_eq!(
            items[0]["certificate"]["document"]["format"], "authored-induction-smt/1",
            "{document}"
        );
        assert_eq!(items[1]["claim_name"], "Nonlinear", "{document}");
        assert_eq!(items[1]["record"]["result"], "unsupported", "{document}");
        assert!(
            items[1]["accounting"].get("cross_check_tool").is_none(),
            "{document}"
        );
        assert_eq!(
            items[1]["record"]["diagnostic"]["detail"]["form"], "induction-expression",
            "{document}"
        );
        assert_eq!(items[2]["record"]["backend"], SMT_BACKEND, "{document}");
        assert_eq!(items[2]["record"]["result"], "refuted", "{document}");
        assert_eq!(items[2]["replay"]["reproduced"], true, "{document}");
        let values = items[2]["counterexample"]["values"]
            .as_array()
            .expect("refutation has replayed step parameters");
        assert_eq!(values.len(), 2, "{document}");
        assert_eq!(values[0]["value"]["value"], "2", "{document}");
        assert_eq!(values[1]["value"]["value"], "3", "{document}");
        assert_eq!(items[3]["claim_name"], "FlatRank", "{document}");
        assert_eq!(items[3]["record"]["backend"], SMT_BACKEND, "{document}");
        assert_eq!(items[3]["record"]["result"], "inconclusive", "{document}");
        assert!(items[3].get("counterexample").is_none(), "{document}");
        assert!(items[3].get("certificate").is_none(), "{document}");

        let limited = command::prove_with_providers_and_limits(
            &path,
            RunLimits::default(),
            &CommandLimits::prove(),
            &mut negotiate,
            vec![provider(Box::new(solver(
                directory.path.join("missing-cvc5"),
                1,
            )))],
            &fsl_analyze::provider::ProviderOptions::default(),
            &cancel,
        )
        .expect("read back input refusal before lookup or spawn")
        .outcome
        .as_json();
        let stopped = &limited["items"][0];
        assert_eq!(stopped["record"]["result"], "incomplete", "{limited}");
        assert_eq!(
            stopped["record"]["cause"]["kind"], "limit-reached",
            "{limited}"
        );
        assert!(stopped.get("certificate").is_none(), "{limited}");

        if name == "source-prove.json" {
            let caller_bound = Arc::new(std::sync::OnceLock::new());
            let refused = command::prove_with_providers_and_limits(
                &path,
                RunLimits::default(),
                &CommandLimits::prove(),
                &mut negotiate,
                vec![provider(Box::new(FillCallerStorage {
                    inner: solver(directory.path.join("missing-cvc5"), 1 << 20),
                    caller_bound: Arc::clone(&caller_bound),
                }))],
                &fsl_analyze::provider::ProviderOptions::default(),
                &cancel,
            )
            .expect_err("live caller-owned storage is exhausted before solver lookup");
            let command::RunCause::AnalyzeRefused(refusal) = refused.cause else {
                panic!("expected the original caller stop, got {refused:?}");
            };
            let bound = *caller_bound
                .get()
                .expect("entered the provider with a live ledger");
            assert!(
                matches!(*refusal, AnalyzeRefusal::ValueKernelStop(
                    filament_exact::Stop::Physical(filament_exact::PhysicalStop::WorkspaceLimit { bound: actual, .. })
                ) if actual == bound),
                "{refusal:?}"
            );
        }

        for item in request["items"]
            .as_array_mut()
            .expect("ordered request items")
        {
            item.as_object_mut()
                .expect("request item")
                .remove("backend");
        }
        let absent_path = write_json(
            "provider-absent.json",
            json!({"format":"native-prove/1","request":request}),
        );
        let absent = command::prove_with_providers_and_limits(
            &absent_path,
            RunLimits::default(),
            &CommandLimits::prove(),
            &mut negotiate,
            vec![],
            &fsl_analyze::provider::ProviderOptions::default(),
            &cancel,
        )
        .expect("read back when the requested provider is absent")
        .outcome
        .as_json();
        for item in absent["items"].as_array().expect("ordered results") {
            assert_eq!(item["record"]["result"], "unsupported", "{absent}");
        }
    }
}

#[trace("FR-620-AC-18", "FR-620-AC-20", "FR-621-AC-34", "FR-621-AC-36")]
#[test]
fn codegen_negotiation_and_native_provider_preserve_source_and_package_hits() {
    let workspace = std::env::temp_dir().join(format!("qsl-4148-{}", std::process::id()));
    std::fs::create_dir_all(&workspace).expect("the fixture directory is created");
    let source = "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function IsAtLeastOne using v(n: Int[0, 1]): Boolean pure { n >= 1 }\n";
    std::fs::write(workspace.join("program.fsl"), source).expect("the source is written");
    let source_request = json!({
        "format": "native-analyze/1",
        "request": {
            "program": {"source": {"file": "program.fsl", "authority": "qsl", "identity": "qsl4148", "document": "BoundedValue", "formal_revision": 1}},
            "items": [{"claim": "IsAtLeastOne", "kind": "value-validity", "backend": BACKEND}]
        }
    });
    let source_path = workspace.join("source-analyze.json");
    std::fs::write(&source_path, source_request.to_string())
        .expect("the source request is written");

    let compile_request = json!({
        "format": "native-compile/1",
        "request": {
            "program": {"source": {"file": "program.fsl", "authority": "qsl", "identity": "qsl4148", "document": "BoundedValue", "formal_revision": 1}},
            "models": [],
            "handoff": {"directory": "handoff", "package_name": "qsl4148", "native_join": {"storage": 1048576}}
        }
    });
    let compile_path = workspace.join("compile.json");
    std::fs::write(&compile_path, compile_request.to_string())
        .expect("the compile request is written");
    fsl_command::command::compile(&fsl_command::command::CompileRequest::new(&compile_path))
        .expect("the package form compiles");
    let package_path = workspace.join("package-analyze.json");
    let package_request = json!({
        "format": "native-analyze/1",
        "request": {
            "package": {"directory": "handoff"},
            "items": [{"claim": "IsAtLeastOne", "kind": "value-validity", "backend": BACKEND}]
        }
    });
    std::fs::write(&package_path, package_request.to_string())
        .expect("the package request is written");

    let descriptor = external_provider_descriptor();
    let mut codegen = CodegenNegotiator {
        descriptor: codegen_descriptor(&descriptor),
        calls: AtomicUsize::new(0),
    };
    let read_limits = fsl_command::command::AnalyzeReadLimits {
        bytes: 16_777_216,
        items: 4,
        replay_cases: 1000,
    };
    for path in [source_path, package_path] {
        let provider_calls = Arc::new(AtomicUsize::new(0));
        let provider = || {
            fsl_analyze::analyze::Engine::external(
                descriptor.clone(),
                fsl_analyze::analyze::BackendTool::new("codegen-native-test", "1")
                    .expect("the tool identity is valid"),
                Box::new(NativeValueProvider(Arc::clone(&provider_calls))),
            )
            .expect("the bounded/unbounded provider registers")
        };
        let (fresh, bytes) = fsl_command::command::with_analyze_execution(
            &path,
            fsl_command::command::RunLimits::default(),
            &fsl_command::command::CommandLimits::analyze(),
            &mut codegen,
            vec![provider()],
            &fsl_analyze::provider::ProviderOptions::default(),
            &filament_exact::Cancel::new(),
            |execution| {
                let (reader, compute) = execution.into_parts();
                let (fresh, facts) = compute
                    .execute_with_facts()
                    .expect("the native provider settles the item");
                assert_eq!(facts.origins, [Some(fsl_route::ProviderOrigin::Linked)]);
                assert!(matches!(
                    facts.records[0].value(),
                    fsl_replay::TerminalValue::Refuted
                ));
                let bytes = reader
                    .encode(&fresh, read_limits)
                    .expect("the authoritative writer encodes the typed result");
                (fresh, bytes)
            },
        )
        .expect("the FSL source or package route admits and runs");
        assert_eq!(provider_calls.load(Ordering::SeqCst), 1);
        let hit = fsl_command::command::with_analyze_execution(
            &path,
            fsl_command::command::RunLimits::default(),
            &fsl_command::command::CommandLimits::analyze(),
            &mut codegen,
            vec![provider()],
            &fsl_analyze::provider::ProviderOptions::default(),
            &filament_exact::Cancel::new(),
            |execution| {
                let (reader, compute) = execution.into_parts();
                let value = reader
                    .read(&bytes, read_limits)
                    .expect("the context-bound reader admits this typed hit");
                compute
                    .finish(&reader, value)
                    .expect("the original source/package owner finishes the hit")
            },
        )
        .expect("the source or package hit is admitted and finished");
        assert_eq!(
            provider_calls.load(Ordering::SeqCst),
            1,
            "a typed hit does not re-run the native provider"
        );
        assert_eq!(hit.value.as_value(), fresh.value.as_value());
        assert_eq!(hit.exit_code, fresh.exit_code);
    }
    assert_eq!(codegen.calls.load(Ordering::SeqCst), 4);
    std::fs::remove_dir_all(workspace).expect("the fixture directory is removed");
}
