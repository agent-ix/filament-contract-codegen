// SPDX-License-Identifier: AGPL-3.0-or-later
//! Authentic FSL emission, public IR admission, then the constrained family.

use filament_contract_codegen::*;
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, CheckedTerm, StateClauseKind,
};
use fsl_replay::{
    call_site, CallSiteInputs, ClauseName, DependencyInput, Identifier, SnapshotValue,
    SourceIdentity,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, num::NonZeroU64, time::Duration};

#[path = "../../state_frame_support/export_link.rs"]
pub(super) mod export_link;

pub(super) const MODEL: &str = "cg/constrained";
pub(super) const OBJECT: &str = "ix://cg/constrained/Node";
pub(super) const SMALL: &str = "ix://cg/constrained/Small";
pub(super) fn origin() -> Value {
    json!({"generated":{"generatorIdentity":"ix://cg/constrained/spec","generatorVersion":"1.0.0","inputIdentities":["ix://cg/constrained/spec"]}})
}
pub(super) fn document() -> Value {
    let slot = |owner: &str, name: &str, ty: &str| json!({"identity":format!("{owner}/{name}"),"name":name,"typeRef":ty,"presence":"required","nullable":false,"defaultKind":"none","origin":origin(),"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
    let op = |name: &str, parameter: &str, ty: &str, result: bool| {
        let owner = format!("{OBJECT}/{name}");
        let mut value = json!({"identity":owner,"name":name,"params":[slot(&owner,parameter,ty)],"pre":[],"post":[],"origin":origin(),"frame":{"modifies":[format!("{OBJECT}/n"),format!("{OBJECT}/flag"),format!("{OBJECT}/aux")],"creates":[],"deletes":[]}});
        if result {
            value["returns"] = json!({"typeRef":"ix://filament/native/Boolean","nullable":false,"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
        }
        value
    };
    json!({"contractVersion":"2.0.0","canonicalization":{"algorithm":"rfc8785-v1"},"source":{"identity":"ix://cg/constrained/spec","version":"1.0.0","dialect":"spec-bundle"},"package":{"identity":MODEL,"version":"1.0.0","mappingVersions":[],"profileVersions":[]},"constructs":[
        {"kind":{"module":MODEL,"name":"entity"},"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.object-type/v1"}},
        {"kind":{"module":MODEL,"name":"population"},"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.population/v1"}},
        {"kind":{"module":MODEL,"name":"value_type"},"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.value-type/v1"}}
    ],"occurrences":[],"extensions":[],"types":[
        {"identity":SMALL,"displayName":"Small","kind":{"module":MODEL,"name":"value_type"},"roles":[],"origin":origin(),"extensions":[],"unknownPolicy":"reject","scalar":"integer","constraints":[
            {"identity":format!("{SMALL}/min"),"keyword":"min","operands":{"value":"0"},"appliesTo":"ix://filament/native/Integer","diagnosticCode":"small.minimum","origin":origin()},
            {"identity":format!("{SMALL}/max"),"keyword":"max","operands":{"value":"3"},"appliesTo":"ix://filament/native/Integer","diagnosticCode":"small.maximum","origin":origin()}]},
        {"identity":OBJECT,"displayName":"Node","kind":{"module":MODEL,"name":"entity"},"roles":[],"origin":origin(),"constraints":[],"extensions":[],"unknownPolicy":"reject","supertypes":[],"fields":[slot(OBJECT,"n",SMALL),slot(OBJECT,"flag","ix://filament/native/Boolean"),slot(OBJECT,"aux",SMALL)],"operations":[op("nudge","delta",SMALL,false),op("idle","enabled","ix://filament/native/Boolean",true)]}
    ],"populations":[{"identity":format!("ix://{MODEL}/nodes"),"displayName":"nodes","kind":{"module":MODEL,"name":"population"},"members":[OBJECT],"extent":"closed","origin":origin()}]})
}

pub(super) const POSITIVE: &str = "ix://cg/constrained/Positive";

/// The document with `aux` typed `Int[1, 3]`, so FSL proves `aux` nonzero and accepts it as a
/// divisor. A zero `aux` is outside that type, so it is not a state of this document: the owner
/// evaluator refuses it as an invalid runtime input and `emit_method` refuses it as an invalid
/// initial state (`InitialState`). Use [`initial_positive_aux`] for a valid initial state.
pub(super) fn nonzero_aux_document() -> Value {
    let mut doc = document();
    let mut positive = doc["types"][0].clone();
    positive["identity"] = json!(POSITIVE);
    positive["displayName"] = json!("Positive");
    positive["constraints"][0]["identity"] = json!(format!("{POSITIVE}/min"));
    positive["constraints"][0]["operands"]["value"] = json!("1");
    positive["constraints"][1]["identity"] = json!(format!("{POSITIVE}/max"));
    doc["types"][1]["fields"][2]["typeRef"] = json!(POSITIVE);
    doc["types"].as_array_mut().unwrap().push(positive);
    doc
}

pub(super) struct Fixture {
    pub(super) source: String,
    pub(super) document: Vec<u8>,
    pub(super) name: String,
    pub(super) package: CheckedPackageV2,
    pub(super) context: CheckedNodeId,
    pub(super) safety: CheckedNodeId,
    pub(super) constraints: Vec<CheckedNodeId>,
    links: std::cell::OnceCell<Vec<OwnedRuleFunctionLink>>,
}
fn clause_source(safety: &str, constraints: &[&str]) -> String {
    let mut source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.model.complete/v1\";\nmodel M = \"{MODEL}\";\ninvariant Safe using v on M::Node at current {{ {safety} }}\n"
    );
    for (index, body) in constraints.iter().enumerate() {
        source.push_str(&format!(
            "constraint Limit{index} using v on M::Node at current {{ {body} }}\n"
        ));
    }
    source
}
pub(super) fn fixture(doc: &Value, name: &str, safety: &str, constraints: &[&str]) -> Fixture {
    let bytes = filament_canonical::to_vec(doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    fixture_source(bytes, name, clause_source(safety, constraints))
}
/// The typed refusal FSL gives when it compiles the same clause source. Only the lib test uses it.
#[allow(dead_code)]
pub(super) fn compile_refusal(
    doc: &Value,
    name: &str,
    safety: &str,
    constraints: &[&str],
) -> Box<fsl_replay::CallSiteRefusal> {
    let bytes = filament_canonical::to_vec(doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    let source = clause_source(safety, constraints);
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let packages = fsl_model_intake::package_input([bytes.as_slice()], &bounds, &storage)
        .expect("the constrained domain is a valid package input");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let identifier = Identifier::construct("Safe".to_owned(), &bounds, &storage)
        .expect("the clause identifier is valid");
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.constrained.compile"),
    );
    call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", format!("{name}.native")),
        fsl_replay::CallSiteUnit::new(name.to_owned(), "constrained.native", source.as_bytes()),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        &ClauseName(identifier),
        &exec,
    )
    .expect_err("FSL refuses the clause source")
}
pub(super) fn fixture_source(bytes: Vec<u8>, name: &str, source: String) -> Fixture {
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let packages = fsl_model_intake::package_input([bytes.as_slice()], &bounds, &storage)
        .expect("the constrained domain is a valid package input");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let identifier = Identifier::construct("Safe".to_owned(), &bounds, &storage)
        .expect("the clause identifier is valid");
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.constrained.fixture"),
    );
    let site = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", format!("{name}.native")),
        fsl_replay::CallSiteUnit::new(name.to_owned(), "constrained.native", source.as_bytes()),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        &ClauseName(identifier),
        &exec,
    )
    .expect("authentic FSL clause emission");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    evidence
        .insert_domain_package_document(MODEL, bytes.clone())
        .unwrap();
    let package = match CheckedPackageV2::read(
        &site.package,
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("public IR admission: {other:?}"),
    };
    let context = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.semantic_form.as_ref() == "object_type")
        .unwrap()
        .node_id
        .clone();
    let clauses = |kind| {
        package.resolved_graph().nodes.iter().filter(|node|matches!(package.term(&node.node_id),Some(CheckedTerm::Application{operation,..}) if operation.state_clause_kind().ok().flatten()==Some(kind))).map(|node|node.node_id.clone()).collect::<Vec<_>>()
    };
    let safety = clauses(StateClauseKind::Invariant)
        .into_iter()
        .next()
        .unwrap();
    let constraints = clauses(StateClauseKind::Constraint);
    Fixture {
        source,
        document: bytes,
        name: name.to_owned(),
        package,
        context,
        safety,
        constraints,
        links: std::cell::OnceCell::new(),
    }
}
pub(super) fn initial(n: i64) -> BTreeMap<String, SnapshotValue> {
    BTreeMap::from([
        ("n".into(), SnapshotValue::integer(n.to_string())),
        ("flag".into(), SnapshotValue::boolean(false)),
        ("aux".into(), SnapshotValue::integer("0")),
    ])
}
/// An initial state whose `aux` lies inside the `Positive` type of [`nonzero_aux_document`].
pub(super) fn initial_positive_aux(n: i64) -> BTreeMap<String, SnapshotValue> {
    let mut state = initial(n);
    state.insert("aux".into(), SnapshotValue::integer("1"));
    state
}
pub(super) fn bindings(f: &Fixture) -> Vec<ConstrainedOperationBinding<'_>> {
    let links = f.links.get_or_init(|| {
        let document: Value = serde_json::from_slice(&f.document).expect("fixture model JSON");
        let field_type = |name: &str| {
            document["types"]
                .as_array()
                .expect("fixture types")
                .iter()
                .find(|ty| ty["identity"] == OBJECT)
                .and_then(|ty| ty["fields"].as_array())
                .and_then(|fields| fields.iter().find(|field| field["name"] == name))
                .and_then(|field| field["typeRef"].as_str())
                .expect("fixture field type")
        };
        let parameter_type = |operation: &str, name: &str| {
            document["types"]
                .as_array()
                .expect("fixture types")
                .iter()
                .find(|ty| ty["identity"] == OBJECT)
                .and_then(|ty| ty["operations"].as_array())
                .and_then(|operations| operations.iter().find(|op| op["name"] == operation))
                .and_then(|op| op["params"].as_array())
                .and_then(|params| params.iter().find(|param| param["name"] == name))
                .and_then(|param| param["typeRef"].as_str())
                .expect("fixture operation parameter type")
        };
        // The ` means` clause of a slot. A native Integer slot has no finite view, so it is
        // linked without one and the method emitter refuses its domain.
        let view = |type_ref: &str| match type_ref {
            SMALL => " means Int[0, 3]",
            POSITIVE => " means Int[1, 3]",
            "ix://filament/native/Boolean" => " means Boolean",
            "ix://filament/native/Integer" => "",
            _ => panic!("fixture model type has no authored FSL view: {type_ref}"),
        };
        let n_view = view(field_type("n"));
        let flag_view = view(field_type("flag"));
        let aux_view = view(field_type("aux"));
        let enabled_view = view(parameter_type("idle", "enabled"));
        let delta_view = view(parameter_type("nudge", "delta"));
        let source = format!(
            r#"{}
post LinkedIdle using v on M::Node::idle {{ self.n >= 0 }}
post LinkedNudge using v on M::Node::nudge {{ self.n >= 0 }}
abstraction LinkedOperations using v {{
    type M::Node to "subject::Node" {{ n to "n"{n_view}; flag to "flag"{flag_view}; aux to "aux"{aux_view}; }};
    population M::nodes to "nodes";
    operation M::Node::idle to "subject::Node::idle" receiver "self" (enabled to "enabled"{enabled_view});
    operation M::Node::nudge to "subject::Node::nudge" receiver "self" (delta to "delta"{delta_view});
}}
"#,
            f.source
        );
        let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let user_crate = repository.join("tests/it/constrained_method/user_crate");
        let user_crate = if user_crate.is_dir() {
            user_crate
        } else {
            repository.join("../../tests/it/constrained_method/user_crate")
        };
        export_link::export_from_source(
            SourceIdentity::new("agent-ix", format!("{}.native", f.name)),
            &f.name,
            &source,
            &f.document,
            &["LinkedIdle", "LinkedNudge"],
            &user_crate,
        )
    });
    vec![
        ConstrainedOperationBinding {
            declaring_node: &f.context,
            name: "idle",
            link: links[0].as_link(),
        },
        ConstrainedOperationBinding {
            declaring_node: &f.context,
            name: "nudge",
            link: links[1].as_link(),
        },
    ]
}
pub(super) fn request<'a>(
    f: &'a Fixture,
    initial: &'a BTreeMap<String, SnapshotValue>,
    bindings: &'a [ConstrainedOperationBinding<'a>],
) -> ConstrainedMethodRequest<'a> {
    ConstrainedMethodRequest {
        safety: ConstrainedClauseSelection {
            package: &f.package,
            clause: &f.safety,
        },
        constraint: Some(ConstrainedClauseSelection {
            package: &f.package,
            clause: &f.constraints[0],
        }),
        context: &f.context,
        initial,
        operations: bindings,
        maximum_steps: 3,
        evaluator_limits: filament_exact::ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        },
    }
}

