//! Source-backed symbolic collection and graph obligation fixtures.
//!
//! FSL emits every admitted package through its public `call_site` facade from
//! native source and a test-authored domain model document. No Contract IR
//! package wire is constructed in this module.

use crate::scratch_crate::{runtime_dependency, write_manifest, TemporaryDirectory};
use filament_contract_codegen::{
    classify_kani_run, execute_kani_obligation, negotiate_kani_obligations, run_terminal_value,
    select_counterexample, settle_v2_collection_precondition_falsification,
    CollectionElementIdentity, CollectionKindIdentity, CollectionPredicateIdentity,
    InvalidObligationItem, KaniCollectionObligationHarness, KaniExecutableHarness,
    KaniExecutionRequest, KaniInstallation, KaniObligationOutcome, KaniObligationRequest,
    KaniRunOutcome, KaniV2ClauseObligationHarness, ObligationDisposition, ObligationItem,
    ProofCeilings, ProofDependencyKind, ProofDependencyRequest, ProofDependencyState,
    ProofReadiness, UnsupportedObligation,
};
use filament_contract_model::{
    CheckedMemberType, CheckedModelObjectFields, CheckedNodeId, CheckedNodePathSegment,
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    CheckedSemanticNodeV2, CheckedTerm,
};
use filament_exact::CollectionKind;
use filament_semantic_value::catalog::Category;
use fsl_package::ObligationIdentity;
use fsl_replay::{
    call_site, evaluate_clause, object_reference_witness, replay, write_object_environment,
    CallSiteInputs, ClauseEvaluation, ClauseEvaluationRequest, ClauseName, ClauseObservation,
    ClauseRefusal, DeclarationKey, DependencyInput, DomainPackageRef, EnvironmentLabels,
    EnvironmentModel, EnvironmentObject, EnvironmentPopulation, EvaluatedValue, Identifier,
    ModelNormalizationLimits, ObservationLimits, QualifiedName, ReplayLimits, ReplayRequestWire,
    ReplayResult, ReplaySource, RequestTargetWire, SelectedObject, SnapshotValue, SourceIdentity,
    SpineLimits, StateEnvironment, WitnessValue,
};
use ix_trace_rs::trace;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap, env, fs, path::PathBuf, process::Command, sync::Arc, time::Duration,
};

const NODE_ID: &str = "ix://ir268.test/domain/Node";
const SMALL_ID: &str = "ix://ir268.test/domain/SmallInt";
const POPULATION_ID: &str = "ix://ir268.test/domain/CollectionNodes";
const SOURCE_ID: &str = "ix://ir268.test/spec";

fn application_identity(node: &CheckedSemanticNodeV2) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = &node.body else {
        return None;
    };
    operation.identity()
}

fn argument_target(node: &CheckedSemanticNodeV2, index: usize) -> Option<&CheckedNodeId> {
    let CheckedTerm::Application { arguments, .. } = &node.body else {
        return None;
    };
    match arguments.get(index)? {
        CheckedTerm::Reference { target } => Some(target),
        _ => None,
    }
}

fn node_key_matches(id: &CheckedNodeId, key: filament_exact::NodeKeyView<'_>) -> bool {
    if id.package.as_ref() != key.package() || id.ordinal != key.ordinal() {
        return false;
    }
    let mut path = key.path();
    for segment in &id.path {
        let matches = match (segment, path.next()) {
            (
                CheckedNodePathSegment::Name(left),
                Some(filament_exact::PathSegmentView::Text(right)),
            ) => left.as_ref() == right,
            (
                CheckedNodePathSegment::Node(left),
                Some(filament_exact::PathSegmentView::Node(right)),
            ) => node_key_matches(left, right),
            _ => false,
        };
        if !matches {
            return false;
        }
    }
    path.next().is_none()
}

fn named_member<'a>(node: &'a CheckedSemanticNodeV2, name: &str) -> Option<&'a CheckedTerm> {
    let CheckedTerm::Aggregate { members, .. } = &node.body else {
        return None;
    };
    members.iter().find_map(|member| match member {
        CheckedTerm::Binding {
            name: member_name,
            value,
            ..
        } if member_name.as_ref() == name => Some(value.as_ref()),
        _ => None,
    })
}

pub(crate) fn model_document() -> Value {
    let field = |name: &str,
                 type_ref: &str,
                 lower: u64,
                 upper: u64,
                 ordered: bool,
                 unique: bool,
                 nullable: bool,
                 presence: &str| {
        json!({
            "identity": format!("{NODE_ID}/{name}"),
            "name": name,
            "typeRef": type_ref,
            "presence": presence,
            "nullable": nullable,
            "defaultKind": "none",
            "origin": {"generated": {
                "generatorIdentity": SOURCE_ID,
                "generatorVersion": "1.0.0",
                "inputIdentities": [format!("{NODE_ID}/{name}")]
            }},
            "multiplicity": {
                "lower": lower,
                "upper": upper,
                "ordered": ordered,
                "unique": unique
            }
        })
    };
    json!({
        "contractVersion": "2.0.0",
        "canonicalization": {"algorithm": "rfc8785-v1"},
        "source": {
            "identity": SOURCE_ID,
            "version": "1.0.0",
            "dialect": "spec-bundle"
        },
        "package": {
            "identity": "ir268.test/domain", "version": "1.0.0",
            "mappingVersions": [], "profileVersions": []
        },
        "constructs": [
            {"kind": {"module": "ir268.test/domain", "name": "entity"},
             "moduleVersion": "1.0.0",
             "construct": {"identity": "none", "shape": "record", "members": {},
                            "meaning": "filament.meaning.model.object-type/v1"}},
            {"kind": {"module": "ir268.test/domain", "name": "value_type"},
             "moduleVersion": "1.0.0",
             "construct": {"identity": "none", "shape": "record", "members": {},
                            "meaning": "filament.meaning.model.value-type/v1"}},
            {"kind": {"module": "ir268.test/domain", "name": "population"},
             "moduleVersion": "1.0.0",
             "construct": {"identity": "none", "shape": "record", "members": {},
                            "meaning": "filament.meaning.model.population/v1"}}
        ],
        "occurrences": [], "extensions": [],
        "types": [
            {
                "identity": SMALL_ID,
                "displayName": "SmallInt",
                "kind": {"module": "ir268.test/domain", "name": "value_type"},
                "roles": [],
                "origin": {"generated": {
                    "generatorIdentity": SOURCE_ID,
                    "generatorVersion": "1.0.0",
                    "inputIdentities": [SMALL_ID]
                }},
                "extensions": [], "unknownPolicy": "reject",
                "scalar": "integer",
                "constraints": [
                    {
                        "identity": "ix://ir268.test/domain/SmallInt/min",
                        "keyword": "min", "operands": {"value": "0"},
                        "appliesTo": "ix://filament/native/Integer", "diagnosticCode": "ir268.minimum",
                        "origin": {"generated": {
                            "generatorIdentity": SOURCE_ID,
                            "generatorVersion": "1.0.0",
                            "inputIdentities": [SMALL_ID]
                        }}
                    },
                    {
                        "identity": "ix://ir268.test/domain/SmallInt/max",
                        "keyword": "max", "operands": {"value": "3"},
                        "appliesTo": "ix://filament/native/Integer", "diagnosticCode": "ir268.maximum",
                        "origin": {"generated": {
                            "generatorIdentity": SOURCE_ID,
                            "generatorVersion": "1.0.0",
                            "inputIdentities": [SMALL_ID]
                        }}
                    }
                ]
            },
            {
                "identity": NODE_ID,
                "displayName": "Node",
                "kind": {"module": "ir268.test/domain", "name": "entity"},
                "roles": [],
                "origin": {"generated": {
                    "generatorIdentity": SOURCE_ID,
                    "generatorVersion": "1.0.0",
                    "inputIdentities": [NODE_ID]
                }},
                "constraints": [], "extensions": [],
                "unknownPolicy": "reject", "supertypes": [],
                "fields": [
                    field("items", SMALL_ID, 0, 3, true, false, false, "required"),
                    field("flags", "ix://filament/native/Boolean", 0, 2, true, false, false, "required"),
                    field("next", NODE_ID, 1, 1, false, true, false, "required"),
                    field("maybe", NODE_ID, 1, 1, false, true, false, "optional"),
                    field("many", NODE_ID, 0, 2, true, false, false, "required")
                ],
                "operations": []
            }
        ],
        "populations": [{
            "identity": POPULATION_ID,
            "displayName": "CollectionNodes",
            "kind": {"module": "ir268.test/domain", "name": "population"},
            "members": [NODE_ID],
            "extent": "closed",
            "origin": {"generated": {
                "generatorIdentity": SOURCE_ID,
                "generatorVersion": "1.0.0",
                "inputIdentities": [POPULATION_ID]
            }}
        }]
    })
}

fn model_document_with_step() -> Value {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    // This operation fixture has only exact finite state that its subject ABI can carry.
    node["fields"]
        .as_array_mut()
        .unwrap()
        .retain(|field| matches!(field["name"].as_str(), Some("items" | "flags")));
    node["operations"] = json!([{
        "identity": format!("{NODE_ID}/step"),
        "name": "step",
        "params": [],
        "pre": [],
        "post": [],
        "origin": {"source": {
            "sourceIdentity": SOURCE_ID,
            "path": "spec.fspec",
            "startLine": 1,
            "startColumn": 1
        }},
        "frame": {
            "modifies": [format!("{NODE_ID}/items")],
            "creates": [],
            "deletes": []
        }
    }]);
    document
}

// `deref(input)` is object navigation, admitted under FSL's model layer.
fn source_unit_with_body(body: &str) -> String {
    format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.model.complete/v1\";\n\
         model M = \"ir268.test/domain\";\n\
         predicate inspect using v (input: M::Node): Boolean {{ {body} }}\n"
    )
}

fn source_unit_with_clause(declaration: &str, body: &str) -> String {
    format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.model.complete/v1\";\n\
         model M = \"ir268.test/domain\";\n\
         {declaration} {{ {body} }}\n"
    )
}

struct Emitted {
    package: CheckedPackageV2,
    function_key: filament_exact::NodeKey,
    object_type: CheckedNodeId,
    fields: CheckedModelObjectFields,
    model_bytes: Vec<u8>,
    source: String,
}

fn emitted() -> Emitted {
    emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 0) and exists(item in deref(input).items: item = 2)",
    )
}

fn emitted_from_document_and_body(document: Value, body: &str) -> Emitted {
    try_emitted_from_document_and_body(document, body)
        .unwrap_or_else(|error| panic!("FSL/IR admits the source-authored fixture: {error}"))
}

fn collection_identity(
    fixture: &Emitted,
    operation: &str,
    _subject_path: &str,
    unwind: u32,
) -> filament_contract_codegen::CollectionObligationIdentity {
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some(operation))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let KaniObligationOutcome::Emitted {
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
        },
    )
    .unwrap()
    else {
        panic!("the source-authored collection identity is supported");
    };
    collection_harnesses[0].identity.clone()
}

fn collection_harness(fixture: &Emitted, operation: &str) -> KaniCollectionObligationHarness {
    collection_harness_with_ceilings(
        fixture,
        operation,
        crate::common::proof_ceilings::proof_ceilings_with_wall_clock(Duration::from_secs(600)),
    )
}

// Installed collection controls retain their authored domains and unwind bound
// with a small backend budget.
fn qualified_collection_harness(
    fixture: &Emitted,
    operation: &str,
) -> KaniCollectionObligationHarness {
    collection_harness_with_ceilings(
        fixture,
        operation,
        ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
            wall_clock: Duration::from_secs(120),
        },
    )
}

fn collection_harness_with_ceilings(
    fixture: &Emitted,
    operation: &str,
    ceilings: ProofCeilings,
) -> KaniCollectionObligationHarness {
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some(operation))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings,
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap()
    else {
        panic!("the source-authored collection claim has a supported disposition");
    };
    assert!(
        matches!(
            records[0].disposition,
            ObligationDisposition::Supported { .. }
        ),
        "collection disposition: {:#?}",
        records[0]
    );
    collection_harnesses.into_iter().next().unwrap()
}

/// The symbolic collection harness source, for the cover-last guard (FR-015-AC-58).
pub(crate) fn guard_sources() -> Vec<(&'static str, String)> {
    let harness = collection_harness(&emitted(), "filament.op.collection.forall");
    vec![("symbolic collection", harness.rust.contents)]
}

fn collection_item_outcome(
    fixture: &Emitted,
    operation: &str,
    unwind: u32,
) -> KaniObligationOutcome {
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("selected function exists")
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some(operation))
        .expect("selected quantifier exists")
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
        },
    )
    .expect("valid collection request")
}

/// FSL-admitted collection claims still emit a symbolic V2 harness after finite corpus retirement.
#[trace("FR-015-AC-110", "TC-023", "TC-025")]
#[test]
fn collection_claim_uses_the_v2_symbolic_harness_without_a_finite_corpus_request() {
    let fixture = emitted();
    let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 8);
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("the admitted collection claim must emit a V2 harness");
    };
    assert_eq!(records.len(), 1);
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    assert_eq!(collection_harnesses.len(), 1);
    let harness = &collection_harnesses[0].rust.contents;
    assert!(
        harness.contains("kani::any"),
        "symbolic input remains: {harness}"
    );
    assert!(
        !harness.contains("Vec<i128>"),
        "finite corpus input returned: {harness}"
    );
}

fn write_collection_scratch(harness: &KaniCollectionObligationHarness) -> TemporaryDirectory {
    let scratch = TemporaryDirectory::new("filament-kani-symbolic-domains-collection");
    let directory = &scratch.path;
    fs::write(directory.join("src/lib.rs"), &harness.rust.contents)
        .expect("write the generated artifact byte for byte");
    write_manifest(
        directory,
        &format!(
            "[package]\nname = \"generated-kani-collection\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\n\n[workspace]\n",
            runtime_dependency(&["exact"])
        ),
    );
    fs::write(
        directory.join("build.rs"),
        "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
    )
    .expect("allow Kani's generated cfg");
    scratch
}

