//! FR-049 enum scalar comparison harnesses over a genuine FSL source admitted through Contract IR.

use filament_contract_codegen::{
    EnumCapability, EnumScalarHarness, EnumScalarOutcome, EnumScalarRefusal, EnumScalarRequest,
    KaniRunOutcome, decode_enum_falsification, generate_enum_scalar_harness,
    parse_assertion_playback,
};
use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use ix_trace_rs::trace;

fn output_owner() -> fsl_foundation::budget::OutputAdmission {
    fsl_foundation::budget::OutputAdmission::new(fsl_foundation::budget::OutputAdmissionLimits {
        work_units: 1_000_000,
        output_bytes: 1_000_000,
    })
}

use super::admitted_enum_equality::application;
use super::admitted_enum_equality::checked;
use super::admitted_enum_fixture::compile;
use super::routed_generation::{admitted_routing_input_with_context_roots, kani_parts, route};

const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
profile v = \"filament.value.complete/v1\";\n\
ordered enum Level { LOW, MID, HIGH }\n\
enum Color { RED, GREEN, BLUE }\n\
function lt using v(a: Level, b: Level): Boolean pure { a < b }\n\
function le using v(a: Level, b: Level): Boolean pure { a <= b }\n\
function gt using v(a: Level, b: Level): Boolean pure { a > b }\n\
function ge using v(a: Level, b: Level): Boolean pure { a >= b }\n\
function eq using v(a: Level, b: Level): Boolean pure { a = b }\n\
function ne using v(a: Level, b: Level): Boolean pure { a != b }\n\
function color_eq using v(a: Color, b: Color): Boolean pure { a = b }\n\
function color_ne using v(a: Color, b: Color): Boolean pure { a != b }\n\
function guarded_lt using v(flag: Boolean, a: Level, b: Level): Boolean pure { if flag then a < b else false }\n\
function float_eq using v(a: Float64[nearest-even], b: Float64[nearest-even]): Boolean pure { a = b }\n\
function float_add using v(a: Float64[nearest-even], b: Float64[nearest-even]): Float64[nearest-even] pure { a + b }\n\
function not_enum using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure { a < b }\n\
function bool_and using v(a: Boolean, b: Boolean): Boolean pure { a and b }\n\
function text_eq using v(a: Text[0, 16; nfc], b: Text[0, 16; nfc]): Boolean pure { a = b }\n\
function seq_eq using v(a: Sequence<Int[0, 9]>[0, 3], b: Sequence<Int[0, 9]>[0, 3]): Boolean pure { a = b }\n";

struct Corpus {
    compiled: fsl_replay::EmittedUnit<fsl_replay::AdmittedContext>,
    package: CheckedPackageV2,
    bounds: filament_exact::Bounds,
    storage: filament_exact::StorageBudget,
}

fn corpus() -> Corpus {
    let compiled = compile(SOURCE);
    let package = checked(&compiled, &[]);
    Corpus {
        compiled,
        package,
        bounds: filament_exact::Bounds::new(
            filament_exact::ValueLimits::default(),
            filament_exact::Cancel::new(),
        ),
        storage: filament_exact::StorageBudget::new(
            filament_exact::StorageClass::Workspace,
            1 << 24,
        ),
    }
}

impl Corpus {
    fn node(&self, function: &str) -> CheckedNodeId {
        application(&self.package, function)
    }

    fn outcome(&self, function: &str, with_context: bool) -> EnumScalarOutcome {
        self.outcome_with(
            function,
            with_context,
            crate::common::proof_ceilings::proof_ceilings(),
        )
    }

    fn outcome_with(
        &self,
        function: &str,
        with_context: bool,
        ceilings: filament_contract_codegen::ProofCeilings,
    ) -> EnumScalarOutcome {
        generate_enum_scalar_harness(&EnumScalarRequest {
            bounds: &self.bounds,
            storage: &self.storage,
            source: &self.package,
            context: with_context.then(|| self.compiled.context()),
            node_id: &self.node(function),
            ceilings,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
            requirement_occurrence: None,
            has_path_condition: false,
            ordinal: 0,
        })
    }

    /// The corpus case through the routed path: FSL, Contract IR, `generate_routed_admitted`.
    fn routed(
        &self,
        functions: &[&str],
        admitted: bool,
    ) -> filament_contract_codegen::RoutedGeneration {
        self.routed_guarded(functions, admitted, None)
    }

