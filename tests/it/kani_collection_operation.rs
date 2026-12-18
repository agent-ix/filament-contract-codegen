// SPDX-License-Identifier: AGPL-3.0-or-later
//! Whole-object collection operation contexts from authentic FSL emission and IR admission.

use filament_contract_codegen::{
    negotiate_kani_obligations, CollectionKindIdentity, KaniObligationOutcome,
    KaniObligationRequest, KaniV2ClauseObligationHarness, ObligationDisposition, ObligationItem,
    ObligationKind, RequirementOccurrence, UnsupportedObligation, V2ClauseClaimField,
    V2ClauseElementDomain, V2ClauseObligationClaim, V2ClauseObligationRecord, V2ClauseParameter,
    V2ClauseRead,
};
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, CheckedTerm,
};
use fsl_replay::{call_site, ClauseName, DependencyInput, Identifier, SourceIdentity};
use ix_trace_rs::trace;
use serde_json::{json, Value};
use std::time::Duration;

const MODEL: &str = "ir1091.operation/domain";
const OBJECT: &str = "ix://ir1091.operation/domain/Node";
const SMALL: &str = "ix://ir1091.operation/domain/Small";

#[path = "../state_frame_support/export_link.rs"]
mod export_link;

fn origin(identity: &str) -> Value {
    json!({"generated":{"generatorIdentity":"ix://ir1091.operation/spec", "generatorVersion":"1.0.0", "inputIdentities":[identity]}})
}

pub(crate) fn document() -> Value {
    let field = |name: &str, ty: &str, lower: u64, upper: u64, ordered: bool, unique: bool| {
        let identity = format!("{OBJECT}/{name}");
        json!({"identity":identity,"name":name,"typeRef":ty,"presence":"required","nullable":false,
            "defaultKind":"none","origin":origin(&identity),"multiplicity":{"lower":lower,"upper":upper,"ordered":ordered,"unique":unique}})
    };
    let parameter = |name: &str, ty: &str| {
        let identity = format!("{OBJECT}/step/{name}");
        json!({"identity":identity,"name":name,"typeRef":ty,"presence":"required","nullable":false,"defaultKind":"none",
            "multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true},"origin":origin(&identity)})
    };
    json!({
        "contractVersion":"2.0.0", "canonicalization":{"algorithm":"rfc8785-v1"},
        "source":{"identity":"ix://ir1091.operation/spec","version":"1.0.0","dialect":"spec-bundle"},
        "package":{"identity":MODEL,"version":"1.0.0","mappingVersions":[],"profileVersions":[]},
        "constructs":[
            {"kind":{"module":MODEL,"name":"entity"},"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.object-type/v1"}},
            {"kind":{"module":MODEL,"name":"value_type"},"moduleVersion":"1.0.0","construct":{"identity":"none","shape":"record","members":{},"meaning":"filament.meaning.model.value-type/v1"}}
        ],
        "occurrences":[],"extensions":[],
        "types":[
            {"identity":SMALL,"displayName":"Small","kind":{"module":MODEL,"name":"value_type"},"roles":[],"origin":origin(SMALL),
                "extensions":[],"unknownPolicy":"reject","scalar":"integer","constraints":[
                    {"identity":format!("{SMALL}/min"),"keyword":"min","operands":{"value":"0"},"appliesTo":"ix://filament/native/Integer","diagnosticCode":"operation.minimum","origin":origin(SMALL)},
                    {"identity":format!("{SMALL}/max"),"keyword":"max","operands":{"value":"3"},"appliesTo":"ix://filament/native/Integer","diagnosticCode":"operation.maximum","origin":origin(SMALL)}]},
            {"identity":OBJECT,"displayName":"Node","kind":{"module":MODEL,"name":"entity"},"roles":[],"origin":origin(OBJECT),
                "constraints":[],"extensions":[],"unknownPolicy":"reject","supertypes":[],
                "fields":[field("z_items",SMALL,0,3,true,true),field("a_unread","ix://filament/native/Boolean",1,1,false,true),field("m_count",SMALL,1,1,false,true)],
                "operations":[{"identity":format!("{OBJECT}/step"),"name":"step","params":[parameter("limit",SMALL),parameter("enabled","ix://filament/native/Boolean")],
                    "pre":[],"post":[],"origin":origin(OBJECT),"frame":{"modifies":[format!("{OBJECT}/z_items"),format!("{OBJECT}/m_count"),format!("{OBJECT}/a_unread")],"creates":[],"deletes":[]}}]}
        ],"populations":[]
    })
}

pub(crate) fn fixture(doc: &Value, preconditions: &str) -> CheckedPackageV2 {
    fixture_with_body(
        doc,
        preconditions,
        "forall(item in self.z_items: item >= 0)",
    )
}

fn fixture_with_body(doc: &Value, preconditions: &str, body: &str) -> CheckedPackageV2 {
    fixture_with_invariant_table(doc, preconditions, body, true)
}

fn fixture_with_invariant_table(
    doc: &Value,
    preconditions: &str,
    body: &str,
    carry_invariants: bool,
) -> CheckedPackageV2 {
    let bytes = filament_canonical::to_vec(doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    let source = format!("language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.model.complete/v1\";\nmodel M = \"{MODEL}\";\n{preconditions}\npost CollectionReady using v on M::Node::step {{ {body} }}\n");
    let site = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", "ir1091-operation.native"),
        fsl_replay::CallSiteUnit::new(
            "ir1091-operation".to_owned(),
            "ir1091-operation.native",
            source.as_bytes(),
        ),
        &crate::model_packages([bytes.as_slice()]),
        &DependencyInput::default(),
        &fsl_replay::RequestClocks::default(),
        &ClauseName(Identifier::new("CollectionReady").unwrap()),
    )
    .unwrap_or_else(|error| panic!("FSL emits {body}: {error:?}"));
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    evidence
        .insert_domain_package_document(MODEL, bytes)
        .unwrap();
    let package = if carry_invariants {
        site.package.to_vec()
    } else {
        let mut wire: Value = serde_json::from_slice(&site.package).unwrap();
        assert_eq!(
            wire.as_object_mut().unwrap().remove("type_invariant_forms"),
            Some(json!([]))
        );
        filament_canonical::to_vec(&wire, filament_canonical::Limits::new(1 << 20)).unwrap()
    };
    match CheckedPackageV2::read(&package, CheckedPackageReadLimits::bounded(), &evidence) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("strict reader must admit FSL emission for {body}: {other:?}"),
    }
}

#[trace("FR-015-AC-178", "TC-025")]
#[test]
fn ir1675_linked_collection_refuses_applicable_or_unavailable_invariants() {
    use filament_codegen_kani_gen::kani::generate::outcome::{
        TypeInvariantRefusal, TypeInvariantSlot,
    };
    let mut authored = document();
    let identity = format!("{OBJECT}/PositiveCount");
    authored["types"][1]["clauses"] = json!([{
        "identity": identity,
        "clauseId": "PositiveCount",
        "language": "filament",
        "text": "self.m_count >= 1",
        "origin": origin(&identity),
    }]);
    for (doc, carries) in [(&authored, true), (&document(), false)] {
        let package = fixture_with_invariant_table(
            doc,
            "",
            "forall(item in self.z_items: item >= 0)",
            carries,
        );
        let outcome = negotiate(&package, &clauses(&package));
        assert_eq!(outcome.records().len(), 1);
        let ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::TypeInvariant { operation, reason },
        } = &outcome.records()[0].disposition
        else {
            panic!("expected typed invariant refusal: {:?}", outcome.records());
        };
        assert_eq!(operation, "step");
        if carries {
            assert!(matches!(reason, TypeInvariantRefusal::Unsupported(original)
                if original.slot == TypeInvariantSlot::Receiver && original.invariant.clause.as_ref() == "PositiveCount"));
        } else {
            assert_eq!(reason, &TypeInvariantRefusal::Unavailable);
        }
    }
}

pub(crate) fn clauses(package: &CheckedPackageV2) -> Vec<CheckedNodeId> {
    package.resolved_graph().nodes.iter().filter(|node| matches!(package.term(&node.node_id), Some(CheckedTerm::Application { operation, .. }) if operation.state_clause_kind().ok().flatten().is_some()))
        .map(|node| node.node_id.clone()).collect()
}

pub(crate) fn negotiate(
    package: &CheckedPackageV2,
    ids: &[CheckedNodeId],
) -> KaniObligationOutcome {
    negotiate_with_request(package, ids, false, 8)
}

fn linked_collection_fixture(
    package: &CheckedPackageV2,
    claim: &V2ClauseObligationClaim,
    alternate: bool,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let result = package
        .resolved_graph()
        .nodes
        .iter()
        .filter(|node| node.semantic_form.as_ref() == "object_type")
        .filter_map(|node| package.model_operations(&node.node_id, 65_536).ok())
        .any(|census| {
            census
                .operations()
                .iter()
                .any(|operation| operation.name() == "step" && operation.result().is_some())
        });
    let mut doc = document();
    let method = if result {
        doc["types"][1]["operations"][0]["returns"] = json!({"typeRef":SMALL,"nullable":false,"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
        if alternate {
            "wrong_result"
        } else {
            "step_result"
        }
    } else if alternate {
        "alternate"
    } else {
        "step"
    };
    let source = format!(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model M = "{MODEL}";
post CollectionReady using v on M::Node::step {{ self.m_count >= 0 }}
abstraction Bindings using v {{
    type M::Node to "CollectionSubject" {{ z_items to "z_items"; a_unread to "a_unread"; m_count to "m_count"; }};
    operation M::Node::step to "CollectionSubject::{method}" receiver "self" (limit to "limit", enabled to "enabled");
}}
"#
    );
    let bytes = filament_canonical::to_vec(&doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    let mut link = export_link::export_from_source(
        SourceIdentity::new("agent-ix", "collection-rust-link.native"),
        "collection-rust-link",
        &source,
        &bytes,
        &["CollectionReady"],
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/it/kani_collection_user_crate"
        )),
    )
    .pop()
    .unwrap();
    // The common binding is checked once against the fixture declaration. Each
    // collection expression control supplies its own selected occurrence.
    link.bound.item = fsl_replay::OccurrenceKey::new(
        claim.obligation.node().clone(),
        fsl_replay::Origin::new(
            fsl_replay::Role::new(claim.record.occurrence.role.as_wire()),
            claim.record.occurrence.ordinal,
        ),
    );
    link
}

fn negotiate_with_request(
    package: &CheckedPackageV2,
    ids: &[CheckedNodeId],
    alternate: bool,
    unwind: u32,
) -> KaniObligationOutcome {
    let claims = crate::common::v2_claim::claims_for(package, ids);
    let links = claims
        .iter()
        .map(|claim| {
            (claim.record.kind == ObligationKind::Postcondition)
                .then(|| linked_collection_fixture(package, claim, alternate))
        })
        .collect::<Vec<_>>();
    let items = ids
        .iter()
        .zip(&claims)
        .zip(&links)
        .map(|((clause, claim), link)| ObligationItem::V2Clause {
            package,
            clause,
            claim,
            link: link.as_ref().map(|link| link.as_link()),
            dependencies: None,
        })
        .collect::<Vec<_>>();
    negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
        },
    )
    .unwrap()
}

fn postcondition(outcome: KaniObligationOutcome) -> KaniV2ClauseObligationHarness {
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("valid request")
    };
    v2_clause_harnesses
        .into_iter()
        .find(|harness| {
            harness.identity.kind == filament_contract_codegen::ObligationKind::Postcondition
        })
        .unwrap_or_else(|| panic!("one collection postcondition harness: {records:?}"))
}

fn document_with_enum_slots() -> Value {
    let mut doc = document();
    let priority = format!("ix://{MODEL}/Priority");
    let variants = ["High", "Low", "Middle"].map(|name| json!({
        "identity":format!("ix://{MODEL}/variant/Priority-{name}"),"name":name,"origin":{"source":{
            "sourceIdentity":"ix://ir1091.operation/spec","path":"enum.native","startLine":1,"startColumn":1
        }}
    }));
    doc["constructs"].as_array_mut().unwrap().push(json!({
        "kind":{"module":MODEL,"name":"variant_type"},"moduleVersion":"1.0.0",
        "construct":{"identity":"none","shape":"enumeration","members":{"variants":"required"},
          "meaning":"filament.meaning.model.variant-type/v1"}
    }));
    doc["types"].as_array_mut().unwrap().push(json!({
        "identity":priority,"displayName":"Priority","kind":{"module":MODEL,"name":"variant_type"},
        "roles":[],"origin":origin(&priority),"extensions":[],"unknownPolicy":"reject","constraints":[],
        "variants":variants,
    }));
    doc["types"][1]["fields"][2]["typeRef"] = json!(priority);
    doc["types"][1]["operations"][0]["params"][0]["typeRef"] = json!(priority);
    doc["types"][1]["operations"][0]["returns"] = json!({
        "typeRef":priority,"nullable":false,"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}
    });
    doc
}