fn run_collection_kani(
    installation: &KaniInstallation,
    harness: &KaniCollectionObligationHarness,
    label: &str,
) -> filament_contract_codegen::KaniExecutionEvidence {
    let scratch = write_collection_scratch(harness);
    let crate_directory = &scratch.path;
    let cancel = filament_exact::Cancel::new();
    let evidence = execute_kani_obligation(&KaniExecutionRequest {
        cancel: &cancel,
        installation,
        harness: KaniExecutableHarness::from(harness),
        crate_directory,
        target_directory: &PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("kani-collection"),
        home_directory: None,
    })
    .unwrap_or_else(|refusal| panic!("{label}: {refusal}"));
    let evidence_directory =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("kani-collection-evidence");
    fs::create_dir_all(&evidence_directory).unwrap();
    fs::write(
        evidence_directory.join(format!("{label}.json")),
        serde_json::to_string_pretty(&evidence).unwrap(),
    )
    .unwrap();
    fs::write(
        evidence_directory.join(format!("{label}.harness.rs")),
        &harness.rust.contents,
    )
    .unwrap();
    evidence
}

/// Parse the byte vectors in one Kani concrete playback block without interpreting the comments.
/// The collection harness declares its i64 length first, then the three i64 array slots, all in
/// declaration order, so these byte vectors directly witness that typed argument layout.
fn collection_playback_byte_vectors(counterexample: &str) -> Vec<Vec<u8>> {
    let body = counterexample
        .split_once("let concrete_vals: Vec<Vec<u8>> = vec![")
        .expect("Kani playback contains concrete_vals")
        .1
        .split_once("];")
        .expect("Kani playback closes concrete_vals")
        .0;
    body.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("vec!["))
        .map(|line| {
            line.trim_start_matches("vec![")
                .trim_end_matches("],")
                .split(',')
                .map(|byte| byte.trim().parse::<u8>().expect("playback byte is u8"))
                .collect()
        })
        .collect()
}

fn i64_playback_bytes(value: i64) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

fn collection_playback_values(counterexample: &str) -> Vec<i64> {
    let slots = collection_playback_byte_vectors(counterexample);
    let decode =
        |bytes: &[u8]| i64::from_le_bytes(bytes.try_into().expect("i64 slot has eight bytes"));
    let length = usize::try_from(decode(&slots[0])).expect("the symbolic length is nonnegative");
    assert!((1..=3).contains(&length));
    assert_eq!(slots.len(), 4);
    slots[1..=length].iter().map(|slot| decode(slot)).collect()
}

/// Replay the same source function used by the collection harness against an
/// object environment whose `items` field is the supplied concrete collection.
fn replay_collection_function(
    fixture: &Emitted,
    values: &[i64],
    kind: CollectionKind,
) -> ReplayResult {
    const OBJECT_KEY: &str = "collection-subject";
    let source_identity = SourceIdentity::new("agent-ix", "ir268-symbolic.native");
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let selection = QualifiedName::new(vec![Identifier::construct(
        "inspect".to_owned(),
        &bounds,
        &storage,
    )
    .expect("function name is bounded")])
    .expect("qualified function name");
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.symbolic_domain_call_site"),
    );
    let packages =
        fsl_model_intake::package_input([fixture.model_bytes.as_slice()], &bounds, &storage)
            .expect("model package input is valid");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let site = call_site(
        &fsl_cst::ParserContext::new(),
        source_identity,
        fsl_replay::CallSiteUnit::new(
            "ir268-symbolic".to_owned(),
            "ir268-symbolic.native",
            fixture.source.as_bytes(),
        ),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        &selection,
        &exec,
    )
    .expect("the exact source function remains callable by FSL");

    let model = EnvironmentModel {
        identity: "ir268.test/domain".to_owned(),
    };
    let type_identity = DeclarationKey {
        package: model.identity.clone(),
        node: NODE_ID.to_owned(),
    };
    let model_selections = [DomainPackageRef {
        identity: model.identity.clone(),
    }];
    let reference = object_reference_witness(
        &model_selections,
        &packages,
        ModelNormalizationLimits::default(),
        &type_identity,
        OBJECT_KEY,
        &bounds,
        &storage,
    )
    .unwrap_or_else(|error| panic!("the admitted object reference is constructible: {error:?}"));
    assert!(matches!(&reference, WitnessValue::Reference { .. }));

    let selected_object = || SelectedObject {
        population: fsl_semantics::model::key::PopulationKey::decode(POPULATION_ID.to_owned()),
        key: OBJECT_KEY.to_owned(),
    };
    let environment = write_object_environment(
        EnvironmentLabels {
            authority: "agent-ix".to_owned(),
            identity: "ix://ir268.test/collection/environment".to_owned(),
        },
        &model,
        &[EnvironmentPopulation {
            population: fsl_semantics::model::key::PopulationKey::decode(POPULATION_ID.to_owned()),
            complete: true,
            objects: vec![EnvironmentObject {
                key: OBJECT_KEY.to_owned(),
                type_identity,
                fields: vec![
                    (
                        "items".to_owned(),
                        SnapshotValue::collection(
                            kind,
                            values
                                .iter()
                                .map(|value| SnapshotValue::integer(value.to_string()))
                                .collect(),
                        ),
                    ),
                    ("flags".to_owned(), SnapshotValue::sequence(Vec::new())),
                    (
                        "next".to_owned(),
                        SnapshotValue::reference(selected_object()),
                    ),
                    (
                        "maybe".to_owned(),
                        SnapshotValue::present(SnapshotValue::reference(selected_object())),
                    ),
                    ("many".to_owned(), SnapshotValue::sequence(Vec::new())),
                ],
            }],
        }],
    )
    .expect("FSL writes the environment through its authoritative builder");

    let function_observation = crate::function_source_observation(
        &crate::test_invocation_ref(),
        filament_semantic_value::value_path::ObservationIdentity {
            authority: "agent-ix".to_owned(),
            identity: "ir268-symbolic.pre-snapshot".to_owned(),
        },
    );
    let request = ReplayRequestWire {
        invocation: Some(crate::test_invocation_ref()),
        source_invocation: Some(crate::test_invocation_ref()),
        package: fsl_replay::ReplayPackage::read(&site.package, u64::MAX).unwrap(),
        profile_selections: Vec::new(),
        dependencies: Vec::new(),
        replay_target: RequestTargetWire::function(selection, site.site.declaration.clone()),
        source: Arc::new(ReplaySource::Input(vec![fsl_replay::CanonicalAssignment {
            parameter: site.site.parameters[0].1.clone(),
            value: reference,
        }])),
        value_limits: replay_scalar_limits(),
        observation: Some(function_observation.identity.clone()),
        certificate: None,
        obligation_identity: ObligationIdentity::new(site.site.function.clone(), None, 0),
        backend: "kani-backend-1".to_owned(),
        state_environment: StateEnvironment::new(Vec::new()),
        stage_limits: BTreeMap::new(),
        supplied_limits: None,
        object_environment: Some(environment.member().clone()),
        declared_domains: Vec::new(),
        byte_provision: vec![(
            "agent-ix".to_owned(),
            "ir268-symbolic.native".to_owned(),
            fixture.source.as_bytes().to_vec(),
        )],
        documents: vec![
            fixture.model_bytes.clone(),
            environment.provision_document(),
            function_observation.invocation_document,
            function_observation.pre_snapshot_document,
        ],
    };
    let mut output_owner = fsl_foundation::budget::OutputAdmission::new(
        fsl_foundation::budget::OutputAdmissionLimits {
            projected_nodes: 1_000_000,
        },
    );
    let mut context = fsl_eval::context::EvalContext::route_root(
        &bounds,
        filament_eval::StorageLimits::default(),
        fsl_eval::context::StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    );
    replay(fsl_replay::ReplayJob::new(
        fsl_replay_certificate_check::request::decoder::decode(request, ReplayLimits::default()),
        &packages,
        ReplayLimits::default(),
        &mut context,
        &mut output_owner,
        &storage,
    ))
    .expect("FSL admits and executes the native replay")
}

fn settle_collection_falsification(
    harness: &KaniV2ClauseObligationHarness,
    playback: &filament_contract_codegen::Playback<'_>,
    limits: filament_contract_codegen::WitnessDecodeLimits,
) -> Result<
    (
        Vec<(String, WitnessValue)>,
        filament_contract_codegen::ReplaySettlement<'static>,
    ),
    filament_contract_codegen::DecodeFailure,
> {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.symbolic_collection_decode"),
    );
    settle_v2_collection_precondition_falsification(harness, playback, limits, &exec)
}

fn assert_native_collection_result(
    fixture: &Emitted,
    values: &[i64],
    kind: CollectionKind,
    expected: bool,
) {
    let replayed = replay_collection_function(fixture, values, kind);
    assert_eq!(
        replayed.category(),
        if expected {
            Category::Success
        } else {
            Category::Violation
        }
    );
    let ReplayResult::Input(input) = replayed else {
        panic!("native collection replay uses the input arm");
    };
    assert_eq!(
        input.value(),
        Some(EvaluatedValue::Boolean(expected)),
        "native replay evaluates the source-authored collection predicate"
    );
}

#[test]
fn collection_playback_decodes_length_then_element_slots_from_real_byte_shape() {
    let playback = r#"/// Test generated for harness `kob_collection_example::prove_collection_example`
///
/// Check for `assertion`: "collection claim"
fn kani_concrete_playback() {
    let concrete_vals: Vec<Vec<u8>> = vec![
        // 1
        vec![1, 0, 0, 0, 0, 0, 0, 0],
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
    ];
    kani::concrete_playback_run(concrete_vals, prove_collection_example);
}"#;
    assert_eq!(
        collection_playback_byte_vectors(playback),
        vec![
            i64_playback_bytes(1),
            i64_playback_bytes(0),
            i64_playback_bytes(0),
            i64_playback_bytes(0),
        ]
    );
}

fn try_emitted_from_document_and_body(document: Value, body: &str) -> Result<Emitted, String> {
    let limits = filament_canonical::Limits::new(1 << 20);
    let document_bytes = filament_canonical::to_vec(&document, limits)
        .expect("the authored model document has bounded JCS bytes");
    let unit = source_unit_with_body(body);
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let selection = QualifiedName::new(vec![Identifier::construct(
        "inspect".to_owned(),
        &bounds,
        &storage,
    )
    .expect("function name is bounded")])
    .expect("qualified function name");
    let packages = fsl_model_intake::package_input([document_bytes.as_slice()], &bounds, &storage)
        .expect("model package input is valid");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.symbolic_domain_function"),
    );
    let site = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", "ir268-symbolic.native"),
        fsl_replay::CallSiteUnit::new(
            "ir268-symbolic".to_owned(),
            "ir268-symbolic.native",
            unit.as_bytes(),
        ),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        &selection,
        &exec,
    )
    .map_err(|error| format!("{error:?}"))?;

    admit_emitted(document_bytes, unit, site.package, site.site.function)
}

fn try_emitted_from_document_and_clause(
    document: Value,
    declaration: &str,
    body: &str,
) -> Result<Emitted, String> {
    let limits = filament_canonical::Limits::new(1 << 20);
    let document_bytes = filament_canonical::to_vec(&document, limits)
        .expect("the authored model document has bounded JCS bytes");
    let unit = source_unit_with_clause(declaration, body);
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let packages = fsl_model_intake::package_input([document_bytes.as_slice()], &bounds, &storage)
        .expect("model package input is valid");
    let dependencies = DependencyInput::default();
    let clocks = fsl_replay::RequestClocks::default();
    let selection = ClauseName(
        Identifier::construct("CollectionReady".to_owned(), &bounds, &storage)
            .expect("clause name is bounded"),
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.symbolic_domain_clause"),
    );
    let site = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", "ir1091-clause.native"),
        fsl_replay::CallSiteUnit::new(
            "ir1091-clause".to_owned(),
            "ir1091-clause.native",
            unit.as_bytes(),
        ),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependencies,
            clocks: &clocks,
        },
        &selection,
        &exec,
    )
    .map_err(|error| format!("{error:?}"))?;

    admit_emitted(document_bytes, unit, site.package, site.site.node)
}