    /// As [`Self::routed`]; the item at the given position carries the path condition
    /// `parameter holds`, with the parameter's node a context root of the package.
    fn routed_guarded(
        &self,
        functions: &[&str],
        admitted: bool,
        guarded: Option<(usize, &str)>,
    ) -> filament_contract_codegen::RoutedGeneration {
        let guard_node = guarded.map(|(_, parameter)| {
            self.package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    self.package
                        .parameter_declaration(&node.node_id)
                        .is_ok_and(|declaration| &*declaration.name == parameter)
                })
                .expect("the guard parameter node")
                .node_id
                .clone()
        });
        let items = functions
            .iter()
            .enumerate()
            .map(|(index, function)| route(index, &self.node(function)))
            .collect::<Vec<_>>();
        let roots = match (&guard_node, guarded) {
            (Some(node), Some((position, _))) => vec![(position, node.clone())],
            _ => Vec::new(),
        };
        let input = admitted_routing_input_with_context_roots(&self.package, &items, &roots);
        let mut records = std::collections::BTreeMap::new();
        let items = items
            .into_iter()
            .zip(input.positions.iter().filter(|position| {
                matches!(
                    position,
                    filament_contract_codegen::ContractRequestPosition::DriverItem { .. }
                )
            }))
            .map(|(item, position)| {
                let filament_contract_codegen::ContractRequestPosition::DriverItem {
                    result_selection,
                    node_id,
                } = position
                else {
                    panic!("a driver position, got {position:?}");
                };
                let ordinal = self
                    .package
                    .source_map()
                    .iter()
                    .find(|entry| {
                        &entry.node_id == node_id
                            && entry.role == filament_contract_model::CheckedOccurrenceRole::Expression
                    })
                    .expect("the node has an expression occurrence")
                    .ordinal;
                let occurrence = filament_contract_codegen::RequirementOccurrence {
                    node_id: node_id.clone(),
                    role: filament_contract_model::CheckedOccurrenceRole::Expression,
                    ordinal,
                };
                let path_condition = match (&guard_node, guarded) {
                    (Some(node), Some((position, _))) if position == item.request_index => {
                        let ordinal = self
                            .package
                            .source_map()
                            .iter()
                            .find(|entry| {
                                &entry.node_id == node
                                    && entry.role
                                        == filament_contract_model::CheckedOccurrenceRole::Expression
                            })
                            .expect("the guard has an expression occurrence")
                            .ordinal;
                        vec![filament_contract_codegen::RequirementGuard {
                            occurrence: filament_contract_codegen::RequirementOccurrence {
                                node_id: node.clone(),
                                role: filament_contract_model::CheckedOccurrenceRole::Expression,
                                ordinal,
                            },
                            holds: true,
                        }]
                    }
                    _ => Vec::new(),
                };
                let result_bound = self
                    .package
                    .resolved_graph()
                    .nodes
                    .iter()
                    .find(|node| &node.node_id == node_id)
                    .expect("the node")
                    .semantic_type
                    .clone();
                records.insert(
                    occurrence.clone(),
                    filament_contract_codegen::RequirementRecordInput {
                        result_bound: result_bound.clone(),
                        conversion_context: None,
                        path_condition: path_condition.clone(),
                    },
                );
                item.with_scalar_selection(&input.package, result_selection.clone())
                    .with_requirement(filament_contract_codegen::RoutedRequirement {
                        occurrence,
                        result_bound,
                        conversion_context: None,
                        path_condition,
                    })
            })
            .collect::<Vec<_>>();
        let records = filament_contract_codegen::RequirementRecords::new(records);
        let contexts = filament_contract_codegen::GenerationContexts {
            kani: Some(filament_contract_codegen::KaniGenerationContext {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
                requirement_records: &records,
            }),
        };
        if admitted {
            filament_contract_codegen::generate_routed_admitted(
                crate::generation_context::generation_context!(),
                input.source,
                &input.package,
                &input.positions,
                &items,
                &contexts,
                self.compiled.context(),
                false,
            )
        } else {
            filament_contract_codegen::generate_routed(
                crate::generation_context::generation_context!(),
                input.source,
                &input.package,
                &input.positions,
                &items,
                &contexts,
            )
        }
        .expect("the routed call generates")
    }

    /// The routed harness of one corpus function and the manifest its crate builds under.
    fn routed_harness(
        &self,
        function: &str,
    ) -> (
        filament_contract_codegen::KaniScalarObligationHarness,
        filament_contract_codegen::Artifact,
    ) {
        let generation = self.routed(&[function], true);
        let manifest = generation
            .oracle_artifacts
            .as_ref()
            .and_then(|artifacts| artifacts.iter().find(|a| a.path == "Cargo.toml"))
            .expect("the oracle crate manifest")
            .clone();
        let (record, harness) = kani_parts(&generation.items[0].output);
        (
            harness
                .unwrap_or_else(|| panic!("a harness, got {:?}", record.disposition))
                .clone(),
            manifest,
        )
    }

    fn harness(&self, function: &str) -> EnumScalarHarness {
        match self.outcome(function, true) {
            EnumScalarOutcome::Supported(harness) => *harness,
            EnumScalarOutcome::Refused(refusal) => panic!("{function} refused: {refusal:?}"),
            EnumScalarOutcome::Stopped(stop) => panic!("{function} stopped: {stop:?}"),
        }
    }
}

/// Compile the sibling corpus, with an optional admitted floor-division law and claim.
fn sibling_corpus(with_division: bool) -> Corpus {
    let source = format!(
        "{SOURCE}\
         function int_eq using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure {{ a = b }}\n\
         function bool_implies using v(a: Boolean, b: Boolean): Boolean pure {{ a implies b }}\n\
         {}",
        if with_division {
            "function division_sibling using v(a: Int[-8, 7], b: Int[-3, 3]): Integer pure { if b != 0 then a div b else 0 }\n"
        } else {
            ""
        }
    );
    let packages = crate::empty_model_packages();
    let dependencies = fsl_replay::DependencyInput::default();
    let bounds = filament_exact::Bounds::new(
        filament_exact::ValueLimits::default(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "storage.builder_bytes"),
    );
    let unit = fsl_replay::CompileUnit {
        source: fsl_replay::SourceIdentity::new("test", "ir854-sibling-identity.native"),
        package_name: "ir854-sibling-identity".to_owned(),
        path: "ir854-sibling-identity.native",
        bytes: source.as_bytes(),
    };
    let compiled = if with_division {
        let selection = fsl_replay::admit_integer_division(
            &[fsl_replay::DefinitionRole::IntegerDivisionFloor.reference()],
            None,
        )
        .expect("FSL admits the floor division law");
        fsl_replay::compile_admitted(
            fsl_replay::CompileRequest {
                unit,
                packages: &packages,
                dependencies: &dependencies,
                execution_points: None,
                temporal_selections: &[],
                integer_division: Some(&selection),
                limits: fsl_replay::StageLimits::default(),
                replay_limits: fsl_replay::ReplayLimits::default(),
            },
            &exec,
        )
        .expect("FSL compiles the comparison siblings and division claim")
    } else {
        fsl_replay::compile_admitted(
            fsl_replay::CompileRequest::new(
                unit,
                &packages,
                &dependencies,
                fsl_replay::StageLimits::default(),
                fsl_replay::ReplayLimits::default(),
            ),
            &exec,
        )
        .expect("FSL compiles the comparison siblings without division")
    };
    let package = checked(&compiled, &[]);
    Corpus {
        compiled,
        package,
        bounds: filament_exact::Bounds::new(
            filament_exact::ValueLimits::default(),
            filament_exact::Cancel::new(),
        ),
        storage: filament_exact::StorageBudget::new(
            filament_exact::StorageClass::Workspace,
            1 << 24,
        ),
    }
}