const FLAT_COLLECTION_CLAUSES: &[(&str, &str)] = &[
    ("size", "convert<Integer>(result) = size(self.z_items)"),
    (
        "index",
        "if size(self.z_items) >= 1 then convert<Integer>(result) = convert<Integer>(self.z_items[0]) else convert<Integer>(result) = 0",
    ),
    (
        "seq",
        "convert<Integer>(result) = size(seq(i in 0 .. 1: i))",
    ),
    ("contains", "contains(self.z_items, result) or convert<Integer>(result) = 0"),
    (
        "count",
        "convert<Integer>(result) = count<Total>(i in self.z_items: i >= 1)",
    ),
    (
        "sum.integer",
        "convert<Integer>(result) = sum<Total>(i in self.z_items: i)",
    ),
    (
        "map",
        "convert<Integer>(result) = size(map(i in self.z_items: i + 1))",
    ),
    (
        "filter",
        "convert<Integer>(result) = size(filter(i in self.z_items: i >= 1))",
    ),
    (
        "remove_one",
        "convert<Integer>(result) = size(removeOne(self.z_items, limit))",
    ),
    ("fold", "convert<Integer>(result) = fold<Total>(acc, i in self.z_items: acc + i, identity: 0)"),
    ("reduce", "let source: Sequence<Integer>[1,3] = sequence[1,1] in convert<Integer>(result) = reduce<Total>(acc, i in source: acc + i)"),
];

const UNORDERED_COLLECTION_CLAUSES: &[(&str, &str)] = &[
    (
        "set",
        "let items: Set<Integer>[0,3] = set[1,2,2] in convert<Integer>(result) = size(items)",
    ),
    (
        "bag",
        "let items: Bag<Integer>[0,3] = bag[1,1] in convert<Integer>(result) = size(items)",
    ),
];

const NESTED_COLLECTION_CLAUSES: &[(&str, &str)] = &[
    ("flatten", "let rows: Sequence<Sequence<Integer>[0,2]>[0,3] = sequence[sequence[1], sequence[1]] in convert<Integer>(result) = size(flatten(rows))"),
    ("flat_map", "convert<Integer>(result) = size(flatMap(i in seq(index in 0 .. 1: index): seq(index in i .. i: index)))"),
    ("nested_quantifier", "let rows: Sequence<Sequence<Integer>[0,2]>[0,3] = sequence[sequence[1], sequence[1]] in if forall(row in rows: exists(item in row: item = 1)) then convert<Integer>(result) = size(flatten(rows)) else convert<Integer>(result) = 0"),
];

const NUMERIC_COLLECTION_TYPES: &str = "\
type RIn = Rational[1,1;1,1];
type R = Rational[0,2;1,1];
type DIn = Decimal[10,10;1,1;exact];
type D = Decimal[0,20;0,1;exact];
type F32 = Float32[nearest-even];
type F64 = Float64[nearest-even];
dimension Length;
unit m : Length = rational(1,1);
type LengthValue = Quantity<m>;
type CarriedLength = Quantity<m, Int[0,4]>;";

const NUMERIC_COLLECTION_CLAUSES: &[(&str, &str)] = &[
    ("rational", "let s: Sequence<RIn>[0,2] = sequence[rational(1,1), rational(1,1)] in if sum<R>(i in s: i) = rational(2,1) then convert<Integer>(result) = 2 else convert<Integer>(result) = 0"),
    ("decimal", "let s: Sequence<DIn>[0,2] = sequence[1.0, 1.0] in if sum<D>(i in s: i) = 2.0 then convert<Integer>(result) = 2 else convert<Integer>(result) = 0"),
    ("float32", "let s: Sequence<F32>[0,2] = sequence[float32(bits:0x3f800000), float32(bits:0x3f800000)] in if filament::value::ieee::numericEqual(sum<F32>(i in s: i), float32(bits:0x40000000)) then convert<Integer>(result) = 2 else convert<Integer>(result) = 0"),
    ("float64", "let s: Sequence<F64>[0,2] = sequence[float64(bits:0x3ff0000000000000), float64(bits:0x3ff0000000000000)] in if filament::value::ieee::numericEqual(sum<F64>(i in s: i), float64(bits:0x4000000000000000)) then convert<Integer>(result) = 2 else convert<Integer>(result) = 0"),
    ("quantity", "let s: Sequence<LengthValue>[0,2] = sequence[1 m, 1 m] in if sum<LengthValue>(i in s: i) = 2 m then convert<Integer>(result) = 2 else convert<Integer>(result) = 0"),
    ("carried_quantity", "let s: Sequence<CarriedLength>[1,1] = sequence[convert<CarriedLength>(2 m)] in let total: CarriedLength = sum<CarriedLength>(i in s: i) in let witness: Sequence<CarriedLength>[2,2] = sequence[total,total] in convert<Integer>(result) = size(witness)"),
];

#[test]
#[trace("TC-025", "FR-015-AC-186")]
fn linked_numeric_collection_sums_generate_from_fsl() {
    let document = result_document();
    for &(kind, body) in NUMERIC_COLLECTION_CLAUSES {
        let package = fixture_with_body(&document, NUMERIC_COLLECTION_TYPES, body);
        let harness = postcondition(negotiate(&package, &clauses(&package)));
        let executable = Executable::compile(&harness);
        let output = executable.run_at_cover("3,0,1,2,1,2,2,1", "0,1,2");
        assert!(
            output.status.success(),
            "{kind}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn result_document() -> Value {
    let mut doc = document();
    doc["types"][1]["operations"][0]["returns"] = json!({
        "typeRef": SMALL, "nullable": false,
        "multiplicity": {"lower": 1, "upper": 1, "ordered": false, "unique": true}
    });
    doc
}

#[trace("FR-015-AC-189")]
#[test]
fn collection_operation_links_direct_enum_slots_and_keeps_collection_and_boolean_siblings() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, EnumValueView,
        EnumVariantMapping, SelectedCheckedRule, TypedValueKind, TypedValueSelection,
        TypedValueSlot, TypedValueView,
    };
    let doc = document_with_enum_slots();
    let body =
        "forall(item in self.z_items: item >= 0) and self.m_count = result and result = limit";
    let package = fixture_with_body(&doc, "", body);
    let ids = clauses(&package);
    let clause = &ids[0];
    let mut claim = crate::common::v2_claim::claim_for(&package, clause);
    let view = filament_contract_codegen::core::ir::clause::ClauseGraphView::new(&package);
    let scope = filament_contract_codegen::kani::generate::frame::ClauseShape::read(&view, clause)
        .unwrap()
        .scope;
    let fields = package.model_object_fields(&scope.object).unwrap();
    let model_field = fields.field("m_count").unwrap();
    let Some(filament_contract_model::CheckedMemberType::Variant(declaration)) =
        model_field.member_type()
    else {
        panic!("collection fixture m_count is an enum");
    };
    let owner = crate::common::v2_claim::resolved_key(&package, declaration);
    let members = ["High", "Low", "Middle"]
        .map(|case| filament_exact::VariantId::new(owner.clone(), case).unwrap());
    let views = [
        TypedValueSlot::Field {
            declaration: model_field.declaring_node_id().clone(),
            name: "m_count".into(),
        },
        TypedValueSlot::Parameter {
            operation: scope.frame.clone(),
            position: 0,
            name: "limit".into(),
        },
        TypedValueSlot::Result {
            operation: scope.frame.clone(),
        },
    ]
    .map(|slot| TypedValueView {
        selection: TypedValueSelection {
            package: filament_contract_model::ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: claim.record.occurrence.clone(),
            slot,
        },
        kind: TypedValueKind::Enum(EnumValueView {
            declaration: declaration.clone(),
            ordered: false,
            members: members.to_vec(),
            mappings: [(2, "Pale"), (0, "Warm"), (1, "Deep")]
                .into_iter()
                .map(|(index, spelling)| EnumVariantMapping {
                    member: members[index].clone(),
                    rust_variant: spelling.into(),
                })
                .collect(),
        }),
    });
    claim.record.parameters = vec![
        V2ClauseParameter {
            name: "limit".into(),
            minimum: 0,
            maximum: 2,
        },
        V2ClauseParameter {
            name: "enabled".into(),
            minimum: 0,
            maximum: 1,
        },
    ];
    claim.record.state_reads = fields
        .fields()
        .iter()
        .map(|field| {
            let (maximum, element) = match field.name() {
                "z_items" => (
                    3,
                    Some(V2ClauseElementDomain {
                        minimum: 0,
                        maximum: 3,
                    }),
                ),
                "a_unread" => (1, None),
                "m_count" => (2, None),
                name => panic!("unexpected fixture field {name}"),
            };
            V2ClauseRead {
                declaring_node_id: field.declaring_node_id().clone(),
                field_name: field.name().into(),
                minimum: 0,
                maximum,
                element,
            }
        })
        .collect();
    let user = crate::scratch_crate::TemporaryDirectory::new("ir1677-collection-operation");
    std::fs::write(
        user.path.join("Cargo.toml"),
        "[package]\nname = 'user'\nversion = '0.0.0'\nedition = '2021'\n",
    )
    .unwrap();
    std::fs::write(user.path.join("src/lib.rs"), r#"
pub enum Priority { Pale = 3, Warm = 29, Deep = 7 }
pub struct CollectionSubject { pub z_items: filament_exact::Value, pub a_unread: bool, pub m_count: Priority }
impl CollectionSubject { pub fn step(&mut self, limit: Priority, enabled: bool) -> Priority { self.a_unread = enabled; limit } }
"#).unwrap();
    let source = format!(
        r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model M = "{MODEL}";
post CollectionReady using v on M::Node::step {{ {body} }}
abstraction Bindings using v {{
    type M::Node to "CollectionSubject" {{ z_items to "z_items"; a_unread to "a_unread"; m_count to "m_count"; }};
    operation M::Node::step to "CollectionSubject::step" receiver "self" (limit to "limit", enabled to "enabled");
}}
"#
    );
    let bytes = filament_canonical::to_vec(&doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    let mut link = export_link::export_from_source(
        SourceIdentity::new("agent-ix", "ir1091-operation.native"),
        "ir1091-operation",
        &source,
        &bytes,
        &["CollectionReady"],
        &user.path,
    )
    .pop()
    .unwrap();
    link.bound.item = fsl_replay::OccurrenceKey::new(
        claim.obligation.node().clone(),
        link.bound.item.origin().clone(),
    );
    let generate = |typed_values| {
        let item = SelectedCheckedRule {
            package: &package,
            occurrence: &claim.record.occurrence,
            name: "CollectionReady",
            kind: CheckedRuleKind::Collection,
            typed_values,
        }
        .with_inputs(CheckedRuleInputs::CollectionOperation(
            CheckedClauseInputs {
                claim: &claim,
                link: Some(link.as_link()),
                dependencies: None,
            },
        ));
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &[item],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
            },
        )
        .unwrap()
    };
    let outcome = generate(&views);
    let Some(CheckedRuleHarness::CollectionOperation(harness)) = outcome.checked_rule_harness(0)
    else {
        panic!("the exact direct enum slots lower: {:?}", outcome.records());
    };
    assert_eq!(harness.identity.typed_values.len(), 3);
    let source = &harness.rust.contents;
    assert_eq!(source.matches("kani::any()").count(), 6, "{source}");
    assert!(source.contains("inspect_typed_poststate"), "{source}");
    assert!(
        source.contains("let field_1_input: bool = kani::any()"),
        "{source}"
    );
    assert!(
        source.contains("0 => :: filament_user_crate :: Priority :: Warm"),
        "{source}"
    );
    assert!(source.contains("Priority :: Pale => 2"), "{source}");
    assert!(source.contains("compare_admitted_enum_ranks"), "{source}");
    assert!(!source.contains("compare_native_enum"), "{source}");
    assert!(!source.contains("Meter :: new"), "{source}");

    let mut wrong_order = views.clone();
    let TypedValueKind::Enum(domain) = &mut wrong_order[0].kind else {
        panic!("the fixture's selected field is an enum");
    };
    domain.ordered = true;
    let refused = generate(&wrong_order);
    assert!(
        matches!(
            &refused.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::TypedValueView {
                    reason: filament_contract_codegen::TypedValueViewRefusal::Enum(
                        filament_contract_codegen::EnumValueViewRefusal::OrderingMismatch
                    ),
                    ..
                }
            }
        ),
        "{:?}",
        refused.records()
    );
}