fn admit_emitted(
    document_bytes: Vec<u8>,
    unit: String,
    package_bytes: Vec<u8>,
    function_key: filament_exact::NodeKey,
) -> Result<Emitted, String> {
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    evidence
        .insert_domain_package_document("ir268.test/domain", document_bytes.clone())
        .expect("the exact selected model document is admitted as evidence");
    let package = match CheckedPackageV2::read(
        &package_bytes,
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => {
            if let Some(root) = env::var_os("IR1773_ADMISSION_EVIDENCE_DIR") {
                let directory = PathBuf::from(root).join("symbolic-domain");
                fs::create_dir_all(&directory).expect("retain the symbolic domain admission case");
                fs::write(directory.join("original.native"), &unit)
                    .expect("retain original FSL source");
                fs::write(directory.join("model.json"), &document_bytes)
                    .expect("retain original domain document");
                fs::write(directory.join("checked-package.json"), &package_bytes)
                    .expect("retain original package bytes");
            }
            return Err(format!(
                "FSL's emitted symbolic fixture is not admitted: {other:?}"
            ));
        }
    };
    let object_fields: Vec<_> = package
        .resolved_graph()
        .nodes
        .iter()
        .filter_map(|node| {
            package
                .model_object_fields(&node.node_id)
                .ok()
                .map(|fields| (node.node_id.clone(), fields))
        })
        .collect();
    let [(object_type, fields)] = object_fields.as_slice() else {
        return Err(format!(
            "the emitted package has {} selected model objects",
            object_fields.len()
        ));
    };
    assert!(
        !package.name().is_empty(),
        "the admitted package has a name"
    );
    Ok(Emitted {
        package,
        function_key,
        object_type: object_type.clone(),
        fields: fields.clone(),
        model_bytes: document_bytes,
        source: unit,
    })
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn admitted_state_clause_collection_preserves_order_and_uniqueness() {
    let fixture = try_emitted_from_document_and_clause(
        ordered_set_document(),
        "invariant CollectionReady using v on M::Node at current",
        "forall(item in self.items: item >= 0)",
    )
    .expect("admitted clause");
    let clause = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("selected FSL clause");
    assert_eq!(clause.semantic_form.as_ref(), "state_clause");
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(harness.identity.function_id, clause.node_id);
    assert_eq!(harness.identity.field_name, "items");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert_eq!(
        (
            harness.identity.minimum_length,
            harness.identity.maximum_length
        ),
        (0, 3)
    );
    assert_eq!(
        harness.identity.element,
        CollectionElementIdentity::Integer {
            minimum: 0,
            maximum: 3
        }
    );
    assert!(harness
        .rust
        .contents
        .contains("kani::assume(item != selected_items[prior as usize]);"));
    assert!(harness
        .rust
        .contents
        .contains("selected_items[index as usize]"));
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn admitted_state_clause_sequence_uses_its_full_symbolic_domain() {
    let fixture = try_emitted_from_document_and_clause(
        model_document(),
        "invariant CollectionReady using v on M::Node at current",
        "forall(item in self.items: item >= 0)",
    )
    .expect("admitted Sequence clause");
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::Sequence
    );
    assert_eq!(
        (
            harness.identity.minimum_length,
            harness.identity.maximum_length
        ),
        (0, 3)
    );
    assert_eq!(
        harness.identity.element,
        CollectionElementIdentity::Integer {
            minimum: 0,
            maximum: 3,
        }
    );
    assert!(harness
        .rust
        .contents
        .contains("selected_items_len >= 0 && selected_items_len <= 3"));
    assert!(harness.rust.contents.contains("item >= 0 && item <= 3"));
    assert!(harness
        .rust
        .contents
        .contains("selected_items[index as usize]"));
    assert!(!harness.rust.contents.contains("for prior in 0..index"));
}

#[trace("FR-015-AC-96", "FR-015-AC-97", "TC-025")]
#[test]
fn negated_state_clause_quantifier_is_not_an_independent_collection_claim() {
    let fixture = try_emitted_from_document_and_clause(
        ordered_set_document(),
        "invariant CollectionReady using v on M::Node at current",
        "not forall(item in self.items: item >= 0)",
    )
    .expect("negated clause is admitted");
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = collection_item_outcome(&fixture, "filament.op.collection.forall", 8)
    else {
        panic!("nested quantifier settles per item");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-96", "FR-015-AC-97", "FR-015-AC-128", "TC-025")]
#[test]
fn operation_and_constraint_clauses_do_not_get_standalone_collection_proofs() {
    for (document, declaration) in [
        (
            model_document_with_step(),
            "pre CollectionReady using v on M::Node::step",
        ),
        (
            model_document_with_step(),
            "post CollectionReady using v on M::Node::step",
        ),
        (
            ordered_set_document(),
            "constraint CollectionReady using v on M::Node at current",
        ),
    ] {
        let fixture = try_emitted_from_document_and_clause(
            document,
            declaration,
            "forall(item in self.items: item >= 0)",
        )
        .unwrap_or_else(|error| panic!("{declaration} must be admitted: {error}"));
        let KaniObligationOutcome::Emitted {
            records,
            collection_harnesses,
            ..
        } = collection_item_outcome(&fixture, "filament.op.collection.forall", 8)
        else {
            panic!("{declaration} settles per item");
        };
        assert!(matches!(
            records[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::CollectionClaimNotRendered {
                    reason:
                        filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                    ..
                }
            }
        ));
        assert!(collection_harnesses.is_empty());
    }
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn fsl_emits_and_ir_admits_the_authored_collection_and_reference_shapes() {
    let fixture = emitted();
    assert!(!fixture.package.name().is_empty());
    let forall = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .expect("FSL lowered the source forall to its catalogued operation");
    let exists = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.exists"))
        .expect("FSL lowered the source exists to its catalogued operation");
    let collection_id = argument_target(forall, 0).expect("forall collection operand identity");
    let collection_node = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == collection_id)
        .expect("the collection operand resolves in the admitted graph");
    let type_node = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == collection_node.semantic_type)
        .expect("the collection operand type resolves in the admitted graph");
    let exists_collection_id =
        argument_target(exists, 0).expect("exists collection operand identity");
    let exists_collection = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == exists_collection_id)
        .expect("exists collection operand resolves in admitted graph");
    assert_eq!(forall.node_tag.as_ref(), "expression");
    assert_eq!(forall.semantic_form.as_ref(), "quantify");
    assert_eq!(exists.node_tag.as_ref(), "expression");
    assert_eq!(exists.semantic_form.as_ref(), "quantify");
    assert_eq!(exists_collection.node_tag.as_ref(), "expression");
    assert_eq!(exists_collection.semantic_form.as_ref(), "query");
    assert_eq!(exists_collection.body, collection_node.body);
    assert_eq!(
        exists_collection.semantic_type,
        collection_node.semantic_type
    );
    assert_eq!(collection_node.node_tag.as_ref(), "expression");
    assert_eq!(collection_node.semantic_form.as_ref(), "query");
    let CheckedTerm::Application {
        operation: projection,
        ..
    } = &collection_node.body
    else {
        panic!("forall operand is a model-field projection");
    };
    assert_eq!(projection.identity(), Some("filament.op.record.project"));
    let (declaration, name) = projection
        .projection_field()
        .expect("authenticated operation view")
        .expect("admitted field projection");
    assert_eq!(name, "items");
    assert_eq!(
        declaration, &fixture.object_type,
        "projection declaration is the admitted model object containing items"
    );
    let receiver_id = argument_target(collection_node, 0).expect("projection receiver identity");
    let receiver = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == receiver_id)
        .expect("projection receiver resolves in admitted graph");
    let parameter_id = argument_target(receiver, 0).expect("deref receiver parameter identity");
    let parameter = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == parameter_id)
        .expect("deref receiver parameter resolves in admitted graph");
    assert_eq!(parameter.node_tag.as_ref(), "value");
    assert_eq!(parameter.semantic_form.as_ref(), "parameter");
    assert!(
        matches!(
            named_member(parameter, "name"),
            Some(CheckedTerm::Literal { value, .. }) if value.as_str() == Some("input")
        ),
        "the projection receiver is the source function's model-typed input"
    );
    assert_eq!(type_node.semantic_form.as_ref(), "collection_bounds");
    let sequence_type = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == type_node.semantic_type)
        .expect("sequence type resolves in admitted graph");
    assert_eq!(sequence_type.semantic_form.as_ref(), "sequence");
    let bound = |name: &str| match named_member(type_node, name) {
        Some(CheckedTerm::Literal { value, .. }) => value.as_str()?.parse::<u64>().ok(),
        _ => None,
    };
    assert_eq!(bound("min"), Some(0));
    assert_eq!(bound("max"), Some(3));
    let function = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("FSL FunctionSite identity names an admitted function node");
    let Some(CheckedTerm::Reference { target }) = named_member(function, "body") else {
        panic!("the admitted function body has a target identity");
    };
    let body_node = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == target)
        .expect("the admitted function body target resolves");
    assert!(body_node.dependencies.contains(&forall.node_id));
    assert!(body_node.dependencies.contains(&exists.node_id));
    assert!(
        fixture.package.source_map().iter().any(|entry| {
            entry.node_id == forall.node_id
                && entry.role == filament_contract_model::CheckedOccurrenceRole::Expression
                && entry.ordinal == 0
                && !entry.regions.is_empty()
        }),
        "the forall claim has an admitted expression source path"
    );
    assert_eq!(
        fixture
            .fields
            .field("items")
            .and_then(|field| field.member_type()),
        Some(&CheckedMemberType::Collection {
            kind: filament_contract_model::CheckedCollectionKind::Sequence,
            element: Box::new(CheckedMemberType::IntRange { lower: 0, upper: 3 }),
            bounds: Some((0, 3)),
        })
    );
    assert_eq!(
        fixture
            .fields
            .field("flags")
            .and_then(|field| field.member_type()),
        Some(&CheckedMemberType::Collection {
            kind: filament_contract_model::CheckedCollectionKind::Sequence,
            element: Box::new(CheckedMemberType::Boolean),
            bounds: Some((0, 2)),
        })
    );
    assert!(
        matches!(fixture.fields.field("maybe").and_then(|field| field.member_type()), Some(CheckedMemberType::Option(inner)) if **inner == CheckedMemberType::Reference(fixture.object_type.clone())),
        "optional member type: {:?}",
        fixture
            .fields
            .field("maybe")
            .and_then(|field| field.member_type())
    );
    assert_eq!(
        fixture
            .fields
            .field("next")
            .and_then(|field| field.member_type()),
        Some(&CheckedMemberType::Reference(fixture.object_type.clone()))
    );
    assert!(
        matches!(fixture.fields.field("many").and_then(|field| field.member_type()), Some(CheckedMemberType::Collection { element, bounds: Some((0, 2)), .. }) if **element == CheckedMemberType::Reference(fixture.object_type.clone()))
    );
}

#[trace(
    "FR-015-AC-96",
    "FR-015-AC-99",
    "FR-015-AC-100",
    "TC-025",
    "TC-001",
    "NFR-002-AC-1",
    "NFR-002-AC-2"
)]
#[test]
fn negotiation_renders_the_selected_sequence_claims_deterministically() {
    let fixture = emitted();
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("the selected function exists")
        .node_id
        .clone();
    for (operation, assertion) in [
        ("filament.op.collection.forall", "item >= 0"),
        ("filament.op.collection.exists", "item == 2"),
    ] {
        let quantifier = fixture
            .package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some(operation))
            .expect("the selected FSL quantifier exists")
            .node_id
            .clone();
        let item = ObligationItem::CollectionClaim {
            package: &fixture.package,
            function_id: &function_id,
            node_id: &quantifier,
        };
        let request = KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        };
        let first =
            negotiate_kani_obligations(crate::generation_context::generation_context!(), &request)
                .expect("valid bounded request");
        let second =
            negotiate_kani_obligations(crate::generation_context::generation_context!(), &request)
                .expect("deterministic replay");
        let (records, harnesses) = match first {
            KaniObligationOutcome::Emitted {
                records,
                collection_harnesses,
                ..
            } => (records, collection_harnesses),
            other => panic!("collection request was rejected: {other:#?}"),
        };
        assert!(
            matches!(
                records[0].disposition,
                ObligationDisposition::Supported { .. }
            ),
            "collection disposition: {:#?}",
            records[0]
        );
        let harness = &harnesses[0];
        crate::generated_headers::assert_header(
            &harness.rust.path,
            &harness.rust.contents,
            &[
                &format!("// Subject: {}", format!("{function_id:?}").escape_debug()),
                &format!("// Subject: {}", format!("{quantifier:?}").escape_debug()),
            ],
        );
        for node in [
            &harness.identity.projection_id,
            &harness.identity.declaration_id,
            &harness.identity.element_type_id,
            &harness.identity.predicate_id,
        ] {
            crate::generated_headers::assert_header(
                &harness.rust.path,
                &harness.rust.contents,
                &[&format!(
                    "// Subject: {}",
                    format!("{node:?}").escape_debug()
                )],
            );
        }
        assert_eq!(harness.identity.function_id, function_id);
        assert_eq!(harness.identity.quantifier_id, quantifier);
        assert_eq!(
            harness.identity.package.name.as_ref(),
            fixture.package.name()
        );
        assert_eq!(&harness.identity.package.lock, fixture.package.lock());
        assert!(!harness.identity.quantifier_id.path.is_empty());
        let module = harness.identity.module_symbol.as_str();
        let harness_name = harness.identity.harness_symbol.as_str();
        assert!(module.len() < 255, "module filename component: {module}");
        assert!(
            harness_name.len() < 255,
            "harness filename component: {harness_name}"
        );
        assert!(format!("{module}::{harness_name}").len() < 255);
        assert!(harness.identity.subject_path.is_empty());
        assert_eq!(
            harness.identity.solver,
            filament_contract_codegen::KaniSolver::Cadical
        );
        assert_eq!(
            harness.identity.unwind,
            filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8)
        );
        assert_eq!(harness.identity.field_name, "items");
        assert_eq!(harness.identity.minimum_length, 0);
        assert_eq!(harness.identity.maximum_length, 3);
        assert_eq!(
            harness.identity.collection_kind,
            CollectionKindIdentity::Sequence
        );
        assert_eq!(
            harness.identity.element,
            CollectionElementIdentity::Integer {
                minimum: 0,
                maximum: 3
            }
        );
        if operation.ends_with("forall") {
            assert_eq!(
                harness.identity.predicate,
                CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold: 0 }
            );
        } else {
            assert_eq!(
                harness.identity.predicate,
                CollectionPredicateIdentity::IntegerEqual { value: 2 }
            );
        }
        assert!(
            harness
                .rust
                .contents
                .contains("let selected_items_len: i64 = kani::any();"),
            "{}",
            harness.rust.contents
        );
        assert!(harness
            .rust
            .contents
            .contains("let selected_items: [i64; 3] = kani::any();"));
        assert!(harness
            .rust
            .contents
            .contains("kani::assume(selected_items_len >= 0 && selected_items_len <= 3);"));
        assert!(harness
            .rust
            .contents
            .contains("kani::assume(item >= 0 && item <= 3);"));
        assert!(harness.rust.contents.contains("index as usize"));
        assert!(
            !harness.rust.contents.contains("sort(") && !harness.rust.contents.contains("dedup(")
        );
        assert!(
            !harness
                .rust
                .contents
                .contains("selected_items[0] != selected_items[1]"),
            "a Sequence with unique=false must allow duplicate adjacent elements"
        );
        let exact_harness = format!(
            "{}::{}",
            harness.identity.module_symbol, harness.identity.harness_symbol
        );
        let expected_options: Vec<String> = [
            "-Z",
            "function-contracts",
            "--harness",
            exact_harness.as_str(),
            "--exact",
            "--unwind",
            "8",
            "--solver",
            "cadical",
            "--output-format",
            "regular",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(harness.identity.options, expected_options);
        let expected_witness: Vec<String> = [
            "-Z",
            "function-contracts",
            "-Z",
            "concrete-playback",
            "--harness",
            exact_harness.as_str(),
            "--exact",
            "--unwind",
            "8",
            "--solver",
            "cadical",
            "--output-format",
            "regular",
            "--concrete-playback",
            "print",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(harness.identity.witness_options, expected_witness);
        assert!(harness.rust.contents.contains(assertion));
        assert!(harness
            .rust
            .contents
            .contains("let selected_items_len: i64 = kani::any();"));
        assert!(harness
            .rust
            .contents
            .contains("let selected_items: [i64; 3] = kani::any();"));
        assert!(!harness.rust.contents.contains("Vec<"));
        assert!(!harness.rust.contents.contains("vec!["));
        assert!(harness
            .rust
            .contents
            .contains(if operation.ends_with("forall") {
                ".all("
            } else {
                ".any("
            }));
        assert!(
            harness.rust.contents.find("assert!(claim").unwrap()
                < harness.rust.contents.find("kani::cover!").unwrap()
        );
        assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
        let lines: Vec<_> = harness.rust.contents.lines().map(str::trim).collect();
        assert!(lines[lines.len() - 3].starts_with("kani::cover!("));
        assert_eq!(&lines[lines.len() - 2..], &["}", "}"]);
        assert!(harness
            .rust
            .contents
            .contains("kani::cover!(selected_items_len == 0 || selected_items_len == 3"));
        let second_harnesses = match second {
            KaniObligationOutcome::Emitted {
                collection_harnesses,
                ..
            } => collection_harnesses,
            other => panic!("second collection request was rejected: {other:#?}"),
        };
        assert_eq!(harness.identity, second_harnesses[0].identity);
        assert_eq!(harness.rust.contents, second_harnesses[0].rust.contents);
        assert_eq!(harness.record.contents, second_harnesses[0].record.contents);
    }
}