/// A division claim does not change the routed harness bytes of the other scalar comparison
/// families: integer, Boolean, ordered and unordered enum, and IEEE float.
#[trace("TC-071", "FR-057-AC-11")]
#[test]
fn a_division_claim_leaves_comparison_boolean_enum_and_float_siblings_byte_identical() {
    let baseline = sibling_corpus(false);
    let corpus = sibling_corpus(true);
    let siblings = [
        "not_enum",
        "int_eq",
        "bool_implies",
        "lt",
        "eq",
        "color_eq",
        "float_eq",
    ];
    let before = baseline.routed(&siblings, true);
    let mut with_division = siblings.to_vec();
    with_division.push("division_sibling");
    let mixed = corpus.routed(&with_division, true);
    for (index, function) in siblings.iter().enumerate() {
        let (mixed_record, mixed_harness) = kani_parts(&mixed.items[index].output);
        let (alone_record, alone_harness) = kani_parts(&before.items[index].output);
        // FSL's division law changes internal node-path indexes even where the authored source
        // range is unchanged; retain and compare the source-backed subject identity here.
        let filament_contract_codegen::ObligationSubject::CheckedNode {
            source_map: mixed_source_map,
            ..
        } = &mixed_record.subject;
        let filament_contract_codegen::ObligationSubject::CheckedNode {
            source_map: alone_source_map,
            ..
        } = &alone_record.subject;
        let mixed_source = mixed_source_map
            .iter()
            .map(|entry| (entry.role.clone(), entry.ordinal, entry.regions.clone()))
            .collect::<Vec<_>>();
        let alone_source = alone_source_map
            .iter()
            .map(|entry| (entry.role.clone(), entry.ordinal, entry.regions.clone()))
            .collect::<Vec<_>>();
        assert_eq!(mixed_source, alone_source, "{function} subject source");
        assert_eq!(
            mixed_record.checked_rule, alone_record.checked_rule,
            "{function} rule"
        );
        assert_eq!(
            mixed_record.disposition, alone_record.disposition,
            "{function} disposition"
        );
        assert_eq!(
            mixed_harness.map(|harness| harness.rust.contents.as_str()),
            alone_harness.map(|harness| harness.rust.contents.as_str()),
            "{function} harness bytes are unchanged"
        );
        if !matches!(*function, "not_enum" | "int_eq") {
            assert!(
                mixed_harness.is_some(),
                "{function} has a generated harness"
            );
        }
    }
    let (division_record, division_harness) = kani_parts(&mixed.items[siblings.len()].output);
    assert!(
        matches!(
            &division_record.disposition,
            filament_contract_codegen::ObligationDisposition::Supported { harness_symbol }
                if division_harness.is_some_and(|harness| &harness.identity.harness_symbol == harness_symbol)
        ),
        "the mixed division claim is supported with its harness: {:?}",
        division_record.disposition
    );
}

const OPERATORS: [(&str, &str, &str); 6] = [
    ("lt", "filament.op.enum.lt", "<"),
    ("le", "filament.op.enum.le", "<="),
    ("gt", "filament.op.enum.gt", ">"),
    ("ge", "filament.op.enum.ge", ">="),
    ("eq", "filament.op.enum.eq", "=="),
    ("ne", "filament.op.enum.ne", "!="),
];

fn proof_body(harness: &EnumScalarHarness) -> &str {
    let source = &harness.harness.rust.contents;
    &source[source.find("#[kani::proof]").expect("a proof attribute")..]
}

/// Every operator over the ordered enum, and eq and ne over the unordered enum, settle to one
/// harness whose generated side is `compare_native_enum` over carriers and whose expected value is
/// the native operator over the indices, from the same admitted node.
#[trace("TC-063", "FR-049-AC-1")]
#[test]
fn every_operator_generates_one_native_carrier_harness_from_its_node() {
    let corpus = corpus();
    let cases = OPERATORS.map(|(function, identity, native)| (function, identity, native, true));
    let colors = [
        ("color_eq", "filament.op.enum.eq", "=="),
        ("color_ne", "filament.op.enum.ne", "!="),
    ]
    .map(|(function, identity, native)| (function, identity, native, false));
    for (function, identity, native, ordered) in cases.into_iter().chain(colors) {
        let generated = corpus.harness(function);
        let identity_record = &generated.harness.identity;
        assert_eq!(identity_record.node_id, corpus.node(function), "{function}");
        assert_eq!(identity_record.operation_identity, identity);
        let proof = proof_body(&generated);
        assert!(proof.contains("compare_native_enum(operator, &left_carrier, &right_carrier"));
        assert!(
            proof.contains(&format!("let native = left {native} right;")),
            "{proof}"
        );
        assert!(proof.contains(&format!("from_index(0_u64, {ordered}, left as u32, 3_u32)")));
        assert!(!proof.contains("EnumShape") && !proof.contains("from_member"));
    }
}

/// The symbolic domain is exactly the declared members: `0..member_count` per operand, drawn
/// independently, with the count read from the owner's own declaration.
#[trace("TC-063", "FR-049-AC-2")]
#[test]
fn the_symbolic_domain_is_exactly_the_declared_members() {
    let corpus = corpus();
    let declared = |name: &str| {
        corpus
            .compiled
            .context()
            .enums()
            .find(|item| {
                item.qualified_name()
                    .iter()
                    .map(|part| part.as_str())
                    .eq([name])
            })
            .expect("declared enum")
            .cases()
            .len()
    };
    for (function, enum_name) in [("lt", "Level"), ("color_eq", "Color")] {
        let generated = corpus.harness(function);
        let count = i64::try_from(declared(enum_name)).unwrap();
        let arguments = &generated.harness.identity.arguments;
        assert_eq!(
            arguments
                .iter()
                .map(|a| (a.identifier.as_str(), a.minimum, a.maximum))
                .collect::<Vec<_>>(),
            [("left", 0, count - 1), ("right", 0, count - 1)]
        );
        let proof = proof_body(&generated);
        assert!(domain_corresponds(proof, count), "{proof}");
        // Each way the symbolic domain can stop matching the member list is caught by the same
        // correspondence check: one extra index, the last member dropped, a constant operand.
        let widened = proof.replacen(
            &format!("left <= {}_i64", count - 1),
            &format!("left <= {count}_i64"),
            1,
        );
        let dropped = proof.replacen(
            &format!("right <= {}_i64", count - 1),
            &format!("right <= {}_i64", count - 2),
            1,
        );
        let constant = proof.replacen("let left: i64 = kani::any();", "let left: i64 = 1;", 1);
        for (name, mutant) in [
            ("extra index", widened),
            ("dropped member", dropped),
            ("constant operand", constant),
        ] {
            assert_ne!(mutant, proof, "{name} changes the harness");
            assert!(!domain_corresponds(&mutant, count), "{name} is caught");
        }
    }
}