#[trace("FR-015-AC-189")]
#[test]
fn collection_operation_refuses_enum_elements_by_name() {
    let mut doc = document_with_enum_slots();
    doc["types"][1]["fields"][0]["typeRef"] = json!(format!("ix://{MODEL}/Priority"));
    let package = fixture_with_body(&doc, "", "forall(item in self.z_items: item = item)");
    let clause = &clauses(&package)[0];
    let claim = crate::common::v2_claim::claim_for(&package, clause);
    let item = filament_contract_codegen::SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "CollectionReady",
        kind: filament_contract_codegen::CheckedRuleKind::Collection,
        typed_values: &[],
    }
    .with_inputs(
        filament_contract_codegen::CheckedRuleInputs::CollectionOperation(
            filament_contract_codegen::CheckedClauseInputs {
                claim: &claim,
                link: None,
                dependencies: None,
            },
        ),
    );
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .unwrap();
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::TypedValueView {
                reason: filament_contract_codegen::TypedValueViewRefusal::MissingView,
                ..
            }
        }
    ), "{:?}", outcome.records());
}

#[test]
#[trace("TC-025", "FR-015-AC-186", "FR-015-AC-187", "FR-015-AC-184")]
fn linked_bounded_collection_expressions_generate_from_fsl() {
    let document = result_document();
    for &(name, body) in FLAT_COLLECTION_CLAUSES
        .iter()
        .chain(UNORDERED_COLLECTION_CLAUSES)
    {
        let package = fixture_with_body(&document, "type Total = Integer;", body);
        let ids = clauses(&package);
        let outcome = negotiate(&package, &ids);
        if matches!(name, "contains" | "count") {
            assert!(
                matches!(
                    &outcome.records()[0].disposition,
                    ObligationDisposition::Unsupported {
                        reason: UnsupportedObligation::CollectionClaimNotRendered {
                            reason: filament_contract_codegen::CollectionUnsupportedReason::MissingOperationAgreementProof {
                                operation,
                                proof,
                            },
                            ..
                        }
                    } if operation == format!("filament.op.collection.{name}").as_str() && proof.contains("IR-1696 whole-operation Exact")
                ),
                "{name} must name its missing Exact agreement: {:?}",
                outcome.records()
            );
            assert!(outcome.checked_rule_harness(0).is_none());
            continue;
        }
        assert!(
            outcome.records().iter().all(|record| matches!(
                record.disposition,
                ObligationDisposition::Supported { .. }
            )),
            "{name}: {:?}",
            outcome.records()
        );
        let harness = postcondition(outcome);
        let context = harness.identity.collection_operation.as_ref().expect(name);
        assert!(context.quantifier_id.is_none(), "{name}");
        if name == "remove_one" {
            assert!(harness.rust.contents.contains("fn membership_equal("));
            assert!(harness
                .rust
                .contents
                .contains("filament_exact::member_equal(left, right"));
            assert!(harness
                .rust
                .contents
                .contains("!removed && membership_equal(probe, value)"));
        }
        if name == "seq" {
            let filament_contract_codegen::CollectionOperationConditionIdentity::Expression {
                expression,
                ..
            } = &context.condition
            else {
                panic!("the admitted range must lower as a linked expression");
            };
            assert!(expression.contains("Integer::from(2_u64)"), "{expression}");
            assert!(!expression.contains("range_value"), "{expression}");
            assert!(harness
                .rust
                .contents
                .contains("let field_0_occurrences = match field_0_len"));
            assert!(harness
                .rust
                .contents
                .contains("field_0_len <= 2 || field_0_items[2] != field_0_items[1]"));
        }
        assert!(harness.rust.contents.contains("field_0_len == 3"), "{name}");
        assert!(!harness
            .identity
            .options
            .iter()
            .any(|option| option == "--no-unwinding-checks"));
    }
    let package = fixture_with_body(
        &document,
        "",
        "convert<Integer>(result) = size(seq(i in 0 .. 6: i))",
    );
    let outcome = negotiate_with_request(&package, &clauses(&package), false, 7);
    assert!(matches!(outcome.records()[0].disposition,
        ObligationDisposition::Unsupported { reason: UnsupportedObligation::CollectionClaimNotRendered {
            reason: filament_contract_codegen::CollectionUnsupportedReason::UnwindBelowCollectionBound { required: 8, supplied: 7 }, ..
        }}));
}

#[test]
#[trace("TC-025", "FR-015-AC-186", "FR-015-AC-185")]
fn linked_contains_refuses_without_operation_proof_and_exact_membership_preserves_float_bits() {
    let body = "let s: Sequence<Integer>[1,1] = sequence[1] in if contains(s, 2) then convert<Integer>(result) = 0 else convert<Integer>(result) = 2";
    let package = fixture_with_body(&result_document(), "", body);
    let outcome = negotiate(&package, &clauses(&package));
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason: filament_contract_codegen::CollectionUnsupportedReason::MissingOperationAgreementProof {
                    operation,
                    proof,
                },
                ..
            }
        } if operation == "filament.op.collection.contains"
            && proof.contains("IR-1696 whole-operation Exact membership agreement")
    ));
    assert!(outcome.checked_rule_harness(0).is_none());

    use filament_exact::{
        from_admitted, member_equal, planned_equality, CardinalityBound, CollectionKind,
        CollectionType, FloatType, IeeeValue, IeeeWidth, Meter, Outcome, RoundingMode,
        ScalarLimits, Value, ValueType,
    };
    let ty = CollectionType::new(
        CollectionKind::Sequence,
        ValueType::Float(FloatType::new(
            IeeeWidth::Binary32,
            RoundingMode::NearestEven,
        )),
        Some(CardinalityBound::new(1, 1).unwrap()),
    );
    let Value::Collection(source) =
        from_admitted(ty, vec![Value::Float(IeeeValue::binary32(0x0000_0000))])
    else {
        panic!("the admitted source is a collection")
    };
    let probe = Value::Float(IeeeValue::binary32(0x8000_0000));
    let limits = ScalarLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
        work_units: u64::MAX,
        result_units: u64::MAX,
        projection_bytes: u64::MAX,
    };
    assert!(matches!(
        member_equal(&probe, &source.elements()[0], &mut Meter::new(limits)),
        Outcome::Completed(false)
    ));
    assert!(matches!(
        planned_equality(&probe, &source.elements()[0], &mut Meter::new(limits)),
        Outcome::Completed(true)
    ));
}

#[test]
#[ignore = "kani lane: run through ix-build with installed Kani"]
#[trace("TC-025", "FR-015-AC-186", "FR-015-AC-185")]
fn linked_collection_expressions_verify_and_falsify_user_results() {
    verify_linked_collection_controls(&[
        (
            "range",
            "convert<Integer>(result) = size(seq(i in 0 .. 1: i))",
        ),
        (
            "sequence_literal",
            "let s: Sequence<Integer>[0,3] = sequence[1,2] in convert<Integer>(result) = size(s)",
        ),
        (
            "ordered_set_literal",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[1,1,2] in convert<Integer>(result) = size(s)",
        ),
        ("index", "let s: Sequence<Integer>[1,3] = sequence[2,3] in convert<Integer>(result) = s[0]"),
        (
            "sum",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[0,2] in convert<Integer>(result) = sum<Total>(i in s: i)",
        ),
        (
            "fold",
            "let s: Sequence<Integer>[0,3] = sequence[1,1] in convert<Integer>(result) = fold<Total>(acc, i in s: acc + i, identity: 0)",
        ),
        (
            "reduce",
            "let s: Sequence<Integer>[1,3] = sequence[1,1] in convert<Integer>(result) = reduce<Total>(acc, i in s: acc + i)",
        ),
        (
            "map",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[1,2] in convert<Integer>(result) = size(map(i in s: i + 1))",
        ),
        (
            "filter",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[1,2,3] in convert<Integer>(result) = size(filter(i in s: i >= 2))",
        ),
        (
            "drop_first",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[0,1,2] in convert<Integer>(result) = size(dropFirst(s))",
        ),
        (
            "remove_one",
            "let s: OrderedSet<Integer>[0,3] = orderedSet[0,1,2] in convert<Integer>(result) = size(removeOne(s, 0))",
        ),
        (
            "convert",
            "let s: Sequence<Integer>[0,3] = sequence[0,2] in convert<Integer>(result) = size(convert<OrderedSet<Integer>[0,3]>(s))",
        ),
    ]);
}

#[test]
#[ignore = "kani lane: run through ix-build with installed Kani"]
#[trace("TC-025", "FR-015-AC-187", "FR-015-AC-185")]
fn linked_unordered_collection_expressions_verify_and_falsify_user_results() {
    verify_linked_collection_controls(UNORDERED_COLLECTION_CLAUSES);
}

#[test]
#[trace("TC-025", "FR-015-AC-185")]
fn linked_nested_collection_expressions_are_refused() {
    use filament_contract_codegen::CollectionUnsupportedReason::ExpressionNotSupported;

    let document = result_document();
    for &(name, body) in NESTED_COLLECTION_CLAUSES {
        let package = fixture_with_body(&document, "", body);
        let outcome = negotiate(&package, &clauses(&package));
        assert!(
            matches!(
                outcome.records()[0].disposition,
                ObligationDisposition::Unsupported {
                    reason: UnsupportedObligation::CollectionClaimNotRendered {
                        reason: ExpressionNotSupported { .. },
                        ..
                    }
                }
            ),
            "{name}: {:?}",
            outcome.records()
        );
        assert!(outcome.checked_rule_harness(0).is_none(), "{name}");
    }
}