#[trace("TC-025", "FR-015-AC-175")]
#[test]
fn checked_rule_collection_retains_the_selected_quantifier() {
    use filament_contract_codegen::{
        CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, RequirementOccurrence,
        SelectedCheckedRule,
    };

    let fixture = emitted();
    let function = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("the selected function exists");
    let occurrence = function
        .occurrences
        .first()
        .expect("checked function occurrence");
    let selection = RequirementOccurrence {
        node_id: function.node_id.clone(),
        role: occurrence.role.clone(),
        ordinal: occurrence.ordinal,
    };
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .expect("the selected quantifier exists");
    let rule = SelectedCheckedRule {
        package: &fixture.package,
        occurrence: &selection,
        name: "forall",
        kind: CheckedRuleKind::Collection,
    };
    let item = rule.with_inputs(CheckedRuleInputs::Collection {
        quantifier: &quantifier.node_id,
    });
    let result = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("funded checked collection rule");
    let Some(CheckedRuleHarness::Collection(harness)) = result.checked_rule_harness(0) else {
        panic!(
            "checked collection needs its symbolic harness: {:?}",
            result.records()[0]
        );
    };
    assert_eq!(harness.identity.quantifier_id, quantifier.node_id);
    assert_eq!(
        result.records()[0]
            .checked_rule
            .as_ref()
            .unwrap()
            .occurrence,
        selection
    );
    assert!(harness.rust.contents.contains("item >= 0"));
}

#[trace("FR-015-AC-96", "FR-015-AC-101", "TC-025")]
#[test]
fn collection_claims_nested_under_not_or_disjunction_are_refused() {
    for body in [
        "not(forall(item in deref(input).items: item >= 0))",
        "forall(item in deref(input).items: item >= 0) or exists(item in deref(input).items: item = 2)",
    ] {
        let fixture = emitted_from_document_and_body(model_document(), body);
        let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 8);
        let KaniObligationOutcome::Emitted {
            records,
            collection_harnesses,
            ..
        } = outcome
        else {
            panic!("unsupported nested claim is an item refusal");
        };
        assert!(matches!(
            records[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::CollectionClaimNotRendered {
                    reason: filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                    ..
                }
            }
        ), "body was {body}");
        assert!(collection_harnesses.is_empty(), "body was {body}");
    }
}

#[trace("FR-015-AC-101", "TC-025")]
#[test]
fn collection_unwind_must_cover_maximum_length_and_loop_exit() {
    let fixture = emitted();
    let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 3);
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("insufficient unwind is a typed item refusal");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason: filament_contract_codegen::CollectionUnsupportedReason::UnwindBelowCollectionBound {
                    required: 4,
                    supplied: 3,
                },
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-96", "FR-015-AC-99", "TC-025")]
#[test]
fn out_of_range_integer_literal_is_rendered_as_a_falsifiable_claim() {
    let fixture = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 4)",
    );
    let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 4);
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("encodable out-of-range literal is supported");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    assert!(collection_harnesses[0].rust.contents.contains("item >= 4"));
    assert!(collection_harnesses[0]
        .rust
        .contents
        .contains("item >= 0 && item <= 3"));
}

#[trace("FR-015-AC-96", "FR-015-AC-100", "TC-025")]
#[test]
fn boolean_sequence_uses_symbolic_slots_for_both_boolean_values() {
    let fixture = emitted_from_document_and_body(
        model_document(),
        "forall(flag in deref(input).flags: flag != false)",
    );
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap()
    else {
        panic!("the admitted Boolean sequence has a finite symbolic domain");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    let harness = &collection_harnesses[0];
    assert_eq!(harness.identity.field_name, "flags");
    assert_eq!(harness.identity.minimum_length, 0);
    assert_eq!(harness.identity.maximum_length, 2);
    assert_eq!(harness.identity.element, CollectionElementIdentity::Boolean);
    assert!(harness
        .rust
        .contents
        .contains("let selected_flags: [bool; 2] = kani::any();"));
    assert!(harness.rust.contents.contains("item != false"));
    assert!(harness.rust.contents.contains("index as usize"));
}

#[trace("FR-015-AC-96", "FR-015-AC-99", "FR-015-AC-100", "TC-025")]
#[test]
fn nonzero_sequence_bounds_are_inclusive_in_the_symbolic_domain() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["lower"] = json!(1);
    let small_int = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .unwrap();
    small_int["constraints"][0]["operands"]["value"] = json!("1");

    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 1)");
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(harness.identity.minimum_length, 1);
    assert_eq!(harness.identity.maximum_length, 3);
    assert_eq!(
        harness.identity.element,
        CollectionElementIdentity::Integer {
            minimum: 1,
            maximum: 3,
        }
    );
    assert!(harness
        .rust
        .contents
        .contains("kani::assume(selected_items_len >= 1 && selected_items_len <= 3);"));
    assert!(harness
        .rust
        .contents
        .contains("kani::assume(item >= 1 && item <= 3);"));
    assert!(harness
        .rust
        .contents
        .contains("kani::cover!(selected_items_len == 1 || selected_items_len == 3"));
}

#[trace("FR-015-AC-100", "TC-025")]
#[test]
fn collection_identity_tracks_domains_claim_subject_and_unwind() {
    let base_document = model_document();
    let base_body = "forall(item in deref(input).items: item >= 0)";
    let base = emitted_from_document_and_body(base_document.clone(), base_body);
    let identity = collection_identity(&base, "filament.op.collection.forall", "crate::subject", 8);

    let mut cardinality_document = base_document.clone();
    let field = cardinality_document["types"][1]["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    field["multiplicity"]["upper"] = json!(4);
    let cardinality = emitted_from_document_and_body(cardinality_document, base_body);
    assert_ne!(
        identity,
        collection_identity(
            &cardinality,
            "filament.op.collection.forall",
            "crate::subject",
            8,
        )
    );

    let mut element_document = base_document.clone();
    let range = element_document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .unwrap();
    range["constraints"][1]["operands"]["value"] = json!("4");
    let element = emitted_from_document_and_body(element_document, base_body);
    assert_ne!(
        identity,
        collection_identity(
            &element,
            "filament.op.collection.forall",
            "crate::subject",
            8,
        )
    );

    let claim = emitted_from_document_and_body(
        base_document.clone(),
        "forall(item in deref(input).items: item >= 1)",
    );
    assert_ne!(
        identity,
        collection_identity(&claim, "filament.op.collection.forall", "crate::subject", 8,)
    );
    assert!(
        identity.subject_path.is_empty(),
        "a direct collection claim calls no customer subject"
    );
    assert_ne!(
        identity,
        collection_identity(&base, "filament.op.collection.forall", "crate::subject", 9,)
    );
}

#[trace("FR-015-AC-100", "TC-025")]
#[cfg(target_os = "linux")]
#[test]
fn collection_run_evidence_preserves_every_ordered_identity_option() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let harness = collection_harness_with_ceilings(
        &fixture,
        "filament.op.collection.forall",
        ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap(),
            wall_clock: Duration::from_secs(10),
        },
    );
    let scratch = write_collection_scratch(&harness);
    let launcher = scratch.path.join("cargo-kani");
    fs::write(
        &launcher,
        format!(
            "#!/bin/sh\n{}printf '%s\\n' \"$@\" > arguments.txt\nexit 1\n",
            crate::kani_obligations::version_answer()
        ),
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let target_directory = scratch.path.join("target");
    fs::create_dir(&target_directory).unwrap();
    let installation = KaniInstallation::new(&launcher);
    let cancel = filament_exact::Cancel::new();
    let evidence = execute_kani_obligation(&KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: KaniExecutableHarness::from(&harness),
        crate_directory: &scratch.path,
        target_directory: &target_directory,
        home_directory: None,
    })
    .expect("bounded launcher returns run evidence even without a proof report");
    let received: Vec<String> = fs::read_to_string(scratch.path.join("arguments.txt"))
        .expect("launcher received arguments")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        evidence.arguments, received,
        "evidence must reflect the launched argv"
    );
    assert_eq!(received[0], "kani");
    let options_end = 1 + harness.identity.options.len();
    assert_eq!(
        &received[1..options_end],
        harness.identity.options.as_slice(),
        "the complete ordered identity options must reach the launcher"
    );
    assert_eq!(
        &received[options_end..options_end + 3],
        ["-Z", "unstable-options", "--export-json"]
    );
    assert_eq!(received.len(), options_end + 4);
    assert!(received[options_end + 3].starts_with(target_directory.to_str().unwrap()));
    assert!(harness
        .identity
        .options
        .windows(2)
        .any(|pair| pair == ["--unwind", "8"]));
    assert!(harness
        .identity
        .options
        .windows(2)
        .any(|pair| pair == ["--solver", "cadical"]));
    assert_eq!(evidence.unwind, harness.identity.unwind);
    assert_eq!(evidence.solver, harness.identity.solver);
    assert_eq!(evidence.exit_code, Some(1));
}

fn ordered_set_document() -> Value {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["unique"] = json!(true);
    document
}

fn precondition_collection_fixture(body: &str) -> Emitted {
    let mut document = model_document_with_step();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["unique"] = json!(true);
    items["multiplicity"]["lower"] = json!(2);
    precondition_fixture_with_model(document, body)
}

fn precondition_fixture_with_model(document: Value, body: &str) -> Emitted {
    try_emitted_from_document_and_clause(
        document,
        "pre CollectionReady using v on M::Node::step",
        body,
    )
    .expect("FSL emits and IR admits the authored precondition")
}

fn precondition_collection_outcome(
    fixture: &Emitted,
    unwind: u32,
    dependencies: Option<&[ProofDependencyRequest<'_>]>,
) -> KaniObligationOutcome {
    let clause = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("source-authored clause")
        .node_id
        .clone();
    let item = ObligationItem::V2Clause {
        package: &fixture.package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&fixture.package, &clause),
        link: None,
        dependencies,
    };
    negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
        },
    )
    .expect("valid V2 item request")
}

fn precondition_collection_harness(fixture: &Emitted) -> KaniV2ClauseObligationHarness {
    let outcome = precondition_collection_outcome(fixture, 8, None);
    let KaniObligationOutcome::Emitted {
        collection_harnesses,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the admitted precondition is supported");
    };
    assert!(
        collection_harnesses.is_empty(),
        "no standalone collection proof"
    );
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one operation-clause harness");
    };
    harness.clone()
}

fn native_collection_precondition(
    fixture: &Emitted,
    items: &[i64],
    accounting: filament_exact::ValueLimits,
) -> ClauseEvaluation {
    let cancel = filament_exact::Cancel::new();
    let bounds = filament_exact::Bounds::new(accounting, cancel.clone());
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let object = SelectedObject {
        population: fsl_semantics::model::key::PopulationKey::decode(POPULATION_ID.to_owned()),
        key: "collection-subject".to_owned(),
    };
    let fields = json!({
        "items": {"ordered-set": items.iter().map(ToString::to_string).map(|item| json!({"integer": item})).collect::<Vec<_>>()},
        "flags": {"sequence": []},
    });
    let snapshot = json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": "agent-ix", "identity": "ix://ir268.test/collection/prestate"},
        "observation": "pre",
        "model": {"identity": "ir268.test/domain"},
        "populations": [{"population": POPULATION_ID, "complete": true, "objects": [{"key": object.key, "type": NODE_ID, "fields": fields}]}],
    });
    evaluate_clause(ClauseEvaluationRequest {
        source: SourceIdentity::new("agent-ix", "ir1091-clause.native"),
        package_name: fixture.package.name().to_owned(),
        path: "ir1091-clause.native".to_owned(),
        bytes: fixture.source.as_bytes().to_vec(),
        packages: fsl_model_intake::package_input(
            [fixture.model_bytes.as_slice()],
            &bounds,
            &storage,
        )
        .expect("model package input is valid"),
        dependencies: DependencyInput::default(),
        clause: "CollectionReady".to_owned(),
        observation: ClauseObservation::PreCall {
            snapshot: serde_json::to_vec(&snapshot).expect("bounded prestate snapshot"),
            self_object: Some(object),
            parameters: BTreeMap::new(),
        },
        limits: SpineLimits::default(),
        observation_limits: ObservationLimits::default(),
        accounting,
        cancel,
    })
}