/// The correspondence check of FR-049-AC-2: both operands are drawn symbolically and each is
/// bounded to exactly the indices of the declared members.
fn domain_corresponds(proof: &str, count: i64) -> bool {
    proof.matches("kani::any()").count() == 2
        && ["left", "right"].iter().all(|operand| {
            proof
                .matches(&format!(
                    "kani::assume({operand} >= 0_i64 && {operand} <= {}_i64);",
                    count - 1
                ))
                .count()
                == 1
        })
}

/// The harness assumes nothing about the comparison outcome and requires `Completed`.
#[trace("TC-063", "FR-049-AC-4")]
#[test]
fn the_assertion_requires_completed_and_no_assumption_reads_the_outcome() {
    let corpus = corpus();
    let proof_text = corpus.harness("le");
    let proof = proof_body(&proof_text);
    assert!(proof.contains("Ok(rt::Outcome::Completed(value)) => *value == native, _ => false"));
    let outcome_at = proof.find("let outcome").expect("outcome");
    assert!(
        proof
            .match_indices("kani::assume(")
            .all(|(at, _)| at < outcome_at),
        "no assumption follows the comparison: {proof}"
    );
}

/// Exactly one completion cover, after all assertions, so a vacuous constraint cannot verify.
#[trace("TC-063", "FR-049-AC-7")]
#[test]
fn each_harness_ends_with_exactly_one_completion_cover() {
    let corpus = corpus();
    for function in ["lt", "eq", "color_ne"] {
        let generated = corpus.harness(function);
        let proof = proof_body(&generated);
        assert_eq!(proof.matches("kani::cover!(").count(), 1);
        let last_assert = proof.rfind("assert!(").expect("an assertion");
        assert!(proof.find("kani::cover!(").unwrap() > last_assert);
        let tail = proof.lines().rev().nth(2).expect("cover line");
        assert!(tail.starts_with("kani::cover!(cover_reached"), "{tail}");
    }
}

/// A node of another family keeps its own disposition; the enum row only settles enum nodes.
#[trace("TC-063", "FR-049-AC-9")]
#[test]
fn a_node_of_another_family_is_not_an_enum_comparison() {
    let corpus = corpus();
    assert!(matches!(
        corpus.outcome("not_enum", true),
        EnumScalarOutcome::Refused(EnumScalarRefusal::NotEnumComparison)
    ));
}

/// Without the owner route's admitted declaration the item is unsupported naming the capability
/// and the enum, and no harness exists.
#[trace("TC-063", "FR-049-AC-8")]
#[test]
fn a_missing_owner_declaration_is_unsupported_with_a_named_capability() {
    let corpus = corpus();
    let EnumScalarOutcome::Refused(EnumScalarRefusal::Unsupported {
        capability,
        enum_name,
        ..
    }) = corpus.outcome("lt", false)
    else {
        panic!("expected unsupported");
    };
    assert_eq!(capability, EnumCapability::OwnerAdmittedContext);
    assert_eq!(capability.name(), "enum.owner_admitted_context");
    assert!(enum_name.contains("Level"), "{enum_name}");
    // A sibling in the same corpus keeps its supported disposition.
    assert!(matches!(
        corpus.outcome("eq", true),
        EnumScalarOutcome::Supported(_)
    ));
}

/// The record carries the declaration, the ordered member list and flag, the operator, the
/// encoding, the unwind bound and every option.
#[trace("TC-063", "FR-049-AC-11")]
#[test]
fn the_record_retains_declaration_operator_encoding_unwind_and_options() {
    let corpus = corpus();
    let generated = corpus.harness("ge");
    let record: serde_json::Value =
        serde_json::from_str(&generated.harness.record.contents).expect("a JSON record");
    let identity = &record["identity"];
    assert_eq!(
        identity["enumScalar"]["members"],
        serde_json::json!(["LOW", "MID", "HIGH"])
    );
    assert_eq!(identity["enumScalar"]["ordered"], true);
    assert_eq!(identity["enumScalar"]["operator"], "filament.op.enum.ge");
    assert_eq!(
        identity["enumScalar"]["declaration"]["path"],
        serde_json::json!(["Level"])
    );
    assert_eq!(
        identity["unwind"],
        serde_json::json!({"kind": "explicit", "bound": 1})
    );
    assert_eq!(identity["solver"], "cadical");
    assert_eq!(
        identity["options"].as_array().unwrap().len(),
        generated.harness.identity.options.len()
    );
    assert!(
        generated
            .harness
            .identity
            .options
            .contains(&"--unwind".to_owned())
    );
}

// ---- witness decode (FR-049-AC-10) ----

fn enum_transcript(harness: &EnumScalarHarness, draws: &[i64]) -> String {
    super::scalar_playback::transcript(&harness.harness.identity, draws)
}

fn decode(
    harness: &EnumScalarHarness,
    transcript: &str,
) -> Result<filament_contract_codegen::EnumWitness, filament_contract_codegen::DecodeFailure> {
    let identity = &harness.harness.identity;
    let playback = parse_assertion_playback(
        transcript,
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        usize::MAX,
        usize::MAX,
    )
    .map_err(filament_contract_codegen::DecodeFailure::from)?;
    decode_enum_falsification(identity, &playback)
}