pub(super) fn proof_ceilings() -> ProofCeilings {
    ProofCeilings {
        memory_bytes: NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
        wall_clock: Duration::from_secs(120),
    }
}
pub(super) fn emit_method(
    request: &ConstrainedMethodRequest<'_>,
) -> Result<KaniConstrainedMethodHarness, ConstrainedMethodRefusal> {
    emit_method_with_unwind(request, 8)
}
pub(super) fn emit_method_with_unwind(
    request: &ConstrainedMethodRequest<'_>,
    unwind: u32,
) -> Result<KaniConstrainedMethodHarness, ConstrainedMethodRefusal> {
    emit_method_with_policy(
        request,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
    )
}
pub(super) fn emit_method_with_policy(
    request: &ConstrainedMethodRequest<'_>,
    unwind: filament_contract_codegen::kani::abi::KaniUnwind,
) -> Result<KaniConstrainedMethodHarness, ConstrainedMethodRefusal> {
    let item = ObligationItem::ConstrainedMethod { request };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: proof_ceilings(),
            unwind,
            items: &[item],
        },
    )
    .unwrap();
    match outcome {
        KaniObligationOutcome::Emitted {
            mut constrained_harnesses,
            records,
            ..
        } => {
            if let Some(harness) = constrained_harnesses.pop() {
                assert!(constrained_harnesses.is_empty());
                Ok(harness)
            } else {
                match records.into_iter().next().expect("one record").disposition {
                    ObligationDisposition::Unsupported {
                        reason: UnsupportedObligation::ConstrainedMethod { reason },
                    } => Err(reason),
                    other => panic!("exact method refusal: {other:?}"),
                }
            }
        }
        KaniObligationOutcome::Rejected { records } => {
            match records.into_iter().next().expect("one record").disposition {
                ObligationDisposition::InvalidRequest {
                    reason: InvalidObligationItem::ConstrainedMethod { reason },
                } => Err(reason),
                other => panic!("exact method selection refusal: {other:?}"),
            }
        }
    }
}