fn assert_collection_precondition_equivalence(fixture: &Emitted, cases: &[([i64; 3], i64, bool)]) {
    let harness = precondition_collection_harness(fixture);
    let operation = harness
        .identity
        .collection_operation
        .as_ref()
        .expect("whole-object operation context");
    assert_eq!(
        operation
            .fields
            .iter()
            .map(|field| (field.slot.as_str(), field.field_name.as_str()))
            .collect::<Vec<_>>(),
        [("field_0", "items"), ("field_1", "flags")],
        "generated and native states use the admitted declaration order"
    );
    assert!(operation.parameters.is_empty());
    assert!(operation.result.is_none());
    let marker = harness
        .identity
        .collection_precondition
        .as_ref()
        .expect("collection identity");
    assert_eq!(
        (
            marker.collection.as_ref().unwrap().minimum_length,
            marker.collection.as_ref().unwrap().maximum_length
        ),
        (2, 3)
    );
    assert_eq!(
        marker.collection.as_ref().unwrap().collection_kind,
        CollectionKindIdentity::OrderedSet
    );

    let parsed = syn::parse_file(&harness.rust.contents).expect("generated source parses");
    let module = parsed
        .items
        .iter()
        .find_map(|item| match item {
            syn::Item::Mod(module) => module.content.as_ref().map(|(_, items)| items),
            _ => None,
        })
        .expect("generated proof module");
    let oracle_items = module
        .iter()
        .filter(|item| !matches!(item, syn::Item::Fn(function) if function.sig.ident == harness.identity.harness_symbol.as_str()))
        .collect::<Vec<_>>();
    assert!(oracle_items
        .iter()
        .any(|item| matches!(item, syn::Item::Struct(value) if value.ident == "CgObjectState")));
    assert!(oracle_items
        .iter()
        .any(|item| matches!(item, syn::Item::Enum(value) if value.ident == "ClauseEvaluation")));
    assert!(oracle_items
        .iter()
        .any(|item| matches!(item, syn::Item::Fn(value) if value.sig.ident == "oracle_clause")));
    let oracle_source = oracle_items
        .iter()
        .map(quote::ToTokens::to_token_stream)
        .map(|tokens| tokens.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let count = cases.len();
    let case_source = cases
        .iter()
        .map(|(items, length, _)| format!("([{}, {}, {}], {length})", items[0], items[1], items[2]))
        .collect::<Vec<_>>()
        .join(", ");
    let scratch = TemporaryDirectory::new("ir1091-native-clause-equivalence");
    let program = format!(
        "mod generated {{ {oracle_source}\n pub fn observations() -> [bool; {count}] {{\n  let cases: [([i64; 3], i64); {count}] = [{case_source}];\n  cases.map(|(items, len)| {{\n    let values = items[..usize::try_from(len).expect(\"admitted length\")].iter().copied().map(|item| filament_exact::Value::Integer(filament_exact::Integer::from(item))).collect();\n    let execution = Execution {{ bounds: filament_exact::Bounds::new(filament_exact::ValueLimits {{ integer_bits: 64, decimal_digits: 64, scale_expansion: 64, text_input_bytes: 1024, text_scalars: 1024, normalized_scalars: 1024, unit_edges: 16, value_occurrences: 1024 }}, filament_exact::Cancel::new()), storage: filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, u64::MAX), builder: filament_exact::StorageBudget::new(filament_exact::StorageClass::Builder, u64::MAX) }};\n    let field_0 = completed(filament_exact::build_typed_prestate(&type_field_0(&execution).expect(\"collection type\"), values, &execution.bounds, &execution.storage, Some(&mut |_: &filament_exact::ValueType, _: &filament_exact::Value| Ok(())))).expect(\"selected exact prestate\");\n    let field_1 = completed(filament_exact::build_typed_prestate(&type_field_1(&execution).expect(\"collection type\"), Vec::new(), &execution.bounds, &execution.storage, Some(&mut |_: &filament_exact::ValueType, _: &filament_exact::Value| Ok(())))).expect(\"unread exact prestate\");\n    let state = CgObjectState {{ field_0, field_1 }};\n    match oracle_clause(&execution, &state, &state) {{ ClauseEvaluation::Completed(value) => value, _ => panic!(\"generated clause did not complete\") }}\n  }})\n }} }}\nfn main() {{ for value in generated::observations() {{ println!(\"{{value}}\"); }} }}\n"
    );
    let source = scratch.path.join("oracle.rs");
    let executable = scratch.path.join("oracle");
    fs::write(&source, program).expect("write generated oracle driver");
    let exact = super::native_driver_artifacts::dependency("filament_exact");
    let mut compiler = Command::new("rustc");
    super::native_driver_artifacts::compiler(&mut compiler);
    let compile = compiler
        .args(["--edition=2021", "-o"])
        .arg(&executable)
        .arg(&source)
        .arg("--extern")
        .arg(format!("filament_exact={}", exact.display()));
    for path in super::native_driver_artifacts::dependency_search_paths() {
        compile
            .arg("-L")
            .arg(format!("dependency={}", path.display()));
    }
    let compile = compile.output().expect("launch rustc");
    assert!(
        compile.status.success(),
        "generated oracle compiles: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&executable)
        .output()
        .expect("run generated oracle");
    assert!(
        run.status.success(),
        "generated oracle runs: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let generated = String::from_utf8(run.stdout).expect("Boolean output");
    let generated = generated
        .lines()
        .map(str::parse::<bool>)
        .collect::<Result<Vec<_>, _>>()
        .expect("Boolean output lines");
    assert_eq!(generated.len(), count);
    for (index, (draw, length, expected)) in cases.iter().enumerate() {
        let items = &draw[..usize::try_from(*length).expect("bounded collection length")];
        let native = native_collection_precondition(fixture, items, replay_scalar_limits());
        assert!(
            matches!(&native, ClauseEvaluation::Completed(value) if value == expected),
            "native clause at {items:?}: {native:?}"
        );
        assert_eq!(
            generated[index], *expected,
            "generated and native clauses agree at {items:?}"
        );
    }
}

#[trace("FR-015-AC-96", "FR-015-AC-99", "TC-025")]
#[test]
fn collection_precondition_generated_oracle_agrees_with_native_clause_evaluation() {
    let fixture = precondition_collection_fixture("exists(item in self.items: item = 3)");
    assert_collection_precondition_equivalence(
        &fixture,
        &[
            ([0, 1, 0], 2, false),
            ([2, 3, 0], 2, true),
            ([0, 1, 3], 2, false),
            ([0, 1, 3], 3, true),
        ],
    );

    let refused = native_collection_precondition(&fixture, &[3, 3], replay_scalar_limits());
    assert!(
        matches!(
            &refused,
            ClauseEvaluation::Refused(ClauseRefusal::Coded {
                code: "invalid_runtime_input",
                cause: "duplicate-member",
                ..
            })
        ),
        "{refused:?}"
    );

    let mut wide_document = model_document_with_step();
    let node = wide_document["types"]
        .as_array_mut()
        .expect("model types")
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .expect("selected node");
    let items = node["fields"]
        .as_array_mut()
        .expect("model fields")
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .expect("selected field");
    items["multiplicity"]["lower"] = json!(2);
    items["multiplicity"]["unique"] = json!(true);
    let small_int = wide_document["types"]
        .as_array_mut()
        .expect("model types")
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .expect("selected integer type");
    small_int["constraints"][0]["operands"]["value"] = json!(i64::MIN.to_string());
    small_int["constraints"][1]["operands"]["value"] = json!(i64::MAX.to_string());
    let wide =
        precondition_fixture_with_model(wide_document, "exists(item in self.items: item = 3)");
    let wide_harness = precondition_collection_harness(&wide);
    assert_eq!(
        wide_harness
            .identity
            .collection_precondition
            .as_ref()
            .expect("wide collection identity")
            .collection
            .as_ref()
            .unwrap()
            .element,
        CollectionElementIdentity::Integer {
            minimum: i64::MIN,
            maximum: i64::MAX,
        }
    );
    assert_collection_precondition_equivalence(
        &wide,
        &[
            ([i64::MIN, i64::MAX, 0], 2, false),
            ([4_294_967_299_i64, 0, 1], 2, false),
            ([i64::MIN, 3, i64::MAX], 2, true),
            ([i64::MAX, 3, i64::MIN], 3, true),
        ],
    );
}

#[trace("FR-015-AC-99", "FR-029-AC-11", "TC-025", "TC-040")]
#[test]
fn collection_totality_playback_binds_the_generated_assertion_in_the_default_lane() {
    let fixture = precondition_collection_fixture("forall(item in self.items: item >= 0)");
    let harness = precondition_collection_harness(&fixture);
    let entries = [2_i64, 0, 1, 0, 0, 0, 0]
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let bytes = if index >= 5 {
                vec![u8::try_from(*value).unwrap()]
            } else {
                value.to_le_bytes().to_vec()
            };
            let bytes = bytes
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("// {value}\nvec![{bytes}],")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let transcript = format!(
        "/// Test generated for harness `{}::{}`\n/// Check for `assertion`: \"\"the selected precondition completes a Boolean\"\"\nlet concrete_vals: Vec<Vec<u8>> = vec![\n{entries}\n];",
        harness.identity.module_symbol.as_str(),
        harness.identity.harness_symbol.as_str(),
    );
    let limits = filament_contract_codegen::WitnessDecodeLimits {
        bytes: 4096,
        values: 7,
    };
    let playback = filament_contract_codegen::parse_assertion_playback(
        &transcript,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("synthetic Kani playback parses");
    let (witness, settlement) = settle_collection_falsification(&harness, &playback, limits)
        .expect("the bound assertion and typed receiver settle");
    assert_eq!(
        witness,
        vec![
            (
                "self.items".to_owned(),
                WitnessValue::OrderedSet(vec![WitnessValue::Integer(0), WitnessValue::Integer(1)])
            ),
            ("self.flags".to_owned(), WitnessValue::Sequence(Vec::new())),
        ]
    );
    assert!(matches!(
        settlement,
        filament_contract_codegen::ReplaySettlement::CgDefect
    ));
    let changed = transcript.replace(
        "the selected precondition completes a Boolean",
        "a different assertion",
    );
    let playback = filament_contract_codegen::parse_assertion_playback(
        &changed,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("the different assertion still parses");
    let error = settle_collection_falsification(&harness, &playback, limits)
        .expect_err("a different assertion is no totality witness");
    assert_eq!(error.code, "cg_witness_assertion_mismatch");
    assert!(matches!(
        filament_contract_codegen::ReplaySettlement::from(&error),
        filament_contract_codegen::ReplaySettlement::CgDefect
    ));
}

#[trace(
    "FR-015-AC-7",
    "FR-015-AC-53",
    "FR-015-AC-96",
    "FR-015-AC-99",
    "TC-025"
)]
#[test]
fn precondition_collection_source_is_admitted() {
    let fixture = precondition_collection_fixture("forall(item in self.items: item >= 0)");
    assert_eq!(
        fixture
            .package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view())))
            .unwrap()
            .semantic_form
            .as_ref(),
        "state_clause"
    );
    let clause = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let harness = precondition_collection_harness(&fixture);
    let marker = harness
        .identity
        .collection_precondition
        .as_ref()
        .expect("typed collection precondition identity");
    assert_eq!(marker.collection.as_ref().unwrap().function_id, clause);
    assert_eq!(
        marker.collection.as_ref().unwrap().collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert!(harness
        .rust
        .contents
        .contains("kani::assume(item != field_0_items[prior as usize]);"));
    assert!(harness
        .rust
        .contents
        .contains("let outcome = oracle_clause(&execution, &pre, &pre);"));
    assert!(harness
        .rust
        .contents
        .contains("ClauseEvaluation::Completed(_)"));
    assert!(!harness.rust.contents.contains("assert!(claim,"));
    assert_eq!(harness.rust.contents.matches("kani::cover!").count(), 1);
    assert!(harness
        .rust
        .contents
        .lines()
        .nth(usize::try_from(marker.totality_assertion_line - 1).unwrap())
        .unwrap()
        .contains("assert!(matches!(outcome, ClauseEvaluation::Completed(_))"));

    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap()
        .node_id
        .clone();
    let standalone = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &clause,
        node_id: &quantifier,
    };
    let refused = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&standalone),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("valid request");
    let KaniObligationOutcome::Emitted {
        collection_harnesses,
        records,
        ..
    } = refused
    else {
        panic!("unsupported collection claim retains its item record");
    };
    assert!(collection_harnesses.is_empty());
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered { .. }
        }
    ));
}

#[trace("FR-015-AC-96", "FR-015-AC-99", "TC-025")]
#[test]
fn precondition_collection_source_controls_quantifier_element_and_census() {
    let exists = precondition_collection_fixture("exists(item in self.items: item = 3)");
    let exists_harness = precondition_collection_harness(&exists);
    // `exists` starts false and stops at the first element that makes it true.
    assert!(exists_harness.rust.contents.contains(
        "let mut answer = false; for item in collection(&state.field_0).elements() { execution.bounds.poll()?;"
    ));
    assert!(exists_harness
        .rust
        .contents
        .contains("answer = !false; break;"));
    assert_eq!(
        exists_harness
            .identity
            .collection_precondition
            .as_ref()
            .unwrap()
            .collection
            .as_ref()
            .unwrap()
            .quantifier_operation,
        "filament.op.collection.exists"
    );

    let boolean = precondition_fixture_with_model(
        model_document_with_step(),
        "forall(flag in self.flags: flag != false)",
    );
    let boolean_harness = precondition_collection_harness(&boolean);
    assert_eq!(
        boolean_harness
            .identity
            .collection_precondition
            .as_ref()
            .unwrap()
            .collection
            .as_ref()
            .unwrap()
            .element,
        CollectionElementIdentity::Boolean
    );
    assert!(boolean_harness
        .rust
        .contents
        .contains("let field_1_items: [bool; 2] = kani::any();"));

    let required = [ProofDependencyRequest {
        proof_id: "upstream-proof",
        kind: ProofDependencyKind::Required,
        state: ProofDependencyState::Missing,
        original_path: None,
        replacement_path: None,
    }];
    let outcome = precondition_collection_outcome(&exists, 8, Some(&required));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("valid dependency census emits the clause");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one clause");
    };
    assert_eq!(harness.identity.dependencies.len(), 1);
    assert_eq!(harness.identity.dependencies[0].proof_id, "upstream-proof");
    assert_eq!(harness.identity.readiness, ProofReadiness::Incomplete);
    assert!(harness.record.contents.contains("upstream-proof"));
    let invalid = [ProofDependencyRequest {
        kind: ProofDependencyKind::Assumed,
        state: ProofDependencyState::Assumed,
        ..required[0]
    }];
    let rejected = precondition_collection_outcome(&exists, 8, Some(&invalid));
    let KaniObligationOutcome::Rejected { records } = rejected else {
        panic!("invalid dependency census exposes no collection precondition harness");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::InvalidRequest {
            reason: InvalidObligationItem::NonRequiredProofDependency { index: 0 }
        }
    ));
}