/// Each enum operand is one physical `i64` binding, grouped to its parameter with the declaration
/// and member bounds, and a valid pair decodes to the declared members at those positions.
#[trace("TC-063", "FR-049-AC-10")]
#[test]
fn a_valid_binding_pair_decodes_to_the_declared_members() {
    let corpus = corpus();
    let generated = corpus.harness("lt");
    let identity = &generated.harness.identity;
    assert_eq!(
        identity
            .arguments
            .iter()
            .map(|a| (a.identifier.as_str(), a.minimum, a.maximum))
            .collect::<Vec<_>>(),
        [("left", 0, 2), ("right", 0, 2)]
    );
    let witness = decode(&generated, &enum_transcript(&generated, &[2, 0])).expect("a witness");
    assert_eq!((witness.left_index, witness.right_index), (2, 0));
    assert_eq!(
        (witness.left_member.as_str(), witness.right_member.as_str()),
        ("HIGH", "LOW")
    );
    assert_eq!(witness.operator, "filament.op.enum.lt");
}

/// An out-of-range, missing, duplicated or foreign binding is refused with a typed cause and
/// never mapped to a member.
#[trace("TC-063", "FR-049-AC-10")]
#[test]
fn perturbed_bindings_are_refused_with_typed_causes() {
    let corpus = corpus();
    let generated = corpus.harness("lt");
    for (draws, code) in [
        (&[3_i64, 0][..], "cg_scalar_witness_operand_out_of_domain"),
        (&[0, -1][..], "cg_scalar_witness_operand_out_of_domain"),
        (&[1][..], "kani_witness_arity_mismatch"),
        (&[0, 1, 2][..], "kani_witness_arity_mismatch"),
    ] {
        let error = decode(&generated, &enum_transcript(&generated, draws))
            .expect_err("a perturbed binding must refuse");
        assert_eq!(error.code, code, "{draws:?}");
    }
    let foreign = enum_transcript(&generated, &[0, 1]).replace(
        generated.harness.identity.harness_symbol.as_str(),
        "another_harness",
    );
    let error = decode(&generated, &foreign).expect_err("a foreign harness binding must refuse");
    assert_eq!(error.code, "cg_witness_harness_identity_mismatch");
    let narrow = enum_transcript(&generated, &[0, 1]).replacen(
        "vec![0, 0, 0, 0, 0, 0, 0, 0]",
        "vec![0, 0, 0, 0]",
        1,
    );
    let error = decode(&generated, &narrow).expect_err("a narrow binding must refuse");
    assert_eq!(error.code, "kani_witness_width_mismatch");
    let mut integer = generated.harness.identity.clone();
    integer.enum_scalar = None;
    let text = enum_transcript(&generated, &[0, 1]);
    let playback = parse_assertion_playback(
        &text,
        integer.harness_symbol.as_str(),
        integer.module_symbol.as_str(),
        usize::MAX,
        usize::MAX,
    )
    .expect("parses");
    let error = decode_enum_falsification(&integer, &playback)
        .expect_err("an identity without an enum schema is not an enum witness");
    assert_eq!(error.code, "cg_scalar_witness_enum_identity_missing");
}

/// A persisted enum schema whose bounds disagree with its member list is refused before any draw.
#[trace("TC-063", "FR-049-AC-10")]
#[test]
fn an_enum_schema_with_bounds_off_the_member_list_is_refused() {
    let corpus = corpus();
    let mut generated = corpus.harness("lt");
    generated.harness.identity.arguments[1].maximum = 5;
    let error = decode(&generated, &enum_transcript(&generated, &[0, 1]))
        .expect_err("a widened bound must refuse");
    assert_eq!(error.code, "cg_scalar_witness_schema_enum_mismatch");
}

// ---- owner replay (FR-049-AC-5, FR-049-AC-10) ----