pub(super) fn owner_evaluation(
    f: &Fixture,
    clause: &str,
    n: i64,
    flag: bool,
    aux: i64,
    accounting: filament_exact::ValueLimits,
) -> fsl_replay::ClauseEvaluation {
    let population = format!("ix://{MODEL}/nodes");
    let fields = BTreeMap::from([
        (
            "n",
            SnapshotValue::integer(n.to_string()).to_json().unwrap(),
        ),
        ("flag", SnapshotValue::boolean(flag).to_json().unwrap()),
        (
            "aux",
            SnapshotValue::integer(aux.to_string()).to_json().unwrap(),
        ),
    ]);
    let snapshot = json!({
        "format":"filament.state.snapshot/v1",
        "identity":{"authority":"agent-ix","identity":"constrained-current"},
        "observation":"current","model":{"identity":MODEL},
        "anchor":{"kind":"handler","name":"control"},
        "populations":[{"population":population,"complete":true,"objects":[{"key":"self","type":OBJECT,"fields":fields}]}]
    });
    let cancel = filament_exact::Cancel::new();
    let bounds = filament_exact::Bounds::new(accounting, cancel.clone());
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    fsl_replay::evaluate_clause(fsl_replay::ClauseEvaluationRequest {
        source: SourceIdentity::new("agent-ix", format!("{}.native", f.name)),
        package_name: f.name.clone(),
        path: "constrained.native".into(),
        bytes: f.source.as_bytes().to_vec(),
        packages: fsl_model_intake::package_input([f.document.as_slice()], &bounds, &storage)
            .expect("the constrained domain is a valid package input"),
        dependencies: DependencyInput::default(),
        clause: clause.into(),
        observation: fsl_replay::ClauseObservation::Current {
            snapshot: serde_json::to_vec(&snapshot).unwrap(),
            anchor: fsl_replay::SelectedAnchor {
                kind: fsl_replay::AnchorKind::Handler,
                name: "control".into(),
            },
            self_object: Some(fsl_replay::SelectedObject {
                population: fsl_semantics::model::key::PopulationKey::decode(population),
                key: "self".into(),
            }),
        },
        limits: fsl_replay::SpineLimits::default(),
        cancel,
        observation_limits: fsl_replay::ObservationLimits::default(),
        accounting,
    })
}