#[trace("FR-015-AC-96", "FR-015-AC-101", "TC-025")]
#[test]
fn precondition_collection_source_refusals_emit_no_harness() {
    let fixture = precondition_collection_fixture("forall(item in self.items: item >= 0)");
    let outcome = precondition_collection_outcome(&fixture, 2, None);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("insufficient unwind settles per item");
    };
    assert!(v2_clause_harnesses.is_empty() && collection_harnesses.is_empty());
    assert!(matches!(&records[0].disposition, ObligationDisposition::Unsupported {
        reason: UnsupportedObligation::CollectionClaimNotRendered {
            reason: filament_contract_codegen::CollectionUnsupportedReason::UnwindBelowCollectionBound { .. }, ..
        }
    }));

    let mut unbounded = model_document_with_step();
    let node = unbounded["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]
        .as_object_mut()
        .unwrap()
        .remove("upper");
    let unbounded =
        precondition_fixture_with_model(unbounded, "forall(item in self.items: item >= 0)");
    let outcome = precondition_collection_outcome(&unbounded, 8, None);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("requires bound disposition");
    };
    assert!(v2_clause_harnesses.is_empty());
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::RequiresBound { .. }
    ));

    let conjunct = precondition_fixture_with_model(
        model_document_with_step(),
        "forall(item in self.items: item >= 0) and true",
    );
    let outcome = precondition_collection_outcome(&conjunct, 8, None);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("supported complete conjunction");
    };
    assert_eq!(v2_clause_harnesses.len(), 1);
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));

    let mut extra_parameter = model_document_with_step();
    let node = extra_parameter["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let parameter_id = format!("{NODE_ID}/step/limit");
    node["operations"][0]["params"] = json!([{
        "identity": parameter_id,
        "name": "limit",
        "typeRef": SMALL_ID,
        "presence": "required",
        "nullable": false,
        "defaultKind": "none",
        "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true},
        "origin": {"generated": {
            "generatorIdentity": format!("{NODE_ID}/step/limit"),
            "generatorVersion": "1.0.0",
            "inputIdentities": [format!("{NODE_ID}/step/limit")]
        }}
    }]);
    let extra_parameter =
        precondition_fixture_with_model(extra_parameter, "forall(item in self.items: item >= 0)");
    let outcome = precondition_collection_outcome(&extra_parameter, 8, None);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("bounded operation parameter has an exact draw");
    };
    assert_eq!(v2_clause_harnesses.len(), 1);
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));

    let mut unsupported = model_document_with_step();
    let node = unsupported["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["typeRef"] = json!(NODE_ID);
    let unsupported =
        precondition_fixture_with_model(unsupported, "forall(item in self.items: true)");
    let outcome = precondition_collection_outcome(&unsupported, 8, None);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("reference element is an unsupported item");
    };
    assert!(v2_clause_harnesses.is_empty());
    assert!(matches!(
        &records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedFieldType,
                ..
            }
        }
    ));
}

#[trace(
    "FR-015-AC-7",
    "FR-015-AC-53",
    "FR-015-AC-99",
    "FR-017-AC-61",
    "FR-029-AC-11",
    "TC-025",
    "TC-027",
    "TC-040"
)]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn real_kani_collection_precondition_distinguishes_totality_from_satisfiability() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let run = |body: &str, label: &str| {
        let fixture = precondition_collection_fixture(body);
        let harness = precondition_collection_harness(&fixture);
        let scratch = TemporaryDirectory::new(label);
        fs::write(scratch.path.join("src/lib.rs"), &harness.rust.contents)
            .expect("stage the sealed source byte for byte");
        write_manifest(
            &scratch.path,
            &format!(
                "[package]\nname = \"generated-kani-precondition\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
                runtime_dependency(&["exact"]),
                filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
            ),
        );
        fs::write(
            scratch.path.join("build.rs"),
            "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
        )
        .expect("allow Kani's generated cfg");
        let cancel = filament_exact::Cancel::new();
        execute_kani_obligation(&KaniExecutionRequest {
            cancel: &cancel,
            installation: &installation,
            harness: KaniExecutableHarness::from(&harness),
            crate_directory: &scratch.path,
            target_directory: &PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join("kani-collection-precondition"),
            home_directory: None,
        })
        .unwrap_or_else(|refusal| panic!("{label}: {refusal}"))
    };
    let healthy = run(
        "forall(item in self.items: item >= 0)",
        "kani-collection-precondition-healthy",
    );
    assert_eq!(healthy.outcome, KaniRunOutcome::Verified, "{healthy:?}");
    assert!(healthy.checks.iter().any(|check| {
        check.status == filament_contract_codegen::KaniCheckStatus::Success
            && check.class
                == filament_contract_codegen::KaniCheckClass::from("assertion".to_owned())
    }));

    let impossible = run(
        "forall(item in self.items: item = 0)",
        "kani-collection-precondition-impossible",
    );
    assert!(
        matches!(impossible.outcome, KaniRunOutcome::CoverUnsatisfied { .. }),
        "{impossible:?}"
    );

    let fixture = precondition_collection_fixture("forall(item in self.items: item >= 0)");
    let harness = precondition_collection_harness(&fixture);
    for variant in ["Undefined", "Refused", "Incomplete"] {
        let original = "ClauseEvaluation::Completed(claim)";
        assert_eq!(harness.rust.contents.matches(original).count(), 1);
        let mutated =
            harness
                .rust
                .contents
                .replacen(original, &format!("ClauseEvaluation::{variant}"), 1);
        let scratch = TemporaryDirectory::new(&format!("kani-collection-precondition-{variant}"));
        fs::write(scratch.path.join("src/lib.rs"), mutated)
            .expect("stage a single oracle mutation");
        write_manifest(
            &scratch.path,
            &format!(
                "[package]\nname = \"generated-kani-precondition-mutant\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
                runtime_dependency(&["exact"]),
                filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
            ),
        );
        fs::write(
            scratch.path.join("build.rs"),
            "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
        )
        .expect("allow Kani's generated cfg");
        let report_path = scratch.path.join("report.json");
        let mut command = Command::new("cargo");
        command
            .arg("kani")
            .args(&harness.identity.witness_options)
            .args(["-Z", "unstable-options", "--export-json"])
            .arg(&report_path)
            .env(
                "CARGO_TARGET_DIR",
                PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("kani-collection-precondition"),
            )
            .current_dir(&scratch.path);
        let output = filament_contract_codegen::kani::run::run_installed_control(
            command,
            harness.identity.ceilings.wall_clock,
            Some(harness.identity.ceilings.memory_bytes),
        )
        .expect("run the oracle mutant under an enforced memory scope");
        eprintln!(
            "{variant} applied memory ceiling={} bytes, observation={:?}",
            output.memory_ceiling, output.memory
        );
        let transcript = output.streams.merged_text();
        let report = fs::read(&report_path).expect("Kani exports the mutant report");
        let classified = classify_kani_run(
            output.exit_code == 0,
            Some(&report),
            select_counterexample(&transcript, None),
            Some(filament_contract_codegen::ObligationKind::Precondition),
        )
        .unwrap_or_else(|refusal| panic!("{variant}: Kani refused the report: {refusal:?}"));
        let KaniRunOutcome::Falsified { counterexample } = &classified.outcome else {
            panic!("{variant}: mutated oracle must falsify totality: {classified:?}\n{transcript}");
        };
        let playback = filament_contract_codegen::parse_assertion_playback(
            counterexample,
            "collection precondition",
            variant,
            64 * 1024,
            7,
        )
        .expect("Kani's bound totality assertion has one concrete playback");
        let (decoded, settlement) = settle_collection_falsification(
            &harness,
            &playback,
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: 64 * 1024,
                values: 7,
            },
        )
        .expect("collection receiver witness is in its admitted domain");
        let [(field, WitnessValue::OrderedSet(items)), (other, WitnessValue::Sequence(flags))] =
            decoded.as_slice()
        else {
            panic!("{variant}: expected the whole typed receiver witness: {decoded:?}");
        };
        assert_eq!(field, "self.items");
        assert_eq!(other, "self.flags");
        assert!(
            flags.len() <= 2
                && flags
                    .iter()
                    .all(|value| matches!(value, WitnessValue::Boolean(_)))
        );
        assert!((2..=3).contains(&items.len()));
        assert!(items
            .iter()
            .all(|item| matches!(item, WitnessValue::Integer(0..=3))));
        assert_ne!(items[0], items[1]);
        let mut evidence = healthy.clone();
        evidence.outcome = classified.outcome.clone();
        evidence.success_checks = classified.success_checks;
        evidence.checks = classified.checks.clone();
        crate::assert_terminal_value_eq!(
            run_terminal_value(&evidence, Some(settlement)).expect("typed settlement maps"),
            fsl_replay::TerminalValue::Failed,
            "{variant}: a totality mutant is a CG defect, not a contract refutation"
        );
        let wrong_assertion = counterexample.replacen(
            "the selected precondition completes a Boolean",
            "a different assertion",
            1,
        );
        assert_ne!(wrong_assertion, counterexample.as_str());
        let wrong_playback = filament_contract_codegen::parse_assertion_playback(
            &wrong_assertion,
            "collection precondition",
            variant,
            64 * 1024,
            7,
        )
        .expect("mutated assertion text remains a valid playback");
        let decode_error = settle_collection_falsification(
            &harness,
            &wrong_playback,
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: 64 * 1024,
                values: 7,
            },
        )
        .unwrap_err();
        assert_eq!(decode_error.code, "cg_witness_assertion_mismatch");
        crate::assert_terminal_value_eq!(
            run_terminal_value(&evidence, Some((&decode_error).into()))
                .expect("a typed decode refusal settles the falsified run"),
            fsl_replay::TerminalValue::Failed
        );
    }
}

#[trace("FR-015-AC-96", "FR-015-AC-97", "TC-025")]
#[test]
fn unsupported_set_form_precedes_unique_capacity_refusal() {
    let mut document = ordered_set_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["ordered"] = json!(false);
    items["multiplicity"]["upper"] = json!(5);
    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 0)");
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = collection_item_outcome(&fixture, "filament.op.collection.forall", 8)
    else {
        panic!("unsupported form settles per item");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedFieldType,
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn nonunique_boolean_sequence_keeps_maximum_above_unique_capacity() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let flags = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("flags"))
        .unwrap();
    flags["multiplicity"]["upper"] = json!(3);
    let fixture = emitted_from_document_and_body(
        document,
        "forall(flag in deref(input).flags: flag != false)",
    );
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::Sequence
    );
    assert_eq!(harness.identity.maximum_length, 3);
    assert!(harness
        .rust
        .contents
        .contains("let selected_flags: [bool; 3] = kani::any();"));
    assert!(!harness.rust.contents.contains("for prior in 0..index"));
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn admitted_full_width_integer_ordered_set_retains_its_domain() {
    let mut document = ordered_set_document();
    let small_int = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .unwrap();
    small_int["constraints"][0]["operands"]["value"] = json!(i64::MIN.to_string());
    small_int["constraints"][1]["operands"]["value"] = json!(i64::MAX.to_string());

    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 0)");
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert_eq!(
        (
            harness.identity.minimum_length,
            harness.identity.maximum_length
        ),
        (0, 3)
    );
    assert_eq!(
        harness.identity.element,
        CollectionElementIdentity::Integer {
            minimum: i64::MIN,
            maximum: i64::MAX,
        }
    );
    assert!(harness.rust.contents.contains(&format!(
        "kani::assume(item >= {} && item <= {});",
        i64::MIN,
        i64::MAX
    )));
    assert!(harness.rust.contents.contains("for prior in 0..index"));
}