/// The selected corpus function recompiled by FSL's replay facade, as the owner route holds it.
fn owner_package(function: &str) -> filament_contract_codegen::ReplayPackage {
    let unlimited = fsl_replay::ScalarLimits {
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
    filament_contract_codegen::ReplayPackage::new(
        filament_contract_codegen::ReplayInputs {
            clocks: Default::default(),
            decode_limits: filament_contract_codegen::WitnessDecodeLimits {
                bytes: 1 << 20,
                values: 16,
            },
            package_name: "admitted-enums".to_owned(),
            invocation: crate::test_invocation_ref(),
            function_observation: Some(crate::function_source_observation(
                &crate::test_invocation_ref(),
                filament_semantic_value::value_path::ObservationIdentity {
                    authority: "agent-ix".to_owned(),
                    identity: "test:pre-snapshot".to_owned(),
                },
            )),
            source: filament_contract_codegen::LockedSource {
                authority: "test".to_owned(),
                identity: "admitted-enums.native".to_owned(),
                bytes: SOURCE.as_bytes().to_vec(),
            },
            dependencies: Vec::new(),
            accounting_limits: unlimited,
            stage_limits: std::collections::BTreeMap::from([(
                "s1.input_bytes".to_owned(),
                fsl_replay::DEFAULT_REPLAY_INPUT_BYTES,
            )]),
            supplied_limits: None,
            declared_domains: Vec::new(),
            replay_limits: fsl_replay::ReplayLimits::default(),
        },
        function,
    )
    .expect("the owner package recompiles the corpus source")
}

/// The owner's key for the declaration an enum harness's operands are declared with.
fn owner_declaration(corpus: &Corpus, generated: &EnumScalarHarness) -> fsl_replay::NodeKey {
    let wanted = &generated
        .harness
        .identity
        .enum_scalar
        .as_ref()
        .expect("an enum identity")
        .qualified_name;
    corpus
        .compiled
        .context()
        .enums()
        .find(|item| {
            item.qualified_name()
                .iter()
                .map(|part| part.as_str())
                .eq(wanted.iter().map(String::as_str))
        })
        .expect("the owner declares the enum")
        .key()
        .clone()
}

/// Decodes `draws` against `function`'s enum harness and replays the members through the owner.
fn owner_result(function: &str, draws: &[i64]) -> (filament_contract_codegen::EnumWitness, bool) {
    let corpus = corpus();
    let generated = corpus.harness(function);
    let witness = decode(&generated, &enum_transcript(&generated, draws)).expect("decodes");
    let owner = filament_contract_codegen::replay_enum_witness(
        &owner_package(function),
        &owner_declaration(&corpus, &generated),
        &witness,
        &mut output_owner(),
    )
    .expect("the owner route evaluates the members");
    (witness, owner)
}

/// A decoded counterexample is replayed through `fsl_replay` over the declaration's members, and
/// the owner's result is the native operator over the ranks, whichever the operator and order.
#[trace("TC-063", "FR-049-AC-5")]
#[trace("TC-063", "FR-049-AC-10")]
#[test]
fn a_decoded_witness_replays_through_the_owner_route_as_the_declared_members() {
    for (function, native) in [
        ("lt", (|l, r| l < r) as fn(i64, i64) -> bool),
        ("le", |l, r| l <= r),
        ("gt", |l, r| l > r),
        ("ge", |l, r| l >= r),
        ("eq", |l, r| l == r),
        ("ne", |l, r| l != r),
    ] {
        for (left, right) in [(0, 2), (2, 0), (1, 1)] {
            let (witness, owner) = owner_result(function, &[left, right]);
            assert_eq!((witness.left_index, witness.right_index), (left, right));
            assert_eq!(owner, native(left, right), "{function}({left}, {right})");
        }
    }
    let (witness, owner) = owner_result("color_eq", &[0, 0]);
    assert_eq!(witness.left_member, witness.right_member);
    assert!(owner, "the unordered enum's equal members compare equal");
}

/// A member the owner does not declare is refused by the owner route and yields no result.
#[trace("TC-063", "FR-049-AC-10")]
#[test]
fn a_member_the_owner_does_not_declare_is_refused_by_the_owner_route() {
    let corpus = corpus();
    let generated = corpus.harness("lt");
    let mut witness = decode(&generated, &enum_transcript(&generated, &[0, 1])).expect("decodes");
    witness.left_member = "NOT_A_MEMBER".to_owned();
    let refusal = filament_contract_codegen::replay_enum_witness(
        &owner_package("lt"),
        &owner_declaration(&corpus, &generated),
        &witness,
        &mut output_owner(),
    );
    assert!(refusal.is_err(), "{refusal:?}");
}

// ---- installed Kani lane ----

/// Run `function`'s harness, with `site` replaced by `with` when a mutation is given.
fn run(
    name: &str,
    function: &str,
    mutation: Option<(&str, &str)>,
) -> filament_contract_codegen::KaniExecutionEvidence {
    let corpus = corpus();
    let (mut harness, manifest) = corpus.routed_harness(function);
    if let Some((site, with)) = mutation {
        assert!(harness.rust.contents.contains(site), "{site}");
        harness.rust.contents = harness.rust.contents.replace(site, with);
    }
    let started = std::time::Instant::now();
    let evidence = crate::kani_obligations::run_scalar_under_real_kani(name, &harness, &manifest);
    eprintln!(
        "ENUMVERDICT {name} outcome={:?} wall_ms={} unwind={} solver={:?} argv={:?}",
        evidence.outcome,
        started.elapsed().as_millis(),
        evidence.unwind,
        evidence.solver,
        evidence.arguments
    );
    evidence
}

fn healthy(function: &str) {
    let evidence = run(&format!("enum-{function}"), function, None);
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified, "{evidence:?}");
}