fn verify_linked_collection_controls(cases: &[(&str, &str)]) {
    use filament_contract_codegen::kani::run::user_source::{
        execute_kani_user_proof, KaniUserProofRequest,
    };
    use filament_contract_codegen::{KaniExecutableHarness, KaniInstallation, KaniRunOutcome};
    let installation = KaniInstallation::discover().expect("installed Kani");
    let manifest = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/it/kani_collection_user_crate/Cargo.toml"
    ));
    let document = result_document();
    let mut failures = Vec::new();
    for &(name, body) in cases {
        let package = fixture_with_body(&document, "type Total = Integer;", body);
        for wrong in [false, true] {
            let ids = clauses(&package);
            let unwind = 8;
            let harness = postcondition(negotiate_with_request(&package, &ids, wrong, unwind));
            assert!(harness.rust.contents.contains("field_0_len == 3"), "{name}");
            let evidence = execute_kani_user_proof(&KaniUserProofRequest {
                manifest_path: manifest,
                harness: KaniExecutableHarness::V2Clause(&harness),
                installation: &installation,
                cancel: &filament_exact::Cancel::new(),
                home_directory: None,
            })
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            let verdict = &evidence.execution.outcome;
            eprintln!("{name} wrong={wrong} unwind={unwind}: {verdict:?}");
            if !matches!(
                (wrong, verdict),
                (false, KaniRunOutcome::Verified) | (true, KaniRunOutcome::Falsified { .. })
            ) {
                failures.push(format!("{name} wrong={wrong}: {evidence:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[trace("TC-025", "FR-015-AC-187")]
fn linked_unordered_collections_execute_authored_conditions() {
    let document = result_document();
    for &(name, body) in UNORDERED_COLLECTION_CLAUSES {
        let package = fixture_with_body(&document, "", body);
        let harness = postcondition(negotiate(&package, &clauses(&package)));
        let executable = Executable::compile(&harness);
        let healthy = executable.run_at_cover("3,0,1,2,1,2,2,1", "0,1,2");
        assert!(
            healthy.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&healthy.stderr)
        );
        let wrong = executable.run("wrong-result", "3,0,1,2,1,2,2,1", "0,1,2");
        assert!(
            !wrong.status.success()
                && String::from_utf8_lossy(&wrong.stderr)
                    .contains("the produced state satisfies the authored collection postcondition"),
            "{name}: {}",
            String::from_utf8_lossy(&wrong.stderr)
        );
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-187")]
fn linked_unordered_state_fields_preserve_kind_and_occurrences() {
    for (kind, unique, draws, canonical_order) in [
        (
            CollectionKindIdentity::Set,
            true,
            "3,2,0,1,1,2,2,1",
            "0,1,2",
        ),
        (
            CollectionKindIdentity::Bag,
            false,
            "3,1,0,1,1,2,2,1",
            "0,1,1",
        ),
    ] {
        let mut document = result_document();
        let multiplicity = &mut document["types"][1]["fields"][0]["multiplicity"];
        multiplicity["ordered"] = json!(false);
        multiplicity["unique"] = json!(unique);
        let package = fixture_with_body(
            &document,
            "",
            "convert<Integer>(result) = size(filter(i in self.z_items: i >= 1))",
        );
        let harness = postcondition(negotiate(&package, &clauses(&package)));
        let context = harness.identity.collection_operation.as_ref().unwrap();
        assert_eq!(context.fields[0].collection_kind, Some(kind));
        let executable = Executable::compile(&harness);
        let healthy = executable.run_at_cover(draws, canonical_order);
        assert!(
            healthy.status.success(),
            "{kind:?}: {}",
            String::from_utf8_lossy(&healthy.stderr)
        );
    }
}

#[test]
#[trace(
    "TC-025",
    "FR-015-AC-38",
    "FR-015-AC-39",
    "FR-015-AC-96",
    "FR-015-AC-99"
)]
fn operation_context_retains_every_field_and_parameter_in_declared_order() {
    let package = fixture(&document(), "");
    let ids = clauses(&package);
    let harness = postcondition(negotiate(&package, &ids));
    let context = harness.identity.collection_operation.as_ref().unwrap();
    assert_eq!(
        context
            .fields
            .iter()
            .map(|field| field.field_name.as_str())
            .collect::<Vec<_>>(),
        ["z_items", "a_unread", "m_count"]
    );
    assert_eq!(
        context.fields[0].collection_kind,
        Some(CollectionKindIdentity::OrderedSet)
    );
    assert_eq!(
        context
            .parameters
            .iter()
            .map(|value| value.name.as_str())
            .collect::<Vec<_>>(),
        ["limit", "enabled"]
    );
    assert!(context.fields.iter().all(|field| package
        .model_object_fields(&field.declaring_node_id)
        .unwrap()
        .fields()
        .iter()
        .any(|actual| actual.name() == field.field_name
            && *actual.declaring_node_id() == field.declaring_node_id)));
    assert!(harness.rust.contents.contains("build_typed_prestate"));
    assert!(harness.rust.contents.contains("inspect_typed_poststate"));
    assert!(harness
        .rust
        .contents
        .contains("crate::CollectionSubject::step(&mut subject, parameter_0, parameter_1)"));
}

#[test]
#[trace("TC-025", "FR-015-AC-174", "FR-015-AC-175")]
fn checked_rule_collection_operation_retains_the_resolved_subject() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
        SelectedCheckedRule,
    };

    let package = fixture(&document(), "");
    let ids = clauses(&package);
    let claim = crate::common::v2_claim::claims_for(&package, &ids)
        .into_iter()
        .find(|claim| claim.record.kind == ObligationKind::Postcondition)
        .expect("the fixture has a checked postcondition");
    let link = linked_collection_fixture(&package, &claim, false);
    let rule = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "CollectionReady",
        kind: CheckedRuleKind::Collection,
        typed_values: &[],
    };
    let generate = |link| {
        let item = rule.with_inputs(CheckedRuleInputs::CollectionOperation(
            CheckedClauseInputs {
                claim: &claim,
                link,
                dependencies: None,
            },
        ));
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &[item],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
            },
        )
        .expect("the checked collection operation settles")
    };
    let linked = generate(Some(link.as_link()));
    let Some(CheckedRuleHarness::CollectionOperation(harness)) = linked.checked_rule_harness(0)
    else {
        panic!(
            "expected the linked operation harness: {:?}",
            linked.records()
        );
    };
    assert_eq!(harness.obligation, claim.obligation);
    assert_eq!(
        linked.records()[0]
            .checked_rule
            .as_ref()
            .unwrap()
            .occurrence,
        claim.record.occurrence
    );
    assert_eq!(
        harness.identity.subject_path,
        "::filament_user_crate::CollectionSubject::step"
    );
    assert!(harness
        .rust
        .contents
        .contains(&harness.identity.subject_path));

    let unresolved = generate(None);
    assert!(matches!(
        &unresolved.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::RuleFunction { .. }
        }
    ));
    assert!(unresolved.checked_rule_harness(0).is_none());
}

struct Executable {
    scratch: crate::scratch_crate::TemporaryDirectory,
}

impl Executable {
    fn compile(harness: &KaniV2ClauseObligationHarness) -> Self {
        Self::compile_with_remove_one_control(harness, false)
    }

    fn compile_for_remove_one_signed_zero(harness: &KaniV2ClauseObligationHarness) -> Self {
        Self::compile_with_remove_one_control(harness, true)
    }