#[trace("FR-015-AC-96", "FR-015-AC-101", "TC-025")]
#[test]
fn admitted_unrepresentable_element_endpoint_precedes_unique_capacity() {
    let mut document = ordered_set_document();
    let small_int = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .unwrap();
    small_int["constraints"][0]["operands"]["value"] = json!(i64::MAX.to_string());
    small_int["constraints"][1]["operands"]["value"] =
        json!((i128::from(i64::MAX) + 1).to_string());

    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 0)");
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = collection_item_outcome(&fixture, "filament.op.collection.forall", 8)
    else {
        panic!("the unrepresentable endpoint settles per item");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::DomainNotRepresentableInI64,
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn feasible_ordered_set_emits_symbolic_ordered_unique_slots() {
    let fixture = emitted_from_document_and_body(
        ordered_set_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert_eq!(
        (
            harness.identity.minimum_length,
            harness.identity.maximum_length
        ),
        (0, 3)
    );
    assert_eq!(
        harness.identity.element,
        CollectionElementIdentity::Integer {
            minimum: 0,
            maximum: 3,
        }
    );
    let source = &harness.rust.contents;
    assert!(source.contains("let selected_items_len: i64 = kani::any();"));
    assert!(source.contains("let selected_items: [i64; 3] = kani::any();"));
    assert!(source.contains("selected_items_len >= 0 && selected_items_len <= 3"));
    assert!(source.contains("item >= 0 && item <= 3"));
    assert!(source.contains("for prior in 0..index"));
    assert!(source.contains("kani::assume(item != selected_items[prior as usize]);"));
    assert!(source.contains("selected_items[index as usize]"));
    assert!(source.contains("(0..selected_items_len).all(|index|"));

    let sequence = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let sequence_harness = collection_harness(&sequence, "filament.op.collection.forall");
    assert_eq!(
        sequence_harness.identity.collection_kind,
        CollectionKindIdentity::Sequence
    );
    assert_ne!(harness.identity, sequence_harness.identity);
    assert!(!sequence_harness
        .rust
        .contents
        .contains("for prior in 0..index"));
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn boolean_ordered_set_keeps_both_values_and_distinct_active_slots() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let flags = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("flags"))
        .unwrap();
    flags["multiplicity"]["unique"] = json!(true);
    let fixture = emitted_from_document_and_body(
        document,
        "forall(flag in deref(input).flags: flag != false)",
    );
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(
        harness.identity.collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert_eq!(harness.identity.maximum_length, 2);
    assert_eq!(harness.identity.element, CollectionElementIdentity::Boolean);
    let source = &harness.rust.contents;
    assert!(source.contains("let selected_flags: [bool; 2] = kani::any();"));
    assert!(source.contains("kani::assume(item != selected_flags[prior as usize]);"));
    assert!(source.contains("let item = selected_flags[index as usize];"));
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn integer_ordered_set_at_distinct_capacity_keeps_its_declared_maximum() {
    let mut document = ordered_set_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["upper"] = json!(4);
    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 0)");
    let harness = collection_harness(&fixture, "filament.op.collection.forall");
    assert_eq!(harness.identity.maximum_length, 4);
    assert!(harness
        .rust
        .contents
        .contains("let selected_items: [i64; 4] = kani::any();"));
    assert!(harness
        .rust
        .contents
        .contains("kani::assume(item != selected_items[prior as usize]);"));
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn ordered_set_over_capacity_names_the_exact_capacity_without_a_harness() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["unique"] = json!(true);
    let element = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(SMALL_ID))
        .unwrap();
    element["constraints"][1]["operands"]["value"] = json!("1");
    assert_ordered_set_capacity_refusal(
        document,
        "items",
        "forall(item in deref(input).items: item >= 0)",
        2,
        3,
    );
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
fn boolean_ordered_set_minimum_above_capacity_is_refused() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let flags = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("flags"))
        .unwrap();
    flags["multiplicity"]["unique"] = json!(true);
    flags["multiplicity"]["lower"] = json!(3);
    flags["multiplicity"]["upper"] = json!(3);
    // A unique Boolean set can hold two distinct values, so a minimum of three is infeasible. The
    // public strict reader refuses that shape before any package exists, so no obligation item and
    // no harness can be reached (the CG capacity refusal is exercised by the integer set above).
    let refusal = try_emitted_from_document_and_body(
        document,
        "forall(flag in deref(input).flags: flag != false)",
    )
    .err()
    .expect("a unique Boolean set with minimum three is not admitted");
    assert!(
        refusal.contains("IllTyped") && refusal.contains("OperatorIneligible"),
        "the reader refuses the infeasible set as an ineligible operator: {refusal}"
    );
}

fn assert_ordered_set_capacity_refusal(
    document: Value,
    field_name: &str,
    body: &str,
    capacity: u64,
    declared_maximum: u64,
) {
    let fixture = emitted_from_document_and_body(document, body);
    assert!(matches!(
        fixture.fields.field(field_name).unwrap().member_type(),
        Some(CheckedMemberType::Collection {
            kind: filament_contract_model::CheckedCollectionKind::OrderedSet,
            ..
        })
    ));
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap()
    else {
        panic!("the unsupported collection shape settles per item");
    };
    assert_eq!(records.len(), 1);
    assert!(matches!(
        &records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason: filament_contract_codegen::CollectionUnsupportedReason::UniqueElementCapacityExceeded {
                    capacity: actual_capacity,
                    declared_maximum: actual_maximum,
                },
                ..
            }
        } if *actual_capacity == capacity && *actual_maximum == declared_maximum
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-97", "FR-015-AC-102", "TC-025")]
#[test]
fn unsupported_collection_predicate_is_refused_without_harness() {
    let fixture = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item > 0)",
    );
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap()
    else {
        panic!("an unsupported predicate is an item disposition");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-101", "TC-025")]
#[test]
fn collection_domain_larger_than_the_request_memory_ceiling_is_refused_without_harness() {
    let fixture = emitted();
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap()
        .node_id
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier,
    };
    let ceilings =
        crate::common::proof_ceilings::proof_ceilings_with_wall_clock(Duration::from_secs(600));
    let request = KaniObligationRequest {
        ceilings: ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(31).unwrap(),
            ..ceilings
        },
        items: std::slice::from_ref(&item),
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(crate::generation_context::generation_context!(), &request)
        .unwrap()
    else {
        panic!("resource refusal is settled per item");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason: filament_contract_codegen::CollectionUnsupportedReason::SymbolicDomainExceedsMemoryCeiling {
                    minimum_required_bytes: 32,
                    ceiling_bytes: 31,
                },
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-101", "TC-025")]
#[test]
fn canonical_model_wire_rejects_cardinality_above_i64() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["upper"] = json!(i64::MAX as u64 + 1);
    let error = filament_canonical::to_vec(&document, filament_canonical::Limits::new(1 << 20))
        .expect_err("the canonical model wire admits only signed-i64 magnitudes");
    let error = format!("{error:?}");
    assert!(error.contains("IntegerMagnitudeAboveMaximum"), "{error}");
    assert!(error.contains("9223372036854775808"), "{error}");
}

#[trace("FR-015-AC-97", "FR-015-AC-102", "TC-025")]
#[test]
fn fsl_admitted_collection_without_an_upper_bound_requires_bound_without_harness() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["lower"] = json!(0);
    items["multiplicity"]
        .as_object_mut()
        .unwrap()
        .remove("upper");
    let fixture = try_emitted_from_document_and_body(
        document,
        "forall(item in deref(input).items: item >= 0)",
    )
    .expect("FSL admits an optional lower bound when the minimum is zero");
    assert!(matches!(
        fixture.fields.field("items").unwrap().member_type(),
        Some(CheckedMemberType::Collection { bounds: None, .. })
    ));
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap();
    let projected_type = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.record.project"))
        .unwrap()
        .semantic_type
        .clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier.node_id,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("a missing maximum settles per item")
    else {
        panic!("requires-bound is an ordinary disposition");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::RequiresBound { ref unbounded_type }
            if unbounded_type == &projected_type
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-97", "TC-025")]
#[test]
fn unbounded_sequence_of_reference_elements_is_unsupported_not_requires_bound() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["typeRef"] = json!(NODE_ID);
    items["multiplicity"]
        .as_object_mut()
        .unwrap()
        .remove("upper");
    let fixture =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: true)");
    assert!(matches!(
        fixture.fields.field("items").unwrap().member_type(),
        Some(CheckedMemberType::Collection {
            element,
            bounds: None,
            ..
        }) if matches!(element.as_ref(), CheckedMemberType::Reference(_))
    ));
    let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 8);
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("unsupported member element is an item refusal");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedFieldType,
                ..
            }
        }
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-97", "TC-025")]
#[test]
fn fsl_rejects_a_missing_upper_bound_with_a_positive_minimum() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["lower"] = json!(1);
    items["multiplicity"]
        .as_object_mut()
        .unwrap()
        .remove("upper");
    let error = match try_emitted_from_document_and_body(
        document,
        "forall(item in deref(input).items: item >= 0)",
    ) {
        Ok(_) => panic!("a positive minimum requires an authored finite upper bound"),
        Err(error) => error,
    };
    assert!(error.contains("UnknownRequiredFeature"), "{error}");
    assert!(error.contains("Node/items"), "{error}");
}

#[trace("FR-015-AC-97", "FR-015-AC-102", "TC-025")]
#[test]
fn finite_sequence_of_unbounded_integer_elements_requires_bound_when_fsl_admits_it() {
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["typeRef"] = json!("ix://filament/native/Integer");
    let fixture = try_emitted_from_document_and_body(
        document,
        "forall(item in deref(input).items: item >= 0) and exists(item in deref(input).items: item = 2)",
    )
    .unwrap_or_else(|error| panic!("FSL/IR unbounded element source route: {error}"));
    assert!(matches!(
        fixture.fields.field("items").unwrap().member_type(),
        Some(CheckedMemberType::Collection {
            element,
            bounds: Some((0, 3)),
            ..
        }) if matches!(element.as_ref(), CheckedMemberType::Integer)
    ));
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .unwrap()
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .unwrap();
    let projection = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.record.project"))
        .unwrap();
    let collection_type = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == projection.semantic_type)
        .unwrap();
    let sequence_type = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == collection_type.semantic_type)
        .unwrap();
    let CheckedTerm::Aggregate { members, .. } = &sequence_type.body else {
        panic!("sequence type has a typed element member");
    };
    let Some(CheckedTerm::Reference {
        target: element_type,
    }) = members.first()
    else {
        panic!("sequence type element references its type");
    };
    let element_type = element_type.clone();
    let item = ObligationItem::CollectionClaim {
        package: &fixture.package,
        function_id: &function_id,
        node_id: &quantifier.node_id,
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap()
    else {
        panic!("the element RequiresBound settles per item");
    };
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::RequiresBound { ref unbounded_type }
            if unbounded_type == &element_type
    ));
    assert!(collection_harnesses.is_empty());
}

#[trace("FR-015-AC-97", "TC-025")]
#[test]
fn bounded_sequences_of_string_uuid_and_timestamp_require_element_bounds() {
    for (type_ref, expected, semantic_form) in [
        ("ix://filament/native/String", "string", "string"),
        ("ix://filament/native/UUID", "uuid", "uuid"),
        ("ix://filament/native/Timestamp", "timestamp", "timestamp"),
    ] {
        let mut document = model_document();
        let node = document["types"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
            .unwrap();
        let items = node["fields"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
            .unwrap();
        items["typeRef"] = json!(type_ref);
        let fixture = try_emitted_from_document_and_body(
            document,
            "forall(item in deref(input).items: true)",
        )
        .unwrap_or_else(|error| panic!("FSL admits Sequence<{expected}>: {error}"));
        let CheckedMemberType::Collection { element, .. } = fixture
            .fields
            .field("items")
            .unwrap()
            .member_type()
            .expect("admitted collection member")
        else {
            panic!("model field remains a collection");
        };
        assert!(matches!(
            (expected, element.as_ref()),
            ("string", CheckedMemberType::String)
                | ("uuid", CheckedMemberType::Uuid)
                | ("timestamp", CheckedMemberType::Timestamp)
        ));
        let outcome = collection_item_outcome(&fixture, "filament.op.collection.forall", 4);
        let KaniObligationOutcome::Emitted {
            records,
            collection_harnesses,
            ..
        } = outcome
        else {
            panic!("missing element bound is an item disposition");
        };
        let element_type = fixture
            .package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "scalar_type"
                    && node.semantic_form.as_ref() == semantic_form
            })
            .expect("exact admitted element type node")
            .node_id
            .clone();
        assert!(matches!(
            records[0].disposition,
            ObligationDisposition::RequiresBound { ref unbounded_type }
                if unbounded_type == &element_type
        ));
        assert!(collection_harnesses.is_empty());
    }
}

#[trace("FR-015-AC-99", "TC-025")]
#[test]
fn native_collection_replay_evaluates_the_authored_healthy_and_mutated_functions() {
    let healthy = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let mutated = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 1)",
    );
    assert_native_collection_result(&healthy, &[1, 2], CollectionKind::Sequence, true);
    assert_native_collection_result(&mutated, &[0], CollectionKind::Sequence, false);

    let ordered_set = emitted_from_document_and_body(
        ordered_set_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    assert_native_collection_result(&ordered_set, &[0, 1], CollectionKind::OrderedSet, true);
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_state_clause_collection_claim_and_mutant() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let healthy = try_emitted_from_document_and_clause(
        ordered_set_document(),
        "invariant CollectionReady using v on M::Node at current",
        "forall(item in self.items: item >= 0)",
    )
    .expect("healthy clause is admitted");
    let healthy_harness = collection_harness(&healthy, "filament.op.collection.forall");
    assert_eq!(
        run_collection_kani(&installation, &healthy_harness, "state-clause-healthy").outcome,
        KaniRunOutcome::Verified
    );

    let mutant = try_emitted_from_document_and_clause(
        ordered_set_document(),
        "invariant CollectionReady using v on M::Node at current",
        "forall(item in self.items: item >= 1)",
    )
    .expect("mutated clause is admitted");
    let mutant_harness = collection_harness(&mutant, "filament.op.collection.forall");
    assert_ne!(healthy_harness.identity, mutant_harness.identity);
    let evidence = run_collection_kani(&installation, &mutant_harness, "state-clause-mutant");
    let KaniRunOutcome::Falsified { counterexample } = evidence.outcome else {
        panic!("the source-authored state-clause mutant must falsify: {evidence:?}");
    };
    let values = collection_playback_values(&counterexample);
    assert!(values.contains(&0));
    for (index, value) in values.iter().enumerate() {
        assert!(!values[..index].contains(value));
    }
}