fn falsified(function: &str, name: &str, site: &str, with: &str) {
    let evidence = run(name, function, Some((site, with)));
    assert!(
        matches!(evidence.outcome, KaniRunOutcome::Falsified { .. }),
        "{evidence:?}"
    );
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_lt_verifies() {
    healthy("lt");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_le_verifies() {
    healthy("le");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_gt_verifies() {
    healthy("gt");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_ge_verifies() {
    healthy("ge");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_eq_verifies() {
    healthy("eq");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_ne_verifies() {
    healthy("ne");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_unordered_eq_verifies() {
    healthy("color_eq");
}

#[trace("TC-063", "FR-049-AC-5")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_unordered_ne_verifies() {
    healthy("color_ne");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_lt_rendered_as_le_is_falsified() {
    falsified("lt", "enum-mut-lt-le", "left < right", "left <= right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_le_rendered_as_lt_is_falsified() {
    falsified("le", "enum-mut-le-lt", "left <= right", "left < right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_gt_rendered_as_ge_is_falsified() {
    falsified("gt", "enum-mut-gt-ge", "left > right", "left >= right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_ge_rendered_as_gt_is_falsified() {
    falsified("ge", "enum-mut-ge-gt", "left >= right", "left > right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_eq_rendered_as_ne_is_falsified() {
    falsified("eq", "enum-mut-eq-ne", "left == right", "left != right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_ne_rendered_as_eq_is_falsified() {
    falsified("ne", "enum-mut-ne-eq", "left != right", "left == right");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_reversed_ordering_is_falsified_for_lt() {
    falsified("lt", "enum-mut-rev-lt", "left < right", "right < left");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_reversed_ordering_is_falsified_for_le() {
    falsified("le", "enum-mut-rev-le", "left <= right", "right <= left");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_reversed_ordering_is_falsified_for_gt() {
    falsified("gt", "enum-mut-rev-gt", "left > right", "right > left");
}

#[trace("TC-063", "FR-049-AC-6")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_reversed_ordering_is_falsified_for_ge() {
    falsified("ge", "enum-mut-rev-ge", "left >= right", "right >= left");
}

/// A comparison that stops (`Incomplete`) is never `Verified`, and the failing check names the
/// `Incomplete` outcome rather than a disagreement with the native result.
#[trace("TC-063", "FR-049-AC-4")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_an_incomplete_comparison_is_not_verified() {
    let evidence = run(
        "enum-incomplete",
        "lt",
        Some(("work_units: u64::MAX,", "work_units: 0,")),
    );
    let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
        panic!("an Incomplete comparison must not verify: {evidence:?}");
    };
    assert!(
        counterexample.contains("stopped Incomplete"),
        "the Incomplete type is the failing check: {counterexample}"
    );
}

/// A run-time `Err(IllTyped)` is never `Verified` and the failing check names its cause.
#[trace("TC-063", "FR-049-AC-4")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_an_ill_typed_comparison_is_not_verified_and_keeps_its_cause() {
    for (name, function, site, with, cause) in [
        (
            "enum-ill-unordered",
            "lt",
            "from_index(0_u64, true,",
            "from_index(0_u64, false,",
            "UnorderedEnumOrdering",
        ),
        (
            "enum-ill-distinct",
            "eq",
            "right_carrier = rt::NativeEnum::from_index(0_u64,",
            "right_carrier = rt::NativeEnum::from_index(1_u64,",
            "DistinctEnumDeclarations",
        ),
    ] {
        let evidence = run(name, function, Some((site, with)));
        let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
            panic!("{name} must not verify: {evidence:?}");
        };
        assert!(
            counterexample.contains(cause),
            "{name} keeps {cause}: {counterexample}"
        );
    }
}

/// An enum comparison node routed through `generate_routed_admitted` is generated per FR-049, the
/// same call without the admitted context keeps `OperationNotRendered`, and a node of another
/// family produces an identical output either way.
#[trace("TC-063", "FR-049-AC-1")]
#[trace("TC-063", "FR-049-AC-9")]
#[test]
fn the_routed_path_generates_enum_nodes_and_leaves_other_families_byte_identical() {
    let corpus = corpus();
    let functions = [
        "not_enum",
        "bool_and",
        "text_eq",
        "seq_eq",
        "float_eq",
        "float_add",
        "lt",
        "eq",
        "color_eq",
    ];
    let legacy = corpus.routed(&functions, false);
    let admitted = corpus.routed(&functions, true);
    for (index, function) in functions.iter().enumerate().take(6) {
        assert_eq!(
            legacy.items[index].output, admitted.items[index].output,
            "{function}: another family is unchanged"
        );
    }
    for (index, item) in legacy.items.iter().enumerate().skip(6) {
        let (record, harness) = kani_parts(&item.output);
        assert!(harness.is_none());
        assert!(
            matches!(
                &record.disposition,
                filament_contract_codegen::ObligationDisposition::Unsupported {
                    reason:
                        filament_contract_codegen::UnsupportedObligation::OperationNotRendered { .. }
                }
            ),
            "{record:?}"
        );
        let (record, harness) = kani_parts(&admitted.items[index].output);
        let harness = harness.expect("the enum node is generated");
        assert!(matches!(
            &record.disposition,
            filament_contract_codegen::ObligationDisposition::Supported { harness_symbol }
                if *harness_symbol == harness.identity.harness_symbol
        ));
        assert_eq!(harness.identity.node_id, corpus.node(functions[index]));
    }
}

/// Two enum nodes of the same operator in one routed request keep distinct harness names.
#[trace("TC-063", "FR-049-AC-1")]
#[test]
fn two_enum_nodes_of_one_operator_in_one_request_do_not_collide() {
    let corpus = corpus();
    let generation = corpus.routed(&["eq", "color_eq"], true);
    let symbols = generation
        .items
        .iter()
        .map(|item| {
            let (_, harness) = kani_parts(&item.output);
            harness.expect("supported").identity.harness_symbol.clone()
        })
        .collect::<Vec<_>>();
    assert_ne!(symbols[0], symbols[1]);
}

/// One routed request holds an enum comparison that settles to a harness, a second enum node of
/// the same operator that carries a path condition and is refused with a named capability, and a
/// further enum comparison that still settles: the refused sibling leaves the supported ones
/// exactly as they are generated alone.
#[trace("TC-063", "FR-049-AC-8")]
#[test]
fn a_refused_enum_sibling_in_one_request_leaves_the_supported_enum_nodes_unchanged() {
    let corpus = corpus();
    let mixed = corpus.routed_guarded(&["lt", "guarded_lt", "le"], true, Some((1, "flag")));
    let alone = corpus.routed(&["lt", "le"], true);
    let (first, first_harness) = kani_parts(&mixed.items[0].output);
    assert!(matches!(
        first.disposition,
        filament_contract_codegen::ObligationDisposition::Supported { .. }
    ));
    let (refused, refused_harness) = kani_parts(&mixed.items[1].output);
    assert!(
        refused_harness.is_none(),
        "a refused sibling has no harness"
    );
    let filament_contract_codegen::ObligationDisposition::Unsupported {
        reason:
            filament_contract_codegen::UnsupportedObligation::EnumComparisonNotRendered {
                cause, ..
            },
    } = &refused.disposition
    else {
        panic!(
            "the guarded enum node is refused: {:?}",
            refused.disposition
        );
    };
    assert_eq!(cause, EnumCapability::PathCondition.name());
    let (third, third_harness) = kani_parts(&mixed.items[2].output);
    assert!(matches!(
        third.disposition,
        filament_contract_codegen::ObligationDisposition::Supported { .. }
    ));
    // Each supported node is generated as it is alone: same record, same harness text.
    assert_eq!(mixed.items[0].output, alone.items[0].output);
    assert_eq!(
        third_harness.expect("le generates").rust,
        kani_parts(&alone.items[1].output)
            .1
            .expect("le generates")
            .rust
    );
    assert_eq!(
        first_harness
            .expect("lt generates")
            .identity
            .operation_identity,
        "filament.op.enum.lt"
    );
}

/// The counterexample of a falsified mutant is decoded to declared members and replayed through
/// the owner route: the owner's result is the native one, so the mutant's disagreement with the
/// native operator is reproduced against the declared semantics.
#[trace("TC-063", "FR-049-AC-5")]
#[trace("TC-063", "FR-049-AC-10")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_a_falsifying_counterexample_replays_through_the_owner_route() {
    let corpus = corpus();
    let generated = corpus.harness("lt");
    let evidence = run(
        "enum-replay",
        "lt",
        Some((
            "rt::ComparisonOperator::Less",
            "rt::ComparisonOperator::LessOrEqual",
        )),
    );
    let KaniRunOutcome::Falsified { counterexample } = evidence.outcome else {
        panic!("the mutant must falsify: {evidence:?}");
    };
    let witness = decode(&generated, &counterexample).expect("the counterexample decodes");
    assert_eq!(
        witness.left_index, witness.right_index,
        "only equal members distinguish < from <="
    );
    let owner = filament_contract_codegen::replay_enum_witness(
        &owner_package("lt"),
        &owner_declaration(&corpus, &generated),
        &witness,
        &mut output_owner(),
    )
    .expect("the owner route evaluates the members");
    assert!(
        !owner,
        "the owner says lt(m, m) is false; the mutant claimed true"
    );
}

// ---- runner classification bound to the enum harness (FR-049-AC-7, FR-049-AC-11) ----

/// Runs the enum harness through the runner against a stand-in launcher running `body`.
#[cfg(unix)]
fn run_with_launcher(
    name: &str,
    body: &str,
    ceilings: filament_contract_codegen::ProofCeilings,
) -> filament_contract_codegen::KaniExecutionEvidence {
    use std::os::unix::fs::PermissionsExt;

    let corpus = corpus();
    let EnumScalarOutcome::Supported(generated) = corpus.outcome_with("lt", true, ceilings) else {
        panic!("lt must be supported");
    };
    let scratch = crate::kani_obligations::write_scalar_crate(
        name,
        &generated.artifacts[0],
        &generated.harness.rust.contents,
    );
    let directory = &scratch.path;
    std::fs::create_dir_all(directory.join("target")).unwrap();
    let launcher = directory.join("cargo-kani");
    std::fs::write(
        &launcher,
        format!("#!/bin/sh\n[ \"$1\" = --probe ] && exit 0\n{body}"),
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cancel = filament_exact::Cancel::new();
    filament_contract_codegen::execute_kani_obligation(
        &filament_contract_codegen::KaniExecutionRequest {
            cancel: &cancel,
            installation: &filament_contract_codegen::KaniInstallation::new(launcher),
            harness: (&generated.harness).into(),
            crate_directory: directory,
            target_directory: &directory.join("target"),
            home_directory: None,
        },
    )
    .unwrap_or_else(|refusal| panic!("{refusal}"))
}

/// The enum harness's single non-vacuity cover is what the classifier counts: with every other
/// check holding, an unsatisfiable cover is `CoverUnsatisfied`, an absent cover summary and an
/// exhausted unwinding check are inconclusive, and a satisfied cover verifies.
#[trace("TC-063", "FR-049-AC-7")]
#[test]
fn the_classifier_reads_the_enum_harness_cover_as_unsatisfied_missing_or_unwound() {
    let corpus = corpus();
    let generated = corpus.harness("lt");
    let covers = generated
        .harness
        .rust
        .contents
        .matches("kani::cover!(")
        .count();
    assert_eq!(covers, 1);
    let check = |status: &str, category: &str| {
        serde_json::json!({
            "id": 1, "status": status, "category": category,
            "location": { "file": "src/lib.rs", "line": "10", "column": "5" },
        })
    };
    let classify = |status: &str, checks: Vec<serde_json::Value>| {
        let report = serde_json::to_vec(&serde_json::json!({
            "metadata": { "version": "1.0" },
            "verification_results": { "results": [{
                "harness_id": "h", "status": status, "checks": checks
            }] }
        }))
        .unwrap();
        filament_contract_codegen::classify_kani_run(status == "Success", Some(&report), None, None)
            .unwrap()
            .outcome
    };
    let with_cover = |cover: &str| vec![check("Success", "assertion"), check(cover, "cover")];
    assert_eq!(
        classify("Success", with_cover("Satisfied")),
        KaniRunOutcome::Verified
    );
    assert_eq!(
        classify("Success", with_cover("Unsatisfiable")),
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1
        }
    );
    assert_eq!(
        classify("Success", vec![check("Success", "assertion")]),
        KaniRunOutcome::Inconclusive {
            reason: filament_contract_codegen::KaniInconclusiveReason::MissingCoverSummary
        }
    );
    assert_eq!(
        classify(
            "Failure",
            vec![
                check("Failure", "unwind"),
                check("Success", "assertion"),
                check("Satisfied", "cover")
            ]
        ),
        KaniRunOutcome::Inconclusive {
            reason: filament_contract_codegen::KaniInconclusiveReason::UnwindBoundExhausted
        }
    );
}

/// A launcher that never concludes inside the harness's wall clock is `TimedOut` with an
/// `Incomplete` terminal value, and one that dies without a report is `NoVerdict` with `Failed`;
/// neither is ever `Verified`, for the enum harness the runner executes.
#[trace("TC-063", "FR-049-AC-7")]
#[trace("TC-063", "FR-049-AC-11")]
#[cfg(unix)]
#[test]
fn a_timeout_and_a_missing_verdict_settle_the_enum_harness_inconclusive() {
    use filament_contract_codegen::{KaniInconclusiveReason, run_terminal_value};
    let timed = run_with_launcher(
        "enum-timeout",
        "exec sleep 30\n",
        crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
            std::time::Duration::from_millis(300),
        ),
    );
    assert_eq!(
        timed.outcome,
        KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::TimedOut
        }
    );
    crate::assert_terminal_value_eq!(
        run_terminal_value(&timed, None).unwrap(),
        fsl_replay::TerminalValue::Incomplete(fsl_replay::IncompleteCause::TimedOut)
    );
    assert_eq!(
        timed.ceilings.wall_clock,
        std::time::Duration::from_millis(300)
    );
    let silent = run_with_launcher(
        "enum-no-verdict",
        "printf 'Out of memory\\n' >&2\nexit 1\n",
        crate::common::proof_ceilings::proof_ceilings(),
    );
    assert_eq!(
        silent.outcome,
        KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::NoVerdict
        }
    );
    crate::assert_terminal_value_eq!(
        run_terminal_value(&silent, None).unwrap(),
        fsl_replay::TerminalValue::Failed
    );
    assert_eq!(
        silent.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1)
    );
    assert_eq!(
        silent.solver,
        filament_contract_codegen::KaniSolver::Cadical
    );
}

/// One extra index makes the carrier constructor reject the draw, so Kani falsifies it.
#[trace("TC-063", "FR-049-AC-2")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn kani_one_extra_index_is_falsified() {
    falsified("lt", "enum-extra-index", "left <= 2_i64", "left <= 3_i64");
}