    fn compile_with_remove_one_control(
        harness: &KaniV2ClauseObligationHarness,
        expose_remove_one: bool,
    ) -> Self {
        use std::{fs, process::Command};
        let scratch =
            crate::scratch_crate::TemporaryDirectory::new("ir1091-whole-object-execution");
        // Only proof-driver attributes are removed. The generated domain construction,
        // subject invocation, schema authorities and assertions execute without alteration.
        let mut generated = harness
            .rust
            .contents
            .replace("#[cfg(kani)]", "")
            .replace("#[kani::proof]", "")
            .replace(
                &format!("fn {}()", harness.identity.harness_symbol),
                &format!("pub(super) fn {}()", harness.identity.harness_symbol),
            );
        if expose_remove_one {
            let private = "fn structural_equal(left: &filament_exact::Value";
            assert!(
                generated.contains(private),
                "the linked expression emits structural_equal"
            );
            generated = generated.replacen(
                private,
                "pub(super) fn structural_equal(left: &filament_exact::Value",
                1,
            );
            let private = "fn remove_value(ty: CollectionType";
            assert!(
                generated.contains(private),
                "the linked expression emits remove_value"
            );
            generated =
                generated.replacen(private, "pub(super) fn remove_value(ty: CollectionType", 1);
        }
        let driver = r#"
use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};
static DRAWS: Mutex<std::collections::VecDeque<i64>> = Mutex::new(std::collections::VecDeque::new());
static COVERS: AtomicUsize = AtomicUsize::new(0);
static COVER_REACHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub trait Draw { fn draw() -> Self; }
impl Draw for i64 { fn draw() -> Self { DRAWS.lock().unwrap().pop_front().expect("all symbolic draws supplied") } }
impl Draw for bool { fn draw() -> Self { match <i64 as Draw>::draw() { 0 => false, 1 => true, _ => panic!("Boolean draw") } } }
impl<T: Draw, const N: usize> Draw for [T; N] { fn draw() -> Self { std::array::from_fn(|_| T::draw()) } }
pub fn any<T: Draw>() -> T { T::draw() }
pub fn assume(condition: bool) { assert!(condition, "symbolic input excluded"); }
pub fn seed(values: Vec<i64>) { *DRAWS.lock().unwrap() = values.into(); }
pub fn cover(condition: bool) { COVERS.fetch_add(1, Ordering::SeqCst); if condition { COVER_REACHED.store(true, Ordering::SeqCst); } }
pub fn finish() { assert!(DRAWS.lock().unwrap().is_empty(), "every declared state and parameter draw is consumed"); assert_eq!(COVERS.load(Ordering::SeqCst), 1); if std::env::args().nth(4).as_deref() == Some("cover") { assert!(COVER_REACHED.load(Ordering::SeqCst), "an admitted draw reaches the actual generated cover"); } }
#[macro_export] macro_rules! cover { ($condition:expr, $message:expr) => { $crate::cover($condition) }; }
"#;
        fs::write(scratch.path.join("kani.rs"), driver).unwrap();
        let output = Command::new("timeout")
            .args([
                "120s",
                "rustc",
                "--edition=2021",
                "--crate-name",
                "kani",
                "--crate-type=rlib",
                "kani.rs",
                "-o",
                "libkani.rlib",
            ])
            .current_dir(&scratch.path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "compile deterministic draw driver: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let subject = r#"
struct CollectionSubject {
    z_items: filament_exact::Value,
    a_unread: filament_exact::Value,
    m_count: filament_exact::Value,
}
impl CollectionSubject {
fn step(&mut self, limit: i64, enabled: bool) {
    let (items, unread, count) = (&mut self.z_items, &mut self.a_unread, &mut self.m_count);
    assert_eq!(limit, 2, "operation parameter order and value");
    assert!(enabled, "Boolean parameter reaches the subject");
    assert!(matches!(unread, filament_exact::Value::Boolean(true)), "unread field reaches the subject");
    assert!(matches!(count, filament_exact::Value::Integer(value) if value == &filament_exact::Integer::from(2_i64)), "declaration order binds the count field");
    let filament_exact::Value::Collection(collection) = items else { panic!("exact collection ABI"); };
    let expected = std::env::args().nth(3).unwrap_or_else(|| "1,2".into()).split(',').filter(|part| !part.is_empty())
        .map(|part| part.parse::<i64>().unwrap()).collect::<Vec<_>>();
    assert_eq!(collection.elements().len(), expected.len());
    for (actual, expected) in collection.elements().iter().zip(&expected) {
        match actual {
            filament_exact::Value::Integer(actual) => assert_eq!(actual, &filament_exact::Integer::from(*expected), "the symbolic input order is retained"),
            filament_exact::Value::Boolean(actual) => assert_eq!(*actual, *expected != 0, "Boolean occurrence order is retained"),
            _ => panic!("supported exact primitive elements"),
        }
    }
    let action = std::env::args().nth(1).unwrap();
    match action.as_str() {
        "field-type" => *unread = filament_exact::Value::Integer(filament_exact::Integer::from(0_i64)),
        "field-domain" => *count = filament_exact::Value::Integer(filament_exact::Integer::from(99_i64)),
        "duplicate" | "element-domain" | "cardinality" | "collection-kind" | "below-minimum" | "reorder" => {
            let mut ty = collection.collection_type().clone();
            let values = match action.as_str() {
                "duplicate" => vec![1,1], "element-domain" => vec![99], "cardinality" => vec![0,1,2,3], "below-minimum" => vec![], "reorder" => vec![2,1], _ => vec![1,2],
            }.into_iter().map(|value: i64| filament_exact::Value::Integer(filament_exact::Integer::from(value))).collect();
            if action == "collection-kind" { ty = filament_exact::CollectionType::new(filament_exact::CollectionKind::Sequence, ty.element().clone(), ty.bound()); }
            *items = filament_exact::from_admitted(ty, values);
        }
        "healthy" | "result-domain" | "wrong-result" => {},
        _ => panic!("unknown subject action"),
    }
}
}
"#;
        let context = harness.identity.collection_operation.as_ref().unwrap();
        let subject = if let Some(result) = &context.result {
            let (ty, value) = match result.domain {
                filament_contract_codegen::CollectionElementIdentity::Boolean => ("bool", "true"),
                filament_contract_codegen::CollectionElementIdentity::Integer { .. } => {
                    ("i64", "match action.as_str() { \"result-domain\" => 99, \"wrong-result\" => 1, _ => 2 }")
                }
            };
            let subject = subject.replace(
                "fn step(&mut self, limit: i64, enabled: bool) {",
                &format!("fn step_result(&mut self, limit: i64, enabled: bool) -> {ty} {{"),
            );
            let (body, _) = subject
                .rsplit_once("\n}\n}\n")
                .expect("method and impl terminators");
            format!("{body}\n{value}\n}}\n}}\n")
        } else {
            subject.to_owned()
        };
        let signed_zero_control = if expose_remove_one {
            format!(
                r#"
if std::env::args().nth(1).as_deref() == Some("signed-zero-remove-one") {{
    use filament_exact::{{CardinalityBound, CollectionKind, CollectionType, FloatType, IeeeValue, IeeeWidth, RoundingMode, Value, ValueType}};
    let ty = CollectionType::new(
        CollectionKind::Sequence,
        ValueType::Float(FloatType::new(IeeeWidth::Binary32, RoundingMode::NearestEven)),
        Some(CardinalityBound::new(0, 3).unwrap()),
    );
    let source = filament_exact::from_admitted(
        ty.clone(),
        vec![Value::Float(IeeeValue::binary32(0x0000_0000))],
    );
    let Value::Collection(source_collection) = &source else {{ panic!("source is a collection") }};
    let probe = Value::Float(IeeeValue::binary32(0x8000_0000));
    assert!({}::structural_equal(&probe, &source_collection.elements()[0]), "signed zeros distinguish the two relations");
    let removed = {}::remove_value(ty, &source, &probe).expect("linked remove_one returns an admitted sequence");
    let Value::Collection(removed) = removed else {{ panic!("remove_one returns a collection") }};
    assert_eq!(removed.elements().len(), 1, "opposite-signed zero remains after membership removal");
    assert!(matches!(removed.elements()[0], Value::Float(value) if value.bits() == 0x0000_0000));
    return;
}}
"#,
                harness.identity.module_symbol, harness.identity.module_symbol
            )
        } else {
            String::new()
        };
        let main = format!("\nfn main() {{ let draws = std::env::args().nth(2).unwrap_or_default().split(',').filter(|part| !part.is_empty()).map(|part| part.parse::<i64>().unwrap()).collect(); kani::seed(draws); {signed_zero_control} {}::{}(); kani::finish(); }}", harness.identity.module_symbol, harness.identity.harness_symbol);
        fs::write(
            scratch.path.join("main.rs"),
            format!("extern crate self as filament_user_crate;\n{subject}\n{generated}\n{main}"),
        )
        .unwrap();
        let deps = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let exact = fs::read_dir(&deps)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("libfilament_exact-")
                    && path
                        .extension()
                        .is_some_and(|extension| extension == "rlib")
            })
            .expect("current locked exact library");
        let output = Command::new("timeout")
            .args(["120s", "rustc", "--edition=2021", "main.rs", "-L"])
            .arg(format!("dependency={}", deps.display()))
            .arg("--extern")
            .arg(format!("filament_exact={}", exact.display()))
            .args(["--extern", "kani=libkani.rlib", "-o", "operation"])
            .current_dir(&scratch.path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "the actual generated Rust must compile: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Self { scratch }
    }

    fn run(&self, action: &str, draws: &str, expected_order: &str) -> std::process::Output {
        std::process::Command::new("timeout")
            .arg("30s")
            .arg(self.scratch.path.join("operation"))
            .args([action, draws, expected_order])
            .output()
            .unwrap()
    }

    fn run_at_cover(&self, draws: &str, expected_order: &str) -> std::process::Output {
        std::process::Command::new("timeout")
            .arg("30s")
            .arg(self.scratch.path.join("operation"))
            .args(["healthy", draws, expected_order, "cover"])
            .output()
            .unwrap()
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-186")]
fn linked_remove_one_preserves_opposite_signed_zero() {
    let package = fixture_with_body(
        &result_document(),
        "",
        "convert<Integer>(result) = size(removeOne(self.z_items, limit))",
    );
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    assert!(harness
        .rust
        .contents
        .contains("membership_equal(probe, value)"));
    let executable = Executable::compile_for_remove_one_signed_zero(&harness);
    let output = executable.run("signed-zero-remove-one", "", "");
    assert!(
        output.status.success(),
        "generated linked remove_one must retain +0.0 when probing with -0.0: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-39", "FR-015-AC-96", "FR-015-AC-99")]
fn operation_context_executes_exact_state_and_rejects_every_bad_produced_axis() {
    let package = fixture(&document(), "");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let executable = Executable::compile(&harness);
    // Declared length, all three symbolic element slots, unread Boolean, count,
    // integer operation parameter, Boolean operation parameter. No corpus is emitted.
    for (draws, order) in [
        ("0,3,2,1,1,2,2,1", ""),
        ("1,3,2,1,1,2,2,1", "3"),
        ("2,2,1,0,1,2,2,1", "2,1"),
        ("3,3,0,2,1,2,2,1", "3,0,2"),
    ] {
        let output = executable.run("healthy", draws, order);
        assert!(
            output.status.success(),
            "inclusive lengths and element/order preservation: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let excluded = executable.run("healthy", "2,1,1,0,1,2,2,1", "1,1");
    assert!(!excluded.status.success());
    assert!(
        String::from_utf8_lossy(&excluded.stderr).contains("symbolic input excluded"),
        "unique input excludes duplicates before subject invocation"
    );
    for action in [
        "duplicate",
        "element-domain",
        "cardinality",
        "collection-kind",
        "field-type",
        "field-domain",
    ] {
        let output = executable.run(action, "2,1,2,0,1,2,2,1", "1,2");
        assert!(!output.status.success(), "produced {action} must fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("every produced"), "{action} fails a produced-domain assertion, not an input assumption or setup: {stderr}");
        assert!(!stderr.contains("symbolic input excluded"));
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-43", "FR-015-AC-96", "FR-015-AC-99")]
fn operation_context_requires_and_assumes_same_anchor_preconditions() {
    let package = fixture(&document(), "pre Ready using v on M::Node::step { forall(item in self.z_items: item >= 0) and self.m_count >= limit and enabled }\npre ItemsReady using v on M::Node::step { forall(item in self.z_items: item >= 0) }");
    let ids = clauses(&package);
    let harness = postcondition(negotiate(&package, &ids));
    assert_eq!(
        harness
            .identity
            .collection_operation
            .as_ref()
            .unwrap()
            .preconditions
            .len(),
        2
    );
    let executable = Executable::compile(&harness);
    let output = executable.run("healthy", "2,1,2,0,1,2,2,1", "1,2");
    assert!(
        output.status.success(),
        "supported siblings share prestate and parameters: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = executable.run("healthy", "2,1,2,0,1,1,2,1", "1,2");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("symbolic input excluded"));
    let post = ids.iter().find(|id| matches!(package.term(id), Some(CheckedTerm::Application { operation, .. }) if operation.state_clause_kind().ok().flatten() == Some(filament_contract_model::StateClauseKind::Postcondition))).unwrap();
    let outcome = negotiate(&package, std::slice::from_ref(post));
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("valid incomplete item census")
    };
    assert!(v2_clause_harnesses.is_empty());
    assert!(matches!(
        records[0].disposition,
        filament_contract_codegen::ObligationDisposition::Unsupported {
            reason: filament_contract_codegen::UnsupportedObligation::CollectionClaimNotRendered {
                reason:
                    filament_contract_codegen::CollectionUnsupportedReason::MissingSiblingPrecondition { ref precondition },
                ..
            }
        }
        if precondition == &harness.identity.collection_operation.as_ref().unwrap().preconditions[0]
    ));
}

/// A supported scalar sibling cannot become a collection `requires` when its
/// expression cannot be rendered against the collection's shared prestate.
#[test]
#[trace("TC-025", "FR-015-AC-43")]
fn present_unrenderable_sibling_refuses_collection_postcondition() {
    let package = fixture(
        &document(),
        "pre Ready using v on M::Node::step { self.m_count * limit >= 1 and enabled }",
    );
    let ids = clauses(&package);
    let pre = ids
        .iter()
        .find(|id| matches!(package.term(id), Some(CheckedTerm::Application { operation, .. })
            if operation.state_clause_kind().ok().flatten() == Some(filament_contract_model::StateClauseKind::Precondition)))
        .expect("admitted precondition");
    let outcome = negotiate(&package, &ids);
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("valid request has per-item dispositions");
    };
    assert!(records.iter().any(|record| {
        matches!(
            &record.subject,
            filament_contract_codegen::ObligationSubject::CheckedNode { node_id, .. }
                if node_id == pre
        ) && matches!(
            record.disposition,
            filament_contract_codegen::ObligationDisposition::Supported { .. }
        )
    }));
    assert!(records.iter().any(|record| matches!(
        &record.disposition,
        filament_contract_codegen::ObligationDisposition::Unsupported {
            reason: filament_contract_codegen::UnsupportedObligation::CollectionClaimNotRendered {
                reason: filament_contract_codegen::CollectionUnsupportedReason::UnsupportedSiblingPrecondition { precondition },
                ..
            }
        } if precondition == pre
    )));
    assert!(v2_clause_harnesses
        .iter()
        .all(|harness| harness.identity.kind
            != filament_contract_codegen::ObligationKind::Postcondition));
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-99")]
fn operation_context_checks_result_domain_and_the_authored_postcondition() {
    let mut doc = document();
    doc["types"][1]["operations"][0]["returns"] = json!({"typeRef":SMALL,"nullable":false,"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
    let package = fixture(&doc, "");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let context = harness.identity.collection_operation.as_ref().unwrap();
    assert_eq!(context.result.as_ref().unwrap().name, "result");
    assert_eq!(
        context
            .parameters
            .iter()
            .map(|value| value.name.as_str())
            .collect::<Vec<_>>(),
        ["limit", "enabled"]
    );
    let executable = Executable::compile(&harness);
    let output = executable.run("healthy", "2,1,2,0,1,2,2,1", "1,2");
    assert!(
        output.status.success(),
        "declared primitive result: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = executable.run("result-domain", "2,1,2,0,1,2,2,1", "1,2");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("the produced result retains its admitted domain"));

    drop(executable);
    let package = fixture_with_body(&document(), "", "exists(item in self.z_items: item = 2)");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let executable = Executable::compile(&harness);
    let output = executable.run("healthy", "2,1,3,0,1,2,2,1", "1,3");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("the produced state satisfies the authored collection postcondition"));
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-97", "FR-015-AC-102")]
fn unsupported_whole_object_axes_have_typed_refusals_and_no_harness() {
    use filament_contract_codegen::{
        CollectionUnsupportedReason as Reason, ObligationDisposition, UnsupportedObligation,
    };
    for (axis, reason) in [
        ("state", Reason::UnsupportedObjectState),
        ("parameter", Reason::UnsupportedOperationParameter),
        ("result", Reason::UnsupportedOperationResult),
    ] {
        let mut doc = document();
        let pre = match axis {
            "state" => {
                doc["types"][1]["fields"][1]["presence"] = json!("optional");
                ""
            }
            "parameter" => {
                doc["types"][1]["operations"][0]["params"][0]["typeRef"] =
                    json!("ix://filament/native/Integer");
                ""
            }
            "result" => {
                doc["types"][1]["operations"][0]["returns"] = json!({"typeRef":"ix://filament/native/String","nullable":false,"multiplicity":{"lower":1,"upper":1,"ordered":false,"unique":true}});
                ""
            }
            _ => unreachable!(),
        };
        let package = fixture(&doc, pre);
        let post = clauses(&package).into_iter().find(|id| matches!(package.term(id), Some(CheckedTerm::Application { operation, .. }) if operation.state_clause_kind().ok().flatten() == Some(filament_contract_model::StateClauseKind::Postcondition))).unwrap();
        let outcome = negotiate(&package, &[post]);
        let KaniObligationOutcome::Emitted {
            records,
            v2_clause_harnesses,
            collection_harnesses,
            ..
        } = outcome
        else {
            panic!("typed {axis} refusal")
        };
        assert!(v2_clause_harnesses.is_empty() && collection_harnesses.is_empty());
        assert!(
            matches!(&records[0].disposition, ObligationDisposition::Unsupported { reason: UnsupportedObligation::CollectionClaimNotRendered { reason: actual, .. } } if *actual == reason),
            "{axis}: {:?}",
            records[0].disposition
        );
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-99", "FR-029-AC-11")]
fn whole_object_precondition_totality_and_playback_keep_all_state_and_parameters() {
    let package = fixture(
        &document(),
        "pre Ready using v on M::Node::step { forall(item in self.z_items: item >= 1) }",
    );
    let ids = clauses(&package);
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = negotiate(&package, &ids)
    else {
        panic!("valid request")
    };
    let harness = v2_clause_harnesses
        .iter()
        .find(|harness| {
            harness.identity.kind == filament_contract_codegen::ObligationKind::Precondition
        })
        .unwrap_or_else(|| panic!("precondition context: {records:?}"));
    let context = harness.identity.collection_operation.as_ref().unwrap();
    assert_eq!(context.fields.len(), 3);
    assert_eq!(context.parameters.len(), 2);
    let executable = Executable::compile(harness);
    for draws in ["2,1,2,0,1,2,2,1", "2,0,1,0,1,2,2,1"] {
        let output = executable.run("must-not-call", draws, "");
        assert!(
            output.status.success(),
            "both true and false preconditions complete without invoking the subject: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let entries = [2_i64, 0, 1, 0, 1, 2, 2, 1]
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let bytes = if index == 4 || index == 7 {
                vec![u8::try_from(*value).unwrap()]
            } else {
                value.to_le_bytes().to_vec()
            };
            format!(
                "// {value}\nvec![{}],",
                bytes
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let transcript = format!("/// Test generated for harness `{}::{}`\n/// Check for `assertion`: \"\"the selected precondition completes a Boolean\"\"\nlet concrete_vals: Vec<Vec<u8>> = vec![\n{entries}\n];", harness.identity.module_symbol, harness.identity.harness_symbol);
    let limits = filament_contract_codegen::WitnessDecodeLimits {
        bytes: 4096,
        values: 8,
    };
    let playback = filament_contract_codegen::parse_assertion_playback(
        &transcript,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .unwrap();
    let (witness, settlement) =
        filament_contract_codegen::settle_v2_collection_precondition_falsification(
            harness, &playback, limits,
        )
        .unwrap();
    assert_eq!(
        witness,
        vec![
            (
                "self.z_items".into(),
                fsl_replay::WitnessValue::OrderedSet(vec![
                    fsl_replay::WitnessValue::Integer(0),
                    fsl_replay::WitnessValue::Integer(1)
                ])
            ),
            (
                "self.a_unread".into(),
                fsl_replay::WitnessValue::Boolean(true)
            ),
            ("self.m_count".into(), fsl_replay::WitnessValue::Integer(2)),
            ("limit".into(), fsl_replay::WitnessValue::Integer(2)),
            ("enabled".into(), fsl_replay::WitnessValue::Boolean(true)),
        ]
    );
    assert!(matches!(
        settlement,
        filament_contract_codegen::ReplaySettlement::CgDefect
    ));
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-101")]
fn unread_collection_bounds_and_full_width_integer_domains_are_not_replaced() {
    let mut doc = document();
    doc["types"][1]["fields"][2]["multiplicity"] =
        json!({"lower":0,"upper":9,"ordered":true,"unique":false});
    let package = fixture(&doc, "");
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = negotiate(&package, &clauses(&package))
    else {
        panic!("valid request")
    };
    assert!(v2_clause_harnesses.is_empty());
    assert!(matches!(records[0].disposition, filament_contract_codegen::ObligationDisposition::Unsupported {
        reason: filament_contract_codegen::UnsupportedObligation::CollectionClaimNotRendered { reason: filament_contract_codegen::CollectionUnsupportedReason::UnwindBelowCollectionBound { required:10, supplied:8 }, .. }
    }));
    let mut doc = document();
    doc["types"][0]["constraints"][0]["operands"]["value"] = json!(i64::MIN.to_string());
    doc["types"][0]["constraints"][1]["operands"]["value"] = json!(i64::MAX.to_string());
    let package = fixture(&doc, "");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    assert!(
        harness.rust.contents.contains("i64::MIN")
            || harness.rust.contents.contains("-9223372036854775808")
    );
    assert!(harness.rust.contents.contains("9223372036854775807"));
    let context = harness.identity.collection_operation.as_ref().unwrap();
    let encoded = serde_json::to_value(context).unwrap();
    assert_eq!(
        encoded["fields"][0]["bounds"]["element"]["minimum"],
        i64::MIN
    );
    assert_eq!(
        encoded["fields"][0]["bounds"]["element"]["maximum"],
        i64::MAX
    );
    let executable = Executable::compile(&harness);
    let output = executable.run(
        "healthy",
        "1,9223372036854775807,0,0,1,2,2,1",
        "9223372036854775807",
    );
    assert!(
        output.status.success(),
        "the real maximum remains in the generated domain: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = executable.run(
        "healthy",
        "1,-9223372036854775808,0,0,1,2,2,1",
        "-9223372036854775808",
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("the produced state satisfies the authored collection postcondition"),
        "the real minimum reaches the authored assertion; it was not assumed away"
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-99")]
fn retained_prestate_order_is_an_authored_obligation_separate_from_collection_domain() {
    let mut doc = document();
    doc["types"][1]["fields"][0]["multiplicity"]["lower"] = json!(2);
    let package = fixture_with_body(
        &doc,
        "",
        "forall(item in self.z_items: item >= 0) and self.z_items = pre(self.z_items)",
    );
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let executable = Executable::compile(&harness);
    let healthy = executable.run("healthy", "2,1,2,0,1,2,2,1", "1,2");
    assert!(
        healthy.status.success(),
        "same ordered members: {}",
        String::from_utf8_lossy(&healthy.stderr)
    );
    let reordered = executable.run("reorder", "2,1,2,0,1,2,2,1", "1,2");
    assert!(!reordered.status.success());
    let stderr = String::from_utf8_lossy(&reordered.stderr);
    assert!(stderr.contains("the produced state satisfies the authored collection postcondition"), "a valid reordered set passes inspection and fails only its order-preservation clause: {stderr}");
    assert!(!stderr.contains("every produced collection"));
    let below = executable.run("below-minimum", "2,1,2,0,1,2,2,1", "1,2");
    assert!(!below.status.success());
    assert!(String::from_utf8_lossy(&below.stderr).contains("every produced collection"));
}

#[test]
#[trace("TC-025", "FR-015-AC-47", "FR-015-AC-96", "FR-015-AC-100")]
fn whole_object_identity_regenerates_and_changes_with_unread_domains() {
    let package = fixture(&document(), "");
    let ids = clauses(&package);
    let generated = |unwind, alternate| {
        postcondition(negotiate_with_request(&package, &ids, alternate, unwind))
    };
    let first = generated(8, false);
    let same = generated(8, false);
    let changed_unwind = generated(9, false);
    let changed_subject = generated(8, true);
    assert_eq!(first, same);
    assert_eq!(first.rust.contents, same.rust.contents);
    assert_eq!(first.record.contents, same.record.contents);
    assert_ne!(first.identity, changed_unwind.identity);
    assert_ne!(first.record.contents, changed_unwind.record.contents);
    assert_ne!(first.identity, changed_subject.identity);
    assert_ne!(first.record.contents, changed_subject.record.contents);
    let mut doc = document();
    doc["types"][1]["fields"][1]["typeRef"] = json!(SMALL);
    let changed = fixture(&doc, "");
    let changed = postcondition(negotiate(&changed, &clauses(&changed)));
    assert_ne!(first.identity, changed.identity);
    assert_ne!(first.identity.module_symbol, changed.identity.module_symbol);
    let context = changed.identity.collection_operation.unwrap();
    assert!(matches!(
        context.fields[1].bounds,
        filament_contract_codegen::SymbolicBounds::Integer {
            minimum: 0,
            maximum: 3
        }
    ));
}

#[test]
#[trace("TC-025", "FR-015-AC-96")]
fn boolean_ordered_set_operation_draws_both_values_and_enforces_distinct_slots() {
    let mut doc = document();
    doc["types"][1]["fields"][0]["typeRef"] = json!("ix://filament/native/Boolean");
    doc["types"][1]["fields"][0]["multiplicity"]["upper"] = json!(2);
    let package = fixture_with_body(&doc, "", "exists(flag in self.z_items: flag != false)");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let executable = Executable::compile(&harness);
    for (draws, order) in [
        ("1,1,0,1,2,2,1", "1"),
        ("2,0,1,1,2,2,1", "0,1"),
        ("2,1,0,1,2,2,1", "1,0"),
    ] {
        let output = executable.run("healthy", draws, order);
        assert!(
            output.status.success(),
            "both Boolean values and both orders remain possible: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let output = executable.run("healthy", "1,0,1,1,2,2,1", "0");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("the produced state satisfies the authored collection postcondition"));
    let output = executable.run("healthy", "2,1,1,1,2,2,1", "1,1");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("symbolic input excluded"));
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-100")]
fn inherited_fields_retain_the_actual_declaring_node_in_whole_object_identity() {
    let mut doc = document();
    let base_id = "ix://ir1091.operation/domain/Base";
    let mut base = doc["types"][1].clone();
    base["identity"] = json!(base_id);
    base["displayName"] = json!("Base");
    base["origin"] = origin(base_id);
    base["operations"] = json!([]);
    let mut inherited = doc["types"][1]["fields"][0].clone();
    inherited["identity"] = json!(format!("{base_id}/z_items"));
    base["fields"] = json!([inherited]);
    doc["types"][1]["fields"].as_array_mut().unwrap().remove(0);
    doc["types"][1]["supertypes"] = json!([base_id]);
    doc["types"][1]["operations"][0]["frame"]["modifies"][0] = json!(format!("{base_id}/z_items"));
    doc["types"].as_array_mut().unwrap().push(base);
    let package = fixture(&doc, "");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    let context = harness.identity.collection_operation.unwrap();
    assert_eq!(context.fields.len(), 3);
    let inherited = context
        .fields
        .iter()
        .find(|field| field.field_name == "z_items")
        .unwrap();
    let own = context
        .fields
        .iter()
        .find(|field| field.field_name == "a_unread")
        .unwrap();
    assert_ne!(inherited.declaring_node_id, own.declaring_node_id);
    assert_eq!(
        package
            .model_object_fields(&inherited.declaring_node_id)
            .unwrap()
            .fields()
            .iter()
            .map(|field| field.name())
            .collect::<Vec<_>>(),
        ["z_items"]
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-99")]
fn postcondition_nonvacuity_accepts_intermediate_lengths_selected_by_sibling_preconditions() {
    let mut doc = document();
    doc["types"][1]["fields"][0]["typeRef"] = json!("ix://filament/native/Boolean");
    doc["types"][1]["fields"][0]["multiplicity"]["upper"] = json!(2);
    let package = fixture_with_body(&doc,
        "pre OnlyTrue using v on M::Node::step { forall(flag in self.z_items: flag != false) }\npre NonEmpty using v on M::Node::step { exists(flag in self.z_items: flag != false) }",
        "exists(flag in self.z_items: flag != false)");
    let harness = postcondition(negotiate(&package, &clauses(&package)));
    assert_eq!(
        harness
            .identity
            .collection_operation
            .as_ref()
            .unwrap()
            .preconditions
            .len(),
        2
    );
    let executable = Executable::compile(&harness);
    let output = executable.run_at_cover("1,1,0,1,2,2,1", "1");
    assert!(
        output.status.success(),
        "only length1 satisfies both sibling preconditions; it must witness the real cover: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-43", "FR-015-AC-96", "FR-015-AC-102")]
fn unsupported_sibling_refusal_names_the_exact_admitted_precondition() {
    let package = fixture(
        &document(),
        "pre Ready using v on M::Node::step { exists(item in self.z_items: item > limit) }",
    );
    let ids = clauses(&package);
    let pre = ids.iter().find(|id| matches!(package.term(id), Some(CheckedTerm::Application { operation, .. }) if operation.state_clause_kind().ok().flatten() == Some(filament_contract_model::StateClauseKind::Precondition))).unwrap();
    let post = ids.iter().find(|id| matches!(package.term(id), Some(CheckedTerm::Application { operation, .. }) if operation.state_clause_kind().ok().flatten() == Some(filament_contract_model::StateClauseKind::Postcondition))).unwrap();
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = negotiate(&package, std::slice::from_ref(post))
    else {
        panic!("valid request")
    };
    assert!(v2_clause_harnesses.is_empty());
    assert!(
        matches!(&records[0].disposition, filament_contract_codegen::ObligationDisposition::Unsupported {
        reason: filament_contract_codegen::UnsupportedObligation::CollectionClaimNotRendered {
            reason: filament_contract_codegen::CollectionUnsupportedReason::UnsupportedSiblingPrecondition { precondition }, ..
        }
    } if precondition == pre)
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-100")]
fn identity_binds_nonquantifier_conjuncts_and_assumed_precondition_meaning() {
    let variants = [
        (
            "",
            "forall(item in self.z_items: item >= 0) and self.m_count >= 1",
        ),
        (
            "",
            "forall(item in self.z_items: item >= 0) and self.m_count >= 2",
        ),
        (
            "pre Ready using v on M::Node::step { forall(item in self.z_items: item >= 0) and self.m_count >= 1 }",
            "forall(item in self.z_items: item >= 0)",
        ),
        (
            "pre Ready using v on M::Node::step { forall(item in self.z_items: item >= 0) and self.m_count >= 2 }",
            "forall(item in self.z_items: item >= 0)",
        ),
    ]
    .map(|(pre, body)| {
        let package = fixture_with_body(&document(), pre, body);
        postcondition(negotiate(&package, &clauses(&package)))
    });
    let filament_contract_codegen::CollectionOperationConditionIdentity::And(_, scalar) = &variants
        [1]
    .identity
    .collection_operation
    .as_ref()
    .unwrap()
    .condition
    else {
        panic!("the public identity retains the whole conjunction");
    };
    let filament_contract_codegen::CollectionOperationConditionIdentity::Scalar { expression } =
        scalar.as_ref()
    else {
        panic!("the public identity retains its scalar conjunct");
    };
    assert!(expression.contains("2_i64"));
    assert_ne!(variants[0].identity, variants[1].identity);
    assert_ne!(
        variants[0].identity.module_symbol,
        variants[1].identity.module_symbol
    );
    assert_ne!(variants[2].identity, variants[3].identity);
    assert_ne!(
        variants[2].identity.module_symbol,
        variants[3].identity.module_symbol
    );
    let context = variants[2].identity.collection_operation.as_ref().unwrap();
    assert_eq!(
        context.preconditions.len(),
        context.precondition_bodies.len()
    );
}

#[test]
#[trace("TC-025", "FR-015-AC-96", "FR-015-AC-99")]
fn boolean_literal_conjuncts_preserve_the_complete_collection_clause() {
    for body in [
        "true and forall(item in self.z_items: item >= 0)",
        "forall(item in self.z_items: item >= 0) and true",
    ] {
        let package = fixture_with_body(&document(), "", body);
        let harness = postcondition(negotiate(&package, &clauses(&package)));
        let executable = Executable::compile(&harness);
        let output = executable.run("healthy", "2,1,2,0,1,2,2,1", "1,2");
        assert!(
            output.status.success(),
            "inline Boolean before or after the quantifier: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Real operation-clause emissions driven by the global proof/cover inspection.
pub(crate) fn guard_sources() -> Vec<(&'static str, String)> {
    let package = fixture(
        &document(),
        "pre Ready using v on M::Node::step { forall(item in self.z_items: item >= 0) }",
    );
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = negotiate(&package, &clauses(&package))
    else {
        panic!("valid whole-object inspection request")
    };
    assert_eq!(v2_clause_harnesses.len(), 2);
    v2_clause_harnesses
        .into_iter()
        .map(|harness| {
            let family = match harness.identity.kind {
                filament_contract_codegen::ObligationKind::Precondition => {
                    "whole-object precondition"
                }
                filament_contract_codegen::ObligationKind::Postcondition => {
                    "whole-object postcondition"
                }
                _ => panic!("only the source-authored operation clauses are emitted"),
            };
            (family, harness.rust.contents)
        })
        .collect()
}

/// The claim a correct independent producer states for the postcondition of `document()`,
/// written from the document: parameters `limit` (`Small`, 0..=3) and `enabled` (Boolean), and
/// the three drawn `Node` fields. `z_items` is an ordered set of at most three, so its read
/// domain is the cardinality range (IR-1515 tracks that choice).
fn hand_written_claim(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
) -> V2ClauseObligationClaim {
    let declaring = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("the Node declaration")
        .node_id
        .clone();
    let entry = package
        .source_map()
        .iter()
        .find(|entry| &entry.node_id == clause)
        .expect("clause occurrence");
    let read = |field: &str, minimum: i64, maximum: i64| V2ClauseRead {
        declaring_node_id: declaring.clone(),
        field_name: field.to_owned(),
        minimum,
        maximum,
        element: None,
    };
    let sequence = |field: &str, minimum: i64, maximum: i64, low: i64, high: i64| V2ClauseRead {
        element: Some(V2ClauseElementDomain {
            minimum: low,
            maximum: high,
        }),
        ..read(field, minimum, maximum)
    };
    let parameter = |name: &str, minimum: i64, maximum: i64| V2ClauseParameter {
        name: name.to_owned(),
        minimum,
        maximum,
    };
    V2ClauseObligationClaim {
        obligation: fsl_package::ObligationIdentity::new(
            crate::common::v2_claim::resolved_key(package, clause),
            None,
            0,
        ),
        record: V2ClauseObligationRecord {
            occurrence: RequirementOccurrence {
                node_id: entry.node_id.clone(),
                role: entry.role.clone(),
                ordinal: entry.ordinal,
            },
            kind: ObligationKind::Postcondition,
            parameters: vec![parameter("limit", 0, 3), parameter("enabled", 0, 1)],
            state_reads: vec![
                sequence("z_items", 0, 3, 0, 3),
                read("a_unread", 0, 1),
                read("m_count", 0, 3),
            ],
        },
    }
}

fn collection_outcome(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
    claim: &V2ClauseObligationClaim,
    unwind: u32,
) -> KaniObligationOutcome {
    let link = linked_collection_fixture(package, claim, false);
    let item = ObligationItem::V2Clause {
        package,
        clause,
        claim,
        link: Some(link.as_link()),
        dependencies: None,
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
    .unwrap()
}

fn field_of(outcome: &KaniObligationOutcome) -> Option<V2ClauseClaimField> {
    match &outcome.records()[0].disposition {
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseClaimMismatch { field, .. },
        } => Some(*field),
        _ => None,
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-48", "FR-015-AC-134")]
fn whole_object_claim_is_carried_and_every_record_member_is_cross_checked() {
    let package = fixture(&document(), "");
    let [clause] = clauses(&package).try_into().expect("one postcondition");
    let claim = hand_written_claim(&package, &clause);
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = collection_outcome(&package, &clause, &claim, 8)
    else {
        panic!("the matching hand-written claim emits");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one whole-object harness");
    };
    assert_eq!(harness.obligation, claim.obligation, "carried unchanged");
    assert!(
        harness.identity.collection_operation.is_some(),
        "collection route"
    );

    let mut cases = Vec::new();
    let mut occurrence = claim.clone();
    occurrence.record.occurrence.ordinal += 1;
    cases.push((occurrence, V2ClauseClaimField::Occurrence));
    let mut kind = claim.clone();
    kind.record.kind = ObligationKind::Precondition;
    cases.push((kind, V2ClauseClaimField::Kind));
    let mut renamed = claim.clone();
    renamed.record.parameters[0].name = "bound".to_owned();
    cases.push((renamed, V2ClauseClaimField::Parameters));
    let mut domain = claim.clone();
    domain.record.parameters[0].maximum = 4;
    cases.push((domain, V2ClauseClaimField::Parameters));
    let mut dropped = claim.clone();
    dropped.record.parameters.pop();
    cases.push((dropped, V2ClauseClaimField::Parameters));
    let mut cardinality = claim.clone();
    cardinality.record.state_reads[0].maximum = 4;
    cases.push((cardinality, V2ClauseClaimField::StateReads));
    let mut field = claim.clone();
    field.record.state_reads[1].field_name = "a_other".to_owned();
    cases.push((field, V2ClauseClaimField::StateReads));
    let mut declaring = claim.clone();
    declaring.record.state_reads[2].declaring_node_id = clause.clone();
    cases.push((declaring, V2ClauseClaimField::StateReads));
    let mut unread = claim.clone();
    unread.record.state_reads.remove(1);
    cases.push((unread, V2ClauseClaimField::StateReads));
    for (changed, expected) in cases {
        assert_eq!(changed.obligation, claim.obligation);
        let outcome = collection_outcome(&package, &clause, &changed, 8);
        assert_eq!(field_of(&outcome), Some(expected));
        assert!(matches!(
            &outcome,
            KaniObligationOutcome::Emitted { v2_clause_harnesses, .. } if v2_clause_harnesses.is_empty()
        ));
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-48")]
fn a_record_mismatch_is_reported_ahead_of_a_render_refusal() {
    let package = fixture(&document(), "");
    let [clause] = clauses(&package).try_into().expect("one postcondition");
    let claim = hand_written_claim(&package, &clause);
    // An unwind bound below the collection's capacity refuses at render time.
    let control = collection_outcome(&package, &clause, &claim, 1);
    assert_eq!(
        field_of(&control),
        None,
        "the matching claim meets only the render refusal"
    );
    assert!(matches!(
        control.records()[0].disposition,
        ObligationDisposition::Unsupported { .. }
    ));
    let mut changed = claim.clone();
    changed.record.parameters[1].maximum = 2;
    let outcome = collection_outcome(&package, &clause, &changed, 1);
    assert_eq!(field_of(&outcome), Some(V2ClauseClaimField::Parameters));
}

/// The selected clause's state reads, from a record mismatch's `selected` diagnostic.
fn selected_reads(outcome: &KaniObligationOutcome) -> Option<Vec<V2ClauseRead>> {
    match &outcome.records()[0].disposition {
        ObligationDisposition::Unsupported {
            reason:
                UnsupportedObligation::V2ClauseClaimMismatch {
                    selected: Some(selected),
                    ..
                },
        } => Some(selected.state_reads.clone()),
        _ => None,
    }
}

fn assert_refused_on_state_reads(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
    changed: &V2ClauseObligationClaim,
    what: &str,
) -> Vec<V2ClauseRead> {
    let outcome = collection_outcome(package, clause, changed, 8);
    assert_eq!(
        field_of(&outcome),
        Some(V2ClauseClaimField::StateReads),
        "{what}"
    );
    assert!(
        matches!(
            &outcome,
            KaniObligationOutcome::Emitted { v2_clause_harnesses, .. } if v2_clause_harnesses.is_empty()
        ),
        "{what}: no harness"
    );
    selected_reads(&outcome).expect("the refusal carries the selected reads")
}

/// The base document with `z_items` (cardinality 0..=3) holding elements `Int[1, 9]`: an element
/// domain with a nonzero minimum and a range distinct from the cardinality range.
fn element_document() -> Value {
    let mut doc = document();
    let item = "ix://ir1091.operation/domain/Item";
    let mut ty = doc["types"][0].clone();
    ty["identity"] = json!(item);
    ty["displayName"] = json!("Item");
    ty["origin"] = origin(item);
    ty["constraints"][0]["identity"] = json!(format!("{item}/min"));
    ty["constraints"][0]["operands"]["value"] = json!("1");
    ty["constraints"][1]["identity"] = json!(format!("{item}/max"));
    ty["constraints"][1]["operands"]["value"] = json!("9");
    doc["types"].as_array_mut().unwrap().push(ty);
    doc["types"][1]["fields"][0]["typeRef"] = json!(item);
    doc
}

#[test]
#[trace("TC-025", "FR-015-AC-133")]
fn sequence_field_read_domain_is_cardinality_range_plus_element_domain() {
    let package = fixture(&element_document(), "");
    let [clause] = clauses(&package).try_into().expect("one postcondition");
    let mut claim = hand_written_claim(&package, &clause);
    let element = |low: i64, high: i64| {
        Some(V2ClauseElementDomain {
            minimum: low,
            maximum: high,
        })
    };
    // The record is written by hand: `z_items` has cardinality 0..=3 and elements Int[1, 9];
    // the scalar reads carry no element domain.
    claim.record.state_reads[0].element = element(1, 9);
    assert_eq!(claim.record.state_reads.len(), 3);
    assert_eq!(
        (
            claim.record.state_reads[0].minimum,
            claim.record.state_reads[0].maximum
        ),
        (0, 3)
    );
    assert!(claim.record.state_reads[1..]
        .iter()
        .all(|read| read.element.is_none()));

    // (a) control: the matching record is admitted and a harness is generated.
    assert!(matches!(
        collection_outcome(&package, &clause, &claim, 8),
        KaniObligationOutcome::Emitted { v2_clause_harnesses, .. } if v2_clause_harnesses.len() == 1
    ));

    // (b) element maximum 9 -> 8, cardinality unchanged.
    let mut maximum = claim.clone();
    maximum.record.state_reads[0].element = element(1, 8);
    let selected = assert_refused_on_state_reads(&package, &clause, &maximum, "element maximum");
    // The refusal's selected diagnostic carries the element domain (nonzero minimum, range
    // distinct from the cardinality range), and none for a scalar.
    assert_eq!(selected[0].element, element(1, 9));
    assert_eq!(
        (selected[0].minimum, selected[0].maximum),
        (0, 3),
        "cardinality range is kept apart"
    );
    assert!(selected[1..].iter().all(|read| read.element.is_none()));

    // (c) element Int[1, 9] -> the Boolean pair, cardinality unchanged.
    let mut boolean = claim.clone();
    boolean.record.state_reads[0].element = element(0, 1);
    assert_refused_on_state_reads(&package, &clause, &boolean, "Boolean element");

    // (d) cardinality maximum 3 -> 2, element domain unchanged.
    let mut cardinality = claim.clone();
    cardinality.record.state_reads[0].maximum = 2;
    assert_refused_on_state_reads(&package, &clause, &cardinality, "cardinality");

    // (f) element minimum 1 -> 2, maximum unchanged.
    let mut minimum = claim.clone();
    minimum.record.state_reads[0].element = element(2, 9);
    assert_refused_on_state_reads(&package, &clause, &minimum, "element minimum");

    // (g) the cardinality range copied into the element domain.
    let mut copied = claim.clone();
    copied.record.state_reads[0].element = element(0, 3);
    assert_refused_on_state_reads(&package, &clause, &copied, "cardinality copied as element");

    // A sequence field recorded without an element domain, and a scalar field given one.
    let mut missing = claim.clone();
    missing.record.state_reads[0].element = None;
    assert_refused_on_state_reads(&package, &clause, &missing, "missing element domain");
    let mut invented = claim.clone();
    invented.record.state_reads[2].element = element(1, 9);
    assert_refused_on_state_reads(&package, &clause, &invented, "scalar given an element");
}

#[test]
#[trace("TC-025", "FR-015-AC-133")]
fn boolean_element_domain_is_the_pair_zero_and_one() {
    let mut doc = document();
    doc["types"][1]["fields"][0]["typeRef"] = json!("ix://filament/native/Boolean");
    doc["types"][1]["fields"][0]["multiplicity"]["upper"] = json!(2);
    let package = fixture_with_body(&doc, "", "exists(flag in self.z_items: flag != false)");
    let [clause] = clauses(&package).try_into().expect("one postcondition");
    let mut claim = hand_written_claim(&package, &clause);
    claim.record.state_reads[0].maximum = 2;
    claim.record.state_reads[0].element = Some(V2ClauseElementDomain {
        minimum: 0,
        maximum: 1,
    });
    assert!(matches!(
        collection_outcome(&package, &clause, &claim, 8),
        KaniObligationOutcome::Emitted { v2_clause_harnesses, .. } if v2_clause_harnesses.len() == 1
    ));
    let mut wider = claim.clone();
    wider.record.state_reads[0].element = Some(V2ClauseElementDomain {
        minimum: 0,
        maximum: 2,
    });
    assert_refused_on_state_reads(&package, &clause, &wider, "wider than the Boolean pair");
}

/// The base document plus a drawn field `grid` of type `grid_type` (a sequence type when nested).
fn document_with_grid(nested: bool) -> Value {
    let mut doc = document();
    let grid = "ix://ir1091.operation/domain/Grid";
    if nested {
        doc["types"].as_array_mut().unwrap().push(json!({"identity":grid,"displayName":"Grid","kind":"sequence","items":SMALL,"roles":[],"origin":origin(grid),"extensions":[],"unknownPolicy":"reject","constraints":[]}));
    }
    let mut field = doc["types"][1]["fields"][1].clone();
    field["identity"] = json!(format!("{OBJECT}/grid"));
    field["name"] = json!("grid");
    field["typeRef"] = json!(if nested { grid } else { SMALL });
    field["multiplicity"] = json!({"lower":0,"upper":2,"ordered":true,"unique":false});
    doc["types"][1]["fields"]
        .as_array_mut()
        .unwrap()
        .push(field);
    doc
}

fn refusal_reason(
    package: &CheckedPackageV2,
) -> Option<filament_contract_codegen::CollectionUnsupportedReason> {
    let [clause] = clauses(package).try_into().expect("one postcondition");
    // A hand-written record that omits `grid`: a record comparison would name StateReads.
    let claim = hand_written_claim(package, &clause);
    match &collection_outcome(package, &clause, &claim, 8).records()[0].disposition {
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered { reason, .. },
        } => Some(reason.clone()),
        _ => None,
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-133")]
fn nested_sequences_stay_refused_ahead_of_any_record_comparison() {
    use filament_contract_codegen::CollectionUnsupportedReason as Reason;
    // Control: a one-level `grid` is a drawn field that this record omits, so it is compared
    // and refused as a record mismatch, not as an unsupported shape.
    let one_level = fixture(&document_with_grid(false), "");
    let [clause] = clauses(&one_level).try_into().expect("one postcondition");
    let claim = hand_written_claim(&one_level, &clause);
    assert_eq!(
        field_of(&collection_outcome(&one_level, &clause, &claim, 8)),
        Some(V2ClauseClaimField::StateReads)
    );
    assert_eq!(refusal_reason(&one_level), None);
    // (e) a drawn field whose element is itself a sequence: UnsupportedObjectState.
    let nested = fixture(&document_with_grid(true), "");
    assert_eq!(
        refusal_reason(&nested),
        Some(Reason::UnsupportedObjectState)
    );
    // (e2) the quantified field has a sequence element: UnsupportedFieldType.
    let quantified = fixture_with_body(
        &document_with_grid(true),
        "",
        "forall(row in self.grid: true)",
    );
    assert_eq!(
        refusal_reason(&quantified),
        Some(Reason::UnsupportedFieldType)
    );
}

pub(crate) fn package_with_imported_operation_clause(preconditions: &str) -> CheckedPackageV2 {
    let mut doc = document();
    let object = doc["types"]
        .as_array_mut()
        .expect("domain types")
        .iter_mut()
        .find(|ty| ty["identity"] == OBJECT)
        .expect("Node model type");
    object["clauses"] = json!([{
        "identity": format!("{OBJECT}/ImportedReady"),
        "language": "filament",
        "clauseId": "ImportedReady",
        "text": "self.m_count >= 2",
        "origin": origin(&format!("{OBJECT}/ImportedReady"))
    }]);
    object["operations"][0]["pre"] = json!(["ImportedReady"]);
    fixture(&doc, preconditions)
}

/// Trace: FSpec-FR-341-AC-21.
#[trace("FSpec-FR-341-AC-21")]
#[test]
fn imported_operation_clause_does_not_generate_a_local_operation_obligation() {
    let package = package_with_imported_operation_clause(
        "pre LocalReady using v on M::Node::step { self.m_count <= 1 }",
    );
    let imported = clauses(&package)
        .into_iter()
        .find(|clause| {
            matches!(package.term(clause), Some(CheckedTerm::Application { operation, .. })
                if operation.imported_operation_clause().ok().flatten()
                    == Some(filament_contract_model::CheckedImportedOperationClause { position: 0 }))
        })
        .expect("checked package contains its imported operation clause");
    let body = package.term(&imported).expect("imported clause body");
    assert!(matches!(
        body,
        CheckedTerm::Application { operation, .. }
            if operation.state_clause_kind().ok().flatten()
                == Some(filament_contract_model::StateClauseKind::Precondition)
    ));

    let outcome = negotiate(&package, std::slice::from_ref(&imported));
    let [record] = outcome.records() else {
        panic!("one imported operation clause must be accounted");
    };
    assert!(
        matches!(
            &record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseConditionNotRendered { node_id }
            } if node_id == &imported
        ),
        "imported operation clause was generated as a local obligation: {outcome:?}"
    );

    let frame_request = filament_contract_codegen::StateFrameRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
            Duration::from_secs(600),
        ),
        package: &package,
        clause: &imported,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &package, &imported, "deposit",
        )
        .as_link(),
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    assert!(matches!(
        filament_contract_codegen::generate_state_frame_obligations(crate::generation_context::generation_context!(),
            &frame_request,
            crate::common::state_frame_identities::roles(),
        ),
        Err(filament_contract_codegen::StateFrameRefusal::ConditionNotSupported { at })
            if at == imported
    ));
}

/// FR-015 node-key validation takes precedence over imported-clause refusal.
#[trace("FR-015-AC-135", "FR-015-AC-136", "FSpec-FR-341-AC-21")]
#[test]
fn imported_operation_clause_with_foreign_key_keeps_node_key_refusal() {
    let package = package_with_imported_operation_clause(
        "pre LocalReady using v on M::Node::step { self.m_count <= 1 }",
    );
    let imported = clauses(&package)
        .into_iter()
        .find(|clause| {
            matches!(package.term(clause), Some(CheckedTerm::Application { operation, .. })
                if operation.imported_operation_clause().ok().flatten()
                    == Some(filament_contract_model::CheckedImportedOperationClause { position: 0 }))
        })
        .expect("checked package contains its imported operation clause");
    let local = clauses(&package)
        .into_iter()
        .find(|clause| {
            matches!(package.term(clause), Some(CheckedTerm::Application { operation, .. })
                if operation.state_clause_kind().ok().flatten()
                    == Some(filament_contract_model::StateClauseKind::Precondition)
                    && operation.imported_operation_clause().ok().flatten().is_none())
        })
        .expect("checked package contains its local sibling precondition");
    let mut claim = crate::common::v2_claim::claim_for(&package, &imported);
    claim.obligation = fsl_package::ObligationIdentity::new(
        crate::common::v2_claim::resolved_key(&package, &local),
        None,
        0,
    );
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &imported,
        claim: &claim,
        link: None,
        dependencies: None,
    };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("valid request");
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNodeKeyMismatch { node_id }
        } if node_id == &imported
    ));
}

/// Trace: FSpec-FR-341-AC-21.
#[trace("FSpec-FR-341-AC-21")]
#[test]
fn constrained_method_refuses_imported_operation_preconditions() {
    use filament_contract_codegen::{
        ConstrainedClauseSelection, ConstrainedMethodRequest, ConstrainedOperationBinding,
    };
    use fsl_replay::SnapshotValue;

    let package = package_with_imported_operation_clause(
        "invariant Safe using v on M::Node at current { self.m_count >= 0 }",
    );
    let clause = |kind| {
        clauses(&package)
            .into_iter()
            .find(|id| {
                matches!(package.term(id), Some(CheckedTerm::Application { operation, .. })
                    if operation.state_clause_kind().ok().flatten() == Some(kind))
            })
            .unwrap_or_else(|| panic!("missing {kind:?} clause"))
    };
    let safety = clause(filament_contract_model::StateClauseKind::Invariant);
    let context = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.semantic_form.as_ref() == "object_type")
        .expect("selected model object")
        .node_id
        .clone();
    let initial = std::collections::BTreeMap::from([
        ("a_unread".to_owned(), SnapshotValue::boolean(false)),
        ("m_count".to_owned(), SnapshotValue::integer("0")),
        (
            "z_items".to_owned(),
            SnapshotValue::collection(filament_exact::CollectionKind::OrderedSet, Vec::new()),
        ),
    ]);
    let operations = [ConstrainedOperationBinding {
        declaring_node: &context,
        name: "step",
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &package, &safety, "deposit",
        )
        .as_link(),
    }];
    let request = ConstrainedMethodRequest {
        safety: ConstrainedClauseSelection {
            package: &package,
            clause: &safety,
        },
        constraint: None,
        context: &context,
        initial: &initial,
        operations: &operations,
        maximum_steps: 1,
        evaluator_limits: filament_exact::ScalarLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
            work_units: u64::MAX,
            result_units: u64::MAX,
            projection_bytes: u64::MAX,
        },
        census_work: 100_000,
    };
    let item = ObligationItem::ConstrainedMethod { request: &request };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("valid constrained request");
    let [record] = outcome.records() else {
        panic!("one constrained method must be accounted");
    };
    assert!(
        matches!(
            &record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::ConstrainedMethod {
                    reason: filament_contract_codegen::ConstrainedMethodRefusal::Condition
                }
            }
        ),
        "constrained method treated imported requires as local: {outcome:?}"
    );
}

fn package_with_imported_clause_for_step_and_other(preconditions: &str) -> CheckedPackageV2 {
    let mut doc = document();
    let types = doc["types"].as_array_mut().expect("domain types");
    let node_index = types
        .iter()
        .position(|ty| ty["identity"] == OBJECT)
        .expect("Node model type");
    let mut other = types[node_index].clone();
    const OTHER_OBJECT: &str = "ix://ir1091.operation/domain/OtherNode";
    other["identity"] = json!(OTHER_OBJECT);
    other["displayName"] = json!("OtherNode");
    other["origin"] = origin(OTHER_OBJECT);
    other["fields"] = json!([]);
    other["operations"] = json!([]);
    other["constraints"] = json!([]);
    types.push(other);
    let object = &mut types[node_index];
    object["clauses"] = json!([{
        "identity": format!("{OBJECT}/ImportedReady"),
        "language": "filament",
        "clauseId": "ImportedReady",
        "text": "self.m_count >= 2",
        "origin": origin(&format!("{OBJECT}/ImportedReady"))
    }]);
    object["operations"][0]["pre"] = json!(["ImportedReady"]);
    fixture(&doc, preconditions)
}

/// Trace: an imported clause for another operation does not block the selected local method.
#[trace("FSpec-FR-341-AC-21")]
#[test]
fn constrained_method_ignores_unrelated_imported_operation_precondition() {
    use filament_contract_codegen::{
        ConstrainedClauseSelection, ConstrainedMethodRequest, ConstrainedOperationBinding,
    };
    let package = package_with_imported_clause_for_step_and_other(
        "invariant Safe using v on M::OtherNode at current { true }",
    );
    let safety = clauses(&package)
        .into_iter()
        .find(|id| {
            matches!(package.term(id), Some(CheckedTerm::Application { operation, .. })
                if operation.state_clause_kind().ok().flatten()
                    == Some(filament_contract_model::StateClauseKind::Invariant))
        })
        .expect("safety invariant");
    let context = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.semantic_form.as_ref() == "object_type"
                && package
                    .model_object_fields(&node.node_id)
                    .is_ok_and(|fields| fields.fields().is_empty())
        })
        .expect("selected model object")
        .node_id
        .clone();
    let initial = std::collections::BTreeMap::new();
    let operations: [ConstrainedOperationBinding<'_>; 0] = [];
    let request = ConstrainedMethodRequest {
        safety: ConstrainedClauseSelection {
            package: &package,
            clause: &safety,
        },
        constraint: None,
        context: &context,
        initial: &initial,
        operations: &operations,
        maximum_steps: 1,
        evaluator_limits: filament_exact::ScalarLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
            work_units: u64::MAX,
            result_units: u64::MAX,
            projection_bytes: u64::MAX,
        },
        census_work: 100_000,
    };
    let item = ObligationItem::ConstrainedMethod { request: &request };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                Duration::from_secs(600),
            ),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("valid constrained request");
    assert!(
        matches!(
            &outcome.records()[0].disposition,
            ObligationDisposition::Supported { .. }
        ),
        "unrelated imported precondition blocked a local method: {outcome:?}"
    );
}