#[trace("FR-015-AC-99", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_collection_claim_verifies_and_mutated_claim_falsifies() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let healthy = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let healthy_harness = qualified_collection_harness(&healthy, "filament.op.collection.forall");
    let healthy_evidence = run_collection_kani(&installation, &healthy_harness, "healthy");
    assert_eq!(healthy_evidence.outcome, KaniRunOutcome::Verified);
    assert_eq!(healthy_evidence.exit_code, Some(0));
    assert_eq!(
        healthy_evidence.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8)
    );
    assert_eq!(healthy_evidence.solver, healthy_harness.identity.solver);
    assert_native_collection_result(&healthy, &[1, 2], CollectionKind::Sequence, true);

    // This is a source-authored claim mutation, recompiled and admitted by FSL, then passed
    // through the same generator. Its counterexample uses the selected field's in-domain 0.
    let mutated = emitted_from_document_and_body(
        model_document(),
        "forall(item in deref(input).items: item >= 1)",
    );
    let mutated_harness = qualified_collection_harness(&mutated, "filament.op.collection.forall");
    assert_ne!(healthy_harness.identity, mutated_harness.identity);
    let mutated_evidence = run_collection_kani(&installation, &mutated_harness, "mutated");
    let KaniRunOutcome::Falsified { counterexample } = &mutated_evidence.outcome else {
        panic!("the seeded lower-threshold mutation is falsified: {mutated_evidence:?}");
    };
    assert!(counterexample.contains("kani::concrete_playback_run"));
    assert!(counterexample.contains(mutated_harness.identity.harness_symbol.as_str()));
    let values = collection_playback_values(counterexample);
    assert!(values.iter().all(|value| (0..=3).contains(value)));
    assert!(values.iter().any(|value| *value < 1));
    assert_native_collection_result(&mutated, &values, CollectionKind::Sequence, false);
    assert_ne!(mutated_evidence.exit_code, Some(0));
}

#[trace("FR-015-AC-96", "FR-015-AC-99", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_ordered_set_claim_and_mutant_keep_distinct_active_values() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let mut document = ordered_set_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let items = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("items"))
        .unwrap();
    items["multiplicity"]["lower"] = json!(2);
    let healthy = emitted_from_document_and_body(
        document.clone(),
        "forall(item in deref(input).items: item >= 0)",
    );
    let healthy_harness = qualified_collection_harness(&healthy, "filament.op.collection.forall");
    assert_eq!(
        run_collection_kani(&installation, &healthy_harness, "ordered-set-healthy").outcome,
        KaniRunOutcome::Verified
    );
    assert_native_collection_result(&healthy, &[0, 1], CollectionKind::OrderedSet, true);
    let mutant =
        emitted_from_document_and_body(document, "forall(item in deref(input).items: item >= 1)");
    let mutant_harness = qualified_collection_harness(&mutant, "filament.op.collection.forall");
    let evidence = run_collection_kani(&installation, &mutant_harness, "ordered-set-mutant");
    let KaniRunOutcome::Falsified { counterexample } = evidence.outcome else {
        panic!("the ordered-set mutant must falsify: {evidence:?}");
    };
    let values = collection_playback_values(&counterexample);
    assert!((2..=3).contains(&values.len()));
    assert!(values.contains(&0));
    for (index, value) in values.iter().enumerate() {
        assert!(
            !values[..index].contains(value),
            "the backend admitted duplicate active values"
        );
    }
    assert_native_collection_result(&mutant, &values, CollectionKind::OrderedSet, false);
}

#[trace("FR-015-AC-96", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_ordered_set_uniqueness_changes_the_verdict() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let mut document = model_document();
    let node = document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap();
    let flags = node["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("flags"))
        .unwrap();
    flags["multiplicity"]["lower"] = json!(2);
    flags["multiplicity"]["unique"] = json!(true);
    let claim = "exists(flag in deref(input).flags: flag != false)";
    let ordered_set = emitted_from_document_and_body(document.clone(), claim);
    let ordered_harness =
        qualified_collection_harness(&ordered_set, "filament.op.collection.exists");
    assert_eq!(
        ordered_harness.identity.collection_kind,
        CollectionKindIdentity::OrderedSet
    );
    assert_eq!(ordered_harness.identity.minimum_length, 2);
    assert_eq!(ordered_harness.identity.maximum_length, 2);
    let ordered_evidence = run_collection_kani(
        &installation,
        &ordered_harness,
        "ordered-set-unique-healthy",
    );
    assert_eq!(ordered_evidence.outcome, KaniRunOutcome::Verified);

    // With the same authored length and predicate, Sequence admits [false, false].
    document["types"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|ty| ty.get("identity").and_then(Value::as_str) == Some(NODE_ID))
        .unwrap()["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|field| field.get("name").and_then(Value::as_str) == Some("flags"))
        .unwrap()["multiplicity"]["unique"] = json!(false);
    let sequence = emitted_from_document_and_body(document, claim);
    let sequence_harness = qualified_collection_harness(&sequence, "filament.op.collection.exists");
    assert_eq!(
        sequence_harness.identity.collection_kind,
        CollectionKindIdentity::Sequence
    );
    assert_ne!(ordered_harness.identity, sequence_harness.identity);
    let sequence_evidence = run_collection_kani(
        &installation,
        &sequence_harness,
        "sequence-duplicate-mutant",
    );
    let KaniRunOutcome::Falsified { counterexample } = sequence_evidence.outcome else {
        panic!("the sequence must admit duplicate false values: {sequence_evidence:?}");
    };
    assert!(counterexample.contains(sequence_harness.identity.harness_symbol.as_str()));
    assert_eq!(
        collection_playback_byte_vectors(&counterexample),
        vec![i64_playback_bytes(2), vec![0], vec![0]]
    );
}

#[trace("FR-015-AC-97", "FR-015-AC-102", "TC-025")]
#[test]
fn collection_negotiation_accounts_for_each_supported_or_refused_item() {
    let fixture = emitted();
    let function_id = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            fixture
                .package
                .structural_key(&node.node_id)
                .is_some_and(|key| node_key_matches(key, fixture.function_key.view()))
        })
        .expect("the selected function exists")
        .node_id
        .clone();
    let quantifier = fixture
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| application_identity(node) == Some("filament.op.collection.forall"))
        .expect("the source forall exists")
        .node_id
        .clone();
    let bad_function = CheckedNodeId {
        package: function_id.package.clone(),
        path: vec![CheckedNodePathSegment::Name("unadmitted-function".into())],
        ordinal: 0,
    };
    let items = [
        ObligationItem::CollectionClaim {
            package: &fixture.package,
            function_id: &function_id,
            node_id: &quantifier,
        },
        ObligationItem::CollectionClaim {
            package: &fixture.package,
            function_id: &bad_function,
            node_id: &quantifier,
        },
    ];
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("each item receives an independent disposition");
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = outcome
    else {
        panic!("typed refusal must not reject a neighboring valid item");
    };
    assert_eq!(records.len(), 2);
    assert_eq!(collection_harnesses.len(), 1);
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    assert!(matches!(
        records[1].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                ..
            }
        }
    ));
}

/// Generous semantic value size ceilings for the bounded collection witness.
fn replay_scalar_limits() -> filament_exact::ValueLimits {
    filament_exact::ValueLimits {
        integer_bits: 1_000,
        decimal_digits: 1_000,
        scale_expansion: 1_000,
        text_input_bytes: 1_000,
        text_scalars: 1_000,
        normalized_scalars: 1_000,
        unit_edges: 1_000,
        value_occurrences: 1_000,
    }
}

const IF_CLAUSE: &str = "invariant CollectionReady using v on M::Node at current";

fn if_claim_harness(body: &str) -> KaniCollectionObligationHarness {
    let fixture = try_emitted_from_document_and_clause(model_document(), IF_CLAUSE, body)
        .expect("FSL emits and IR admits the collection-if clause");
    qualified_collection_harness(&fixture, "filament.op.collection.forall")
}

#[trace("FR-015-AC-155", "TC-025")]
#[test]
fn collection_element_if_lowers_to_the_direct_harness_with_one_if_per_element() {
    let harness =
        if_claim_harness("forall(item in self.items: (if item < 2 then item else 2) <= 2)");
    assert_eq!(
        harness.identity.predicate,
        CollectionPredicateIdentity::IntegerIfAtMost {
            split: 2,
            then_branch: filament_contract_codegen::CollectionIfBranch::Element,
            else_branch: filament_contract_codegen::CollectionIfBranch::Literal { value: 2 },
            bound: 2,
        }
    );
    let source = &harness.rust.contents;
    assert_eq!(
        source
            .matches("(if item < 2 { item } else { 2 }) <= 2")
            .count(),
        1,
        "{source}"
    );
    let claim = source
        .find("let claim = (0..selected_items_len).all(")
        .expect("the bounded iteration");
    let rendered = source.find("(if item < 2").expect("the rendered if");
    let assertion = source.find("assert!(claim").expect("the harness assertion");
    assert!(claim < rendered && rendered < assertion);
    assert!(source.contains("selected_items_len >= 0 && selected_items_len <= 3"));

    let mutant =
        if_claim_harness("forall(item in self.items: (if item < 2 then item else 3) <= 2)");
    assert_ne!(harness.identity, mutant.identity);
    assert!(mutant
        .rust
        .contents
        .contains("(if item < 2 { item } else { 3 }) <= 2"));
}

/// What the generator makes of one `if` element body: the predicate it keeps, or `None` when the
/// claim is recorded `unsupported` with the typed claim-shape reason and emits no harness.
fn if_claim_predicate(body: &str) -> Option<CollectionPredicateIdentity> {
    let fixture = try_emitted_from_document_and_clause(model_document(), IF_CLAUSE, body)
        .unwrap_or_else(|error| panic!("{body}: {error}"));
    let operation = if body.starts_with("exists") {
        "filament.op.collection.exists"
    } else {
        "filament.op.collection.forall"
    };
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        ..
    } = collection_item_outcome(&fixture, operation, 8)
    else {
        panic!("{body}: an item disposition");
    };
    match &records[0].disposition {
        ObligationDisposition::Supported { .. } => {
            let [harness] = collection_harnesses.as_slice() else {
                panic!("{body}: one harness");
            };
            Some(harness.identity.predicate.clone())
        }
        ObligationDisposition::Unsupported {
            reason:
                UnsupportedObligation::CollectionClaimNotRendered {
                    reason:
                        filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                    ..
                },
        } => {
            assert!(collection_harnesses.is_empty(), "{body}");
            None
        }
        other => panic!("{body}: {other:?}"),
    }
}

#[trace("FR-015-AC-155", "TC-025")]
#[test]
fn collection_element_if_accepts_exactly_the_closed_shape() {
    use filament_contract_codegen::CollectionIfBranch::{Element, Literal};
    let accepted = |split, then_branch, else_branch, bound| {
        Some(CollectionPredicateIdentity::IntegerIfAtMost {
            split,
            then_branch,
            else_branch,
            bound,
        })
    };
    for (body, expected) in [
        (
            "forall(item in self.items: (if item < 2 then item else 2) <= 2)",
            accepted(2, Element, Literal { value: 2 }, 2),
        ),
        (
            "forall(item in self.items: (if item < 2 then 1 else item) <= 3)",
            accepted(2, Literal { value: 1 }, Element, 3),
        ),
        (
            "forall(item in self.items: (if item < 2 then 0 else 1) <= 1)",
            accepted(2, Literal { value: 0 }, Literal { value: 1 }, 1),
        ),
        (
            "forall(item in self.items: (if item < 2 then item else item) <= 3)",
            accepted(2, Element, Element, 3),
        ),
        (
            "exists(item in self.items: (if item < 2 then item else 2) <= 2)",
            accepted(2, Element, Literal { value: 2 }, 2),
        ),
        // Refused: the condition.
        (
            "forall(item in self.items: (if item <= 2 then item else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item > 2 then item else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if 2 < item then item else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if 1 < 2 then item else 2) <= 2)",
            None,
        ),
        // Refused: the branches.
        (
            "forall(item in self.items: (if item < 2 then item + 1 else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item < 2 then (if item < 1 then item else 1) else 2) <= 2)",
            None,
        ),
        // Refused: the comparison and its operands.
        (
            "forall(item in self.items: (if item < 2 then item else 2) >= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item < 2 then item else 2) < 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item < 2 then item else 2) <= item)",
            None,
        ),
        (
            "forall(item in self.items: 2 >= (if item < 2 then item else 2))",
            None,
        ),
        // Refused: a negative literal is a negation, not a literal.
        (
            "forall(item in self.items: (if item < -1 then item else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item < 2 then -1 else 2) <= 2)",
            None,
        ),
        (
            "forall(item in self.items: (if item < 2 then item else 2) <= -1)",
            None,
        ),
    ] {
        assert_eq!(if_claim_predicate(body), expected, "{body}");
    }
}

#[trace("FR-015-AC-155", "TC-025")]
#[test]
fn collection_element_if_in_an_operation_precondition_is_refused_without_a_harness() {
    let fixture = precondition_collection_fixture(
        "forall(item in self.items: (if item < 2 then item else 2) <= 2)",
    );
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        collection_harnesses,
        ..
    } = precondition_collection_outcome(&fixture, 8, None)
    else {
        panic!("the operation clause settles per item");
    };
    assert!(v2_clause_harnesses.is_empty() && collection_harnesses.is_empty());
    assert!(matches!(
        &records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::UnsupportedClaimShape,
                ..
            }
        }
    ));
}

#[trace("FR-015-AC-159", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_collection_if_claim_verifies() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let healthy =
        if_claim_harness("forall(item in self.items: (if item < 2 then item else 2) <= 2)");
    let evidence = run_collection_kani(&installation, &healthy, "if-healthy");
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    assert_eq!(evidence.exit_code, Some(0));
}

#[trace("FR-015-AC-159", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through make kani-gate"]
fn tc_025_real_kani_collection_if_else_mutant_falsifies() {
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let mutant =
        if_claim_harness("forall(item in self.items: (if item < 2 then item else 3) <= 2)");
    let evidence = run_collection_kani(&installation, &mutant, "if-mutant");
    let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
        panic!("the else-branch mutant must falsify: {evidence:?}");
    };
    assert!(counterexample.contains(mutant.identity.harness_symbol.as_str()));
    let values = collection_playback_values(counterexample);
    assert!(
        values.iter().any(|value| *value >= 2),
        "a distinguishing element of at least 2: {values:?}"
    );
    assert_ne!(evidence.exit_code, Some(0));
}
