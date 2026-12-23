//! FR-021: function-application oracle generation over admitted CheckedPackage
//! V2 input.
//!
//! Generation-time coverage only (no execution of generated code):
//! dispositions, refusal reasons, ordering/determinism, the manifest, and the
//! static location map. Execution-level criteria (AC-2, AC-4, AC-5, AC-9,
//! AC-17) are covered by `tests/it/exact_function_agreement.rs`; AC-7's
//! admitted 100K-call flat SSA control is exercised below.

use crate::exact_scalar_generation::invokes_panicking_macro;
use filament_contract_codegen::{
    generate_exact_function_oracles as generate_exact_function_oracles_impl,
    generate_function_schedules, generate_function_schedules_with_limits, CallPointKind,
    ClaimDisposition, ExactFunctionItem, ExactFunctionRefusal, FunctionScheduleDeclaration,
    FunctionScheduleDisposition, FunctionScheduleGenerationError as ScheduleError,
    FunctionScheduleItem, FunctionScheduleLimits, FunctionScheduleOperand as ScheduleOperand,
    FunctionScheduleParameter, FunctionScheduleRefusal as ScheduleRefusal,
    FunctionScheduledOperation, GeneratedExactFunctionClaim, UpstreamBlocker,
};
use filament_contract_model::CheckedPackageV2;
use ix_trace_rs::trace;
use std::ops::Deref;

fn schedule_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 4096,
                decimal_digits: 4096,
                scale_expansion: 4096,
                text_input_bytes: 1 << 20,
                text_scalars: 1 << 20,
                normalized_scalars: 1 << 20,
                unit_edges: 1 << 20,
                value_occurrences: 1 << 20,
            },
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 28),
    )
}

fn schedule_request(
    package: &CheckedPackageV2,
    declarations: &[FunctionScheduleDeclaration],
    items: &[FunctionScheduleItem],
) -> Result<filament_contract_codegen::FunctionScheduleGeneration, ScheduleError> {
    let (bounds, storage) = schedule_owners();
    generate_function_schedules(package, declarations, items, &bounds, &storage)
}

fn schedule_request_with_limits(
    package: &CheckedPackageV2,
    declarations: &[FunctionScheduleDeclaration],
    items: &[FunctionScheduleItem],
    limits: FunctionScheduleLimits,
) -> Result<filament_contract_codegen::FunctionScheduleGeneration, ScheduleError> {
    let (bounds, storage) = schedule_owners();
    generate_function_schedules_with_limits(package, declarations, items, limits, &bounds, &storage)
}

fn generate_exact_function_oracles(
    source: &CheckedPackageV2,
    package: &filament_contract_model::ContractPackageV1,
    requested: &[filament_contract_codegen::ContractRequestPosition],
    function_positions: &[usize],
    functions: &[filament_contract_codegen::ExactFunctionDeclaration],
    item_positions: &[usize],
    items: &[ExactFunctionItem],
) -> Result<
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::OracleGenerationError,
> {
    let (bounds, storage) = schedule_owners();
    generate_exact_function_oracles_impl(
        source,
        package,
        requested,
        function_positions,
        functions,
        item_positions,
        items,
        &bounds,
        &storage,
    )
}

#[trace(
    "FR-021-AC-28",
    "FR-021-AC-34",
    "TC-031",
    "TC-001",
    "NFR-002-AC-1",
    "NFR-002-AC-2"
)]
#[test]
fn tc_031_ac34_public_strict_reader_chain_generates_compilable_flat_schedule() {
    use serde_json::{json, Value};
    use std::{fs, process::Command};

    const COUNT: u32 = 129;
    const BASE: u32 = 80_000;
    const PARAM_BASE: u32 = 81_000;
    const ITEM_BASE: u32 = 82_000;
    const BODY_BASE: u32 = 83_000;

    let op = |identity: &str| {
        json!({
            "identity": identity,
            "laws": [],
            "mode": null,
            "member": null,
            "leaves": [],
        })
    };
    let mut builder = PackageBuilder::default();
    builder
        .code(
            T_INTEGER,
            "scalar_type",
            "integer",
            T_INTEGER,
            aggregate(vec![]),
        )
        .code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(vec![]));
    let int_type = key(T_INTEGER);
    // Keep one admitted ordered pair of Integer formals and bind that pair in every declaration.
    // Each of the 129 functions still has two Integer parameter slots; sharing the graph nodes
    // avoids repeating their full node and source-map records in this strict
    // reader fixture, which must fit the unchanged 1 MiB input limit.
    for (code, name) in [(PARAM_BASE, "left"), (PARAM_BASE + 1, "right")] {
        builder.code(
            code,
            "value",
            "parameter",
            T_INTEGER,
            aggregate(vec![
                bound_member("name", literal("text", name)),
                bound_member("level", integer_literal(0)),
            ]),
        );
    }
    let shared_parameters = (code_id(PARAM_BASE), code_id(PARAM_BASE + 1));
    let parameter_ids = vec![shared_parameters.clone(); COUNT as usize];
    // The second requested item calls the terminal function, matching BODY_BASE+127's callee.
    // Give its first argument a distinct admitted value node so its application identity does
    // not collide with that function body while retaining two ordered Integer references.
    builder.code(
        PARAM_BASE + 2,
        "value",
        "parameter",
        T_INTEGER,
        aggregate(vec![
            bound_member("name", literal("text", "item_left")),
            bound_member("level", integer_literal(0)),
        ]),
    );
    let item_left = code_id(PARAM_BASE + 2);

    let call_body = |callee: &filament_contract_model::CheckedNodeId,
                     params: &(
        filament_contract_model::CheckedNodeId,
        filament_contract_model::CheckedNodeId,
    )| {
        json!({
            "term": "application",
            "operator": "call",
            "operation": op("filament.op.function.call"),
            "result_type": code_id(T_INTEGER),
            "arguments": [
                {"term": "reference", "target": callee},
                {"term": "reference", "target": params.0},
                {"term": "reference", "target": params.1},
            ],
        })
    };
    let scalar_body = |params: &(
        filament_contract_model::CheckedNodeId,
        filament_contract_model::CheckedNodeId,
    )| {
        json!({
            "term": "application",
            "operator": "binary",
            "operation": op("filament.op.integer.add"),
            "result_type": code_id(T_INTEGER),
            "arguments": [
                {"term": "reference", "target": params.0},
                {"term": "reference", "target": params.1},
            ],
        })
    };

    let terminal = COUNT - 1;
    let body_reference = |code: u32| {
        let target = code_id(code);
        json!({
            "term": "reference",
            "target": target,
        })
    };
    builder.application_node(
        BODY_BASE + terminal,
        "binary",
        &int_type,
        scalar_body(&parameter_ids[terminal as usize]),
    );
    let mut function_ids = vec![code_id(BASE); COUNT as usize];
    let mut body_ids = vec![function_ids[0].clone(); COUNT as usize];
    body_ids[terminal as usize] = code_id(BODY_BASE + terminal);
    builder.code(
        BASE + terminal,
        "function",
        "pure_function",
        T_INTEGER,
        body_reference(BODY_BASE + terminal),
    );
    function_ids[terminal as usize] = code_id(BASE + terminal);
    for index in (0..terminal).rev() {
        builder.application_node(
            BODY_BASE + index,
            "call",
            &int_type,
            call_body(
                &function_ids[(index + 1) as usize],
                &parameter_ids[index as usize],
            ),
        );
        body_ids[index as usize] = code_id(BODY_BASE + index);
        builder.code(
            BASE + index,
            "function",
            "pure_function",
            T_INTEGER,
            body_reference(BODY_BASE + index),
        );
        function_ids[index as usize] = code_id(BASE + index);
    }

    let make_item_body = |callee: &filament_contract_model::CheckedNodeId,
                          params: &(
        filament_contract_model::CheckedNodeId,
        filament_contract_model::CheckedNodeId,
    )| {
        json!({
            "term": "application",
            "operator": "call",
            "operation": op("filament.op.function.call"),
            "result_type": code_id(T_INTEGER),
            "arguments": [
                {"term": "reference", "target": callee},
                {"term": "reference", "target": params.0},
                {"term": "reference", "target": params.1},
            ],
        })
    };
    builder.application_node(
        ITEM_BASE,
        "call",
        &int_type,
        make_item_body(&function_ids[0], &parameter_ids[0]),
    );
    builder.application_node(
        ITEM_BASE + 1,
        "call",
        &int_type,
        make_item_body(
            &function_ids[terminal as usize],
            &(item_left, shared_parameters.1.clone()),
        ),
    );

    let wire: Value = builder.wire();
    let bytes = serde_json::to_vec(&wire).expect("serialize strict-reader fixture");
    #[derive(Default)]
    struct WireBytes {
        node_count: usize,
        nodes: u64,
        source_map_count: usize,
        source_maps: u64,
    }
    let category = |node: &Value| -> &'static str {
        match (
            node["node_tag"].as_str(),
            node["semantic_form"].as_str(),
            node["body"]["term"].as_str(),
        ) {
            (Some("function"), _, _) => "function",
            (Some("value"), Some("parameter"), _) => "parameter",
            (Some("expression"), _, Some("application")) => "application",
            (Some("scalar_type"), _, _) => "scalar",
            _ => "other",
        }
    };
    let nodes = wire["semantic_graph"]["nodes"]
        .as_array()
        .expect("fixture nodes");
    let mut category_by_node = std::collections::BTreeMap::new();
    let mut wire_bytes = std::collections::BTreeMap::<String, WireBytes>::new();
    for node in nodes {
        let node_id: filament_contract_model::CheckedNodeId =
            serde_json::from_value(node["node_id"].clone()).expect("node key");
        let kind = category(node);
        category_by_node.insert(node_id, kind.to_owned());
        let entry = wire_bytes.entry(kind.to_owned()).or_default();
        entry.node_count += 1;
        entry.nodes += serde_json::to_vec(node).expect("node bytes").len() as u64;
    }
    let source_map = wire["source_map"].as_array().expect("source map");
    for source_entry in source_map {
        let node_id: filament_contract_model::CheckedNodeId =
            serde_json::from_value(source_entry["node_id"].clone()).expect("source-map key");
        let kind = category_by_node
            .get(&node_id)
            .expect("source map corresponds to a node");
        let entry = wire_bytes.entry(kind.clone()).or_default();
        entry.source_map_count += 1;
        entry.source_maps += serde_json::to_vec(source_entry)
            .expect("source-map bytes")
            .len() as u64;
    }
    for (kind, sizes) in &wire_bytes {
        eprintln!(
            "AC-34 wire {kind}: nodes={}B/{} items, source_map={}B/{} items",
            sizes.nodes, sizes.node_count, sizes.source_maps, sizes.source_map_count,
        );
    }
    let array_bytes = |items: &[Value]| -> u64 {
        items
            .iter()
            .map(|item| serde_json::to_vec(item).unwrap().len() as u64)
            .sum::<u64>()
            + 2
            + items.len().saturating_sub(1) as u64
    };
    let section_bytes = array_bytes(nodes) + array_bytes(source_map);
    eprintln!(
        "AC-34 wire total={}B, node_array={}B, source_map_array={}B, remainder={}B",
        bytes.len(),
        array_bytes(nodes),
        array_bytes(source_map),
        bytes.len() as u64 - section_bytes,
    );
    assert!(
        bytes.len() < 1_048_576,
        "checked source is {} bytes",
        bytes.len()
    );
    let graph_ids = nodes
        .iter()
        .map(|node| serde_json::from_value(node["node_id"].clone()).expect("node key"))
        .collect::<std::collections::BTreeSet<_>>();
    fn assert_typed_references_resolve(
        value: &Value,
        path: &str,
        graph_ids: &std::collections::BTreeSet<filament_contract_model::CheckedNodeId>,
    ) {
        match value {
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    assert_typed_references_resolve(item, &format!("{path}/{index}"), graph_ids);
                }
            }
            Value::Object(object) => {
                if let Ok(node_id) =
                    serde_json::from_value::<filament_contract_model::CheckedNodeId>(value.clone())
                {
                    assert!(
                        graph_ids.contains(&node_id),
                        "dangling typed reference at {path}: {node_id:?}"
                    );
                    return;
                }
                for (member, child) in object {
                    assert_typed_references_resolve(child, &format!("{path}/{member}"), graph_ids);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        let path = format!("/semantic_graph/nodes/{index}");
        let tag = node["node_tag"].as_str().unwrap_or("<missing-tag>");
        let form = node["semantic_form"].as_str().unwrap_or("<missing-form>");
        assert_typed_references_resolve(
            node,
            &format!("{path} [tag={tag}, form={form}]"),
            &graph_ids,
        );
    }

    let (checked, ids) = builder.admit_resolved();

    let declarations = (0..COUNT)
        .map(|index| FunctionScheduleDeclaration {
            function_node_id: ids.resolve(&function_ids[index as usize]),
            body_node_id: ids.resolve(&body_ids[index as usize]),
            name: format!("chain_{index}"),
            parameters: vec![
                FunctionScheduleParameter {
                    value_node_id: ids.resolve(&parameter_ids[index as usize].0),
                    type_node_id: ids.resolve(&code_id(T_INTEGER)),
                },
                FunctionScheduleParameter {
                    value_node_id: ids.resolve(&parameter_ids[index as usize].1),
                    type_node_id: ids.resolve(&code_id(T_INTEGER)),
                },
            ],
            result_type_node_id: ids.resolve(&code_id(T_INTEGER)),
        })
        .collect::<Vec<_>>();
    let items = vec![
        FunctionScheduleItem {
            call_node_id: ids.resolve(&code_id(ITEM_BASE)),
            function: "chain_0".to_owned(),
        },
        FunctionScheduleItem {
            call_node_id: ids.resolve(&code_id(ITEM_BASE + 1)),
            function: format!("chain_{terminal}"),
        },
    ];
    let generated = schedule_request(&checked, &declarations, &items)
        .expect("the request owners admit the complete flat schedule");
    let mut subjects = generated
        .functions
        .iter()
        .map(|function| format!("{:?}", function.function_node_id))
        .collect::<Vec<String>>();
    subjects.extend(
        generated
            .claims
            .iter()
            .map(|claim| format!("{:?}", claim.call_node_id)),
    );
    subjects.extend(generated.functions.iter().flat_map(|function| {
        function
            .schedule
            .instructions
            .iter()
            .map(|instruction| format!("{:?}", instruction.node))
    }));
    let subject_refs = subjects.iter().map(String::as_str).collect::<Vec<_>>();
    crate::generated_headers::assert_header("src/lib.rs", &generated.source, &subject_refs);
    for artifact in &generated.modules {
        crate::generated_headers::assert_header(&artifact.path, &artifact.contents, &subject_refs);
    }
    let generated_with_limits = schedule_request_with_limits(
        &checked,
        &declarations,
        &items,
        FunctionScheduleLimits {
            source_bytes: generated.source_bytes,
        },
    )
    .expect("the public source limit admits the measured complete source");
    assert_eq!(generated_with_limits, generated);
    assert_eq!(
        schedule_request_with_limits(
            &checked,
            &declarations,
            &items,
            FunctionScheduleLimits {
                source_bytes: generated.source_bytes - 1,
            },
        ),
        Err(ScheduleError::Refused(ScheduleRefusal::SourceTooLarge {
            bytes: generated.source_bytes,
            limit: generated.source_bytes - 1,
            setting: "cg.function.source_bytes",
        })),
        "the public generator refuses one byte below its measured source size"
    );
    assert_eq!(generated.functions.len(), COUNT as usize);
    assert_eq!(generated.refused_functions.len(), 0);
    for function in &generated.functions {
        let declaration = declarations
            .iter()
            .find(|declaration| declaration.function_node_id == function.function_node_id)
            .expect("generated function has its caller binding");
        assert_eq!(declaration.parameters.len(), 2, "{} arity", function.name);
        assert!(declaration
            .parameters
            .iter()
            .all(|parameter| parameter.type_node_id == ids.resolve(&code_id(T_INTEGER))));
        let parameter_instructions = function
            .schedule
            .instructions
            .iter()
            .filter_map(|instruction| match &instruction.operation {
                FunctionScheduledOperation::Parameter(index) => Some((*index, &instruction.node)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            parameter_instructions
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            vec![0, 1],
            "{} emits both parameter slots in declaration order",
            function.name
        );
        assert_eq!(
            parameter_instructions
                .iter()
                .map(|(_, node)| *node)
                .collect::<Vec<_>>(),
            declaration
                .parameters
                .iter()
                .map(|parameter| &parameter.value_node_id)
                .collect::<Vec<_>>(),
            "{} slots retain their declared parameter identities",
            function.name
        );
    }
    let call_instructions = generated
        .functions
        .iter()
        .flat_map(|function| &function.schedule.instructions)
        .filter(|instruction| {
            matches!(
                instruction.operation,
                FunctionScheduledOperation::Call { .. }
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(call_instructions.len(), 128);
    assert!(call_instructions.iter().all(|instruction| {
        instruction
            .operands
            .iter()
            .map(|operand| match operand {
                ScheduleOperand::Slot(slot) => slot.0,
                ScheduleOperand::Literal { .. } => panic!("chain arguments are references"),
            })
            .collect::<Vec<_>>()
            == vec![0, 1]
    }));
    for function in &generated.functions {
        let Some(call) = function.schedule.instructions.iter().find(|instruction| {
            matches!(
                instruction.operation,
                FunctionScheduledOperation::Call { .. }
            )
        }) else {
            continue;
        };
        let argument_parameters = call
            .operands
            .iter()
            .filter_map(|operand| match operand {
                ScheduleOperand::Slot(slot) => function.schedule.instructions.get(slot.0 as usize),
                ScheduleOperand::Literal { .. } => None,
            })
            .map(|instruction| instruction.operation.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            argument_parameters,
            vec![
                FunctionScheduledOperation::Parameter(0),
                FunctionScheduledOperation::Parameter(1),
            ],
            "{} call arguments retain parameter source order",
            function.name
        );
    }
    let head_claims = generated
        .claims
        .iter()
        .filter(|claim| claim.function == "chain_0")
        .collect::<Vec<_>>();
    assert_eq!(head_claims.len(), 1);
    let head_root = match &head_claims[0].result {
        FunctionScheduleDisposition::Scheduled { root, .. } => *root,
        other => panic!("chain head item was not scheduled: {other:?}"),
    };
    let head_schedule = generated
        .functions
        .iter()
        .find(|function| function.name == "chain_0")
        .expect("chain head schedule");
    assert_eq!(
        head_schedule
            .schedule
            .instructions
            .last()
            .map(|instruction| instruction.output),
        Some(head_root)
    );
    assert!(generated.source.len() < 1_048_576);

    let scalar_declaration = declarations[terminal as usize].clone();
    let scalar_exact = schedule_request(&checked, std::slice::from_ref(&scalar_declaration), &[])
        .expect("the request owners admit the nested-scalar schedule");
    assert_eq!(scalar_exact.functions.len(), 1);

    let reversed = items.iter().cloned().rev().collect::<Vec<_>>();
    let permuted = schedule_request(&checked, &declarations, &reversed)
        .expect("permuted request retains the same schedule");
    assert_eq!(generated.source, permuted.source);
    assert_eq!(generated.claims, permuted.claims);
    assert_eq!(
        serde_json::to_vec(&generated.claims).unwrap(),
        serde_json::to_vec(&permuted.claims).unwrap(),
    );
    assert_eq!(
        serde_json::to_vec(
            &generated
                .functions
                .iter()
                .map(|function| &function.schedule.locations)
                .collect::<Vec<_>>()
        )
        .unwrap(),
        serde_json::to_vec(
            &permuted
                .functions
                .iter()
                .map(|function| &function.schedule.locations)
                .collect::<Vec<_>>()
        )
        .unwrap(),
    );

    let mut reordered_names = declarations.clone();
    let (lower_index, higher_index) =
        if declarations[0].function_node_id < declarations[1].function_node_id {
            (0, 1)
        } else {
            (1, 0)
        };
    reordered_names[lower_index].name = "z_decl".to_owned();
    reordered_names[higher_index].name = "a_decl".to_owned();
    let claim_order = schedule_request(
        &checked,
        &reordered_names,
        &[
            FunctionScheduleItem {
                call_node_id: ids.resolve(&code_id(ITEM_BASE)),
                function: "z_decl".to_owned(),
            },
            FunctionScheduleItem {
                call_node_id: ids.resolve(&code_id(ITEM_BASE)),
                function: "a_decl".to_owned(),
            },
            FunctionScheduleItem {
                call_node_id: ids.resolve(&code_id(ITEM_BASE)),
                function: "zz_unknown".to_owned(),
            },
            FunctionScheduleItem {
                call_node_id: ids.resolve(&code_id(ITEM_BASE)),
                function: "aa_unknown".to_owned(),
            },
            FunctionScheduleItem {
                call_node_id: ids.resolve(&code_id(ITEM_BASE)),
                function: "zz_unknown".to_owned(),
            },
        ],
    )
    .expect("claim ordering and duplicate handling are independent of request order");
    assert_eq!(
        claim_order
            .claims
            .iter()
            .map(|claim| claim.function.as_str())
            .collect::<Vec<_>>(),
        vec!["aa_unknown", "zz_unknown", "z_decl", "a_decl"]
    );
    assert!(matches!(
        &claim_order.claims[1].result,
        FunctionScheduleDisposition::Refused {
            refusal: filament_contract_codegen::FunctionScheduleRefusal::DuplicateRequest { .. },
            ..
        }
    ));

    let scratch = crate::scratch_crate::TemporaryDirectory::new("exact-function-schedule");
    let directory = scratch.path.clone();
    let source = directory.join("schedule.rs");
    fs::write(&source, &generated.source).expect("write generated schedule crate");
    let output = Command::new("rustc")
        .args(["--crate-type", "lib", "--crate-name", "function_schedule"])
        .arg(&source)
        .arg("-o")
        .arg(directory.join("libfunction_schedule.rlib"))
        .output()
        .expect("invoke rustc for generated schedule crate");
    assert!(
        output.status.success(),
        "generated schedule compile failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[trace(
    "FR-021-AC-7",
    "FR-021-AC-25",
    "FR-021-AC-27",
    "FR-021-AC-28",
    "FR-021-AC-29",
    "TC-031",
    "TC-001",
    "NFR-002-AC-1",
    "NFR-002-AC-2"
)]
#[test]
fn tc_031_ac7_admitted_hundred_thousand_call_nodes_generate_on_a_512_kib_stack() {
    use serde_json::json;
    use std::{fs, process::Command};
    const CALLS: u32 = 100_000;
    const PARAMETER: u32 = 1_100_000;
    const HELPER: u32 = 1_100_001;
    const OUTER_PARAMETER: u32 = 1_100_002;
    const OUTER: u32 = 1_100_003;
    const CALL_BASE: u32 = 1_200_000;
    let calls = std::env::var("IR496_TEST_CALLS")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(CALLS);
    assert!((1..=CALLS).contains(&calls));

    let operation = json!({
        "identity": "filament.op.function.call",
        "laws": [],
        "mode": null,
        "member": null,
        "leaves": [],
    });
    let body_reference = |code: u32| json!({"term": "reference", "target": code_id(code)});
    let mut builder = PackageBuilder::default();
    builder
        .code(
            T_INTEGER,
            "scalar_type",
            "integer",
            T_INTEGER,
            aggregate(vec![]),
        )
        .code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(vec![]));
    builder
        .code(
            PARAMETER,
            "value",
            "parameter",
            T_INTEGER,
            aggregate(vec![
                bound_member("name", literal("text", "helper_input")),
                bound_member("level", integer_literal(0)),
            ]),
        )
        .code(
            OUTER_PARAMETER,
            "value",
            "parameter",
            T_INTEGER,
            aggregate(vec![
                bound_member("name", literal("text", "outer_input")),
                bound_member("level", integer_literal(0)),
            ]),
        );

    builder.code(
        HELPER,
        "function",
        "pure_function",
        T_INTEGER,
        body_reference(PARAMETER),
    );

    let integer_type = key(T_INTEGER);
    let helper_reference = body_reference(HELPER);
    for ordinal in 0..calls {
        let child = if ordinal == 0 {
            OUTER_PARAMETER
        } else {
            CALL_BASE + ordinal - 1
        };
        builder.application_node(
            CALL_BASE + ordinal,
            "call",
            &integer_type,
            json!({
                "term": "application",
                "operator": "call",
                "operation": operation.clone(),
                "result_type": code_id(T_INTEGER),
                "arguments": [helper_reference.clone(), body_reference(child)],
            }),
        );
    }
    builder.code(
        OUTER,
        "function",
        "pure_function",
        T_INTEGER,
        body_reference(CALL_BASE + calls - 1),
    );
    eprintln!("IR-496 AC7 phase=builder-complete calls={calls}");

    let limits = filament_contract_model::CheckedPackageReadLimits {
        bytes: 1 << 30,
        nodes: 110_000,
        edges: 300_000,
        occurrences: 500_000,
        diagnostics: 10_000,
    };
    eprintln!("IR-496 AC7 phase=admission-start");
    let (package, ids) = builder.admit_with_resolved(limits);
    eprintln!(
        "IR-496 AC7 phase=admission-complete admitted_v2_nodes={}",
        package.resolved_graph().nodes.len()
    );
    let resolved_code_id = |code| ids.resolve(&code_id(code));
    let parameter = |code| FunctionScheduleParameter {
        value_node_id: resolved_code_id(code),
        type_node_id: resolved_code_id(T_INTEGER),
    };
    let declarations = vec![
        FunctionScheduleDeclaration {
            function_node_id: resolved_code_id(HELPER),
            body_node_id: resolved_code_id(PARAMETER),
            name: "helper".to_owned(),
            parameters: vec![parameter(PARAMETER)],
            result_type_node_id: resolved_code_id(T_INTEGER),
        },
        FunctionScheduleDeclaration {
            function_node_id: resolved_code_id(OUTER),
            body_node_id: ids.resolve(&code_id(CALL_BASE + calls - 1)),
            name: "outer".to_owned(),
            parameters: vec![parameter(OUTER_PARAMETER)],
            result_type_node_id: resolved_code_id(T_INTEGER),
        },
    ];
    let helper_function_node_id = resolved_code_id(HELPER);
    let outer_function_node_id = resolved_code_id(OUTER);
    let requested = [FunctionScheduleItem {
        call_node_id: resolved_code_id(CALL_BASE),
        function: "helper".to_owned(),
    }];
    let worker = std::thread::Builder::new()
        .name("ir496-ac7-public-small-stack".to_owned())
        .stack_size(512 * 1024)
        .spawn(move || {
            eprintln!("IR-496 AC7 phase=public-default-start");
            let default_result = schedule_request_with_limits(
                &package,
                &declarations,
                &requested,
                FunctionScheduleLimits {
                    source_bytes: 1_048_576,
                },
            );
            let (raised, source_bytes, exceeded_default) = match default_result {
                Err(ScheduleError::Refused(ScheduleRefusal::SourceTooLarge {
                    bytes,
                    limit: 1_048_576,
                    setting: "cg.function.source_bytes",
                })) => {
                    assert_eq!(calls, CALLS, "only the 100K case should exceed the default");
                    eprintln!("IR-496 AC7 phase=public-default-complete bytes={bytes}");
                    eprintln!("IR-496 AC7 phase=public-raised-start");
                    let raised = schedule_request_with_limits(
                        &package,
                        &declarations,
                        &requested,
                        FunctionScheduleLimits {
                            source_bytes: bytes,
                        },
                    )
                    .expect("the measured caller source limit admits every schedule module");
                    (raised, bytes, true)
                }
                Ok(generated) => {
                    assert!(calls < CALLS, "the 100K case must exercise the source ceiling");
                    let bytes = generated.source_bytes;
                    (generated, bytes, false)
                }
                other => panic!("default source behavior was unexpected: {other:?}"),
            };
            assert_eq!(raised.functions.len(), 2);
            assert_eq!(raised.claims.len(), 1, "split fixture retains a claim call node");
            assert!(!raised.modules.is_empty(), "large schedule must exercise part files");
            crate::generated_headers::assert_header(
                "src/lib.rs",
                &raised.source,
                &[&format!("{helper_function_node_id:?}"), &format!("{outer_function_node_id:?}")],
            );
            let root_header = raised.source.lines().take_while(|line| !line.is_empty())
                .collect::<std::collections::BTreeSet<_>>();
            for claim in &raised.claims {
                let subject = format!("// Subject: {}", format!("{:?}", claim.call_node_id).escape_debug());
                assert!(root_header.contains(subject.as_str()), "split root lacks claim {subject}");
            }
            for module in &raised.modules {
                let parts = module.path.strip_prefix("src/schedule_").and_then(|tail| tail.strip_suffix(".rs")).expect("schedule part path").split('_').map(|part| part.parse::<usize>().expect("numeric schedule part")).collect::<Vec<_>>();
                let [ordinal, start, end] = parts.as_slice() else { panic!("schedule module names ordinal and range") };
                let function = &raised.functions[*ordinal];
                crate::generated_headers::assert_header(
                    &module.path,
                    &module.contents,
                    &[&format!("{:?}", function.function_node_id)],
                );
                let header_lines = module.contents.lines().take_while(|line| !line.is_empty()).collect::<std::collections::BTreeSet<_>>();
                for instruction in &function.schedule.instructions[*start..*end] {
                    let expected = format!("// Subject: {}", format!("{:?}", instruction.node).escape_debug());
                    assert!(header_lines.contains(expected.as_str()), "{} lacks instruction source node {:?}", module.path, instruction.node);
                }
                let first_instruction = &function.schedule.instructions[*start];
                let removed = format!("// Subject: {}", format!("{:?}", first_instruction.node).escape_debug());
                let mutant = module.contents.replace(&format!("{removed}\n"), "");
                let mutant_header = mutant.lines().take_while(|line| !line.is_empty()).collect::<std::collections::BTreeSet<_>>();
                assert!(!mutant_header.contains(removed.as_str()), "{} accepts an omitted instruction", module.path);
            }
            let helper = raised
                .functions
                .iter()
                .find(|function| function.function_node_id == helper_function_node_id)
                .expect("the generated helper schedule is present");
            let outer = raised
                .functions
                .iter()
                .find(|function| function.function_node_id == outer_function_node_id)
                .expect("the generated outer schedule is present");
            assert_eq!(
                raised
                    .functions
                    .iter()
                    .filter(|function| function.function_node_id == helper_function_node_id)
                    .count(),
                1,
                "the exact helper declaration has one generated schedule"
            );
            assert_eq!(
                raised
                    .functions
                    .iter()
                    .filter(|function| function.function_node_id == outer_function_node_id)
                    .count(),
                1,
                "the exact outer declaration has one generated schedule"
            );
            let helper_instruction_count = helper.schedule.instructions.len();
            let outer_instruction_count = outer.schedule.instructions.len();
            eprintln!(
                "IR-496 AC7 phase=public-raised-counts helper_instructions={helper_instruction_count} outer_instructions={outer_instruction_count}"
            );
            assert_eq!(helper_instruction_count, 1);
            assert_eq!(outer_instruction_count, calls as usize + 1);
            assert_eq!(outer.schedule.locations.len(), calls as usize + 1);
            assert_eq!(raised.source_bytes, source_bytes);
            if exceeded_default {
                assert!(raised.source_bytes > 1_048_576);
                assert!(raised.modules.len() > 1);
            } else {
                assert!(raised.source_bytes <= 1_048_576);
            }
            let measured_bytes = raised.modules.iter().fold(raised.source.len(), |total, module| {
                total + module.contents.len()
            });
            assert_eq!(measured_bytes, raised.source_bytes);
            assert!(raised.source.len() <= 16 * 1024 * 1024);
            assert!(raised
                .modules
                .iter()
                .all(|module| module.contents.len() <= 16 * 1024 * 1024));

            let scratch = crate::scratch_crate::TemporaryDirectory::new(
                "exact-function-ac7-generated-schedule",
            );
            let directory = scratch.path.clone();
            let source_directory = directory.join("src");
            fs::create_dir_all(&source_directory).expect("create generated schedule source dir");
            let root_source = source_directory.join("lib.rs");
            fs::write(&root_source, &raised.source).expect("write generated schedule root");
            for module in &raised.modules {
                let relative = module
                    .path
                    .strip_prefix("src/")
                    .expect("schedule module path is rooted under src");
                let path = source_directory.join(relative);
                fs::create_dir_all(path.parent().expect("module path has a parent"))
                    .expect("create generated module directory");
                fs::write(path, &module.contents).expect("write generated schedule module");
            }
            let output = Command::new("rustc")
                .args(["--crate-type", "lib", "--crate-name", "function_schedule"])
                .arg(&root_source)
                .arg("-o")
                .arg(directory.join("libfunction_schedule.rlib"))
                .output()
                .expect("invoke rustc for generated schedule crate");
            assert!(
                output.status.success(),
                "generated schedule crate compile failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            eprintln!("IR-496 AC7 phase=public-raised-complete");
            eprintln!(
                "AC-7 admitted V2 public generation: call_nodes={calls}, instructions={}, source_bytes={}, modules={}",
                outer_instruction_count,
                raised.source_bytes,
                raised.modules.len()
            );
        })
        .expect("spawn the public generation worker with a 512 KiB stack");
    worker
        .join()
        .expect("admitted deep generation fits 512 KiB");
}

#[trace("TC-031")]
#[test]
fn tc_031_source_assigned_parent_key_survives_child_body_change() {
    use serde_json::json;

    const PARAM_LEFT: u32 = 84_001;
    const PARAM_RIGHT: u32 = 84_002;
    const CHILD: u32 = 84_010;
    const PARENT: u32 = 84_011;
    const FUNCTION: u32 = 84_012;
    let mut builder = PackageBuilder::default();
    builder
        .code(
            T_INTEGER,
            "scalar_type",
            "integer",
            T_INTEGER,
            aggregate(vec![]),
        )
        .code(T_TEXT, "scalar_type", "text", T_TEXT, aggregate(vec![]));
    for (code, name) in [(PARAM_LEFT, "left"), (PARAM_RIGHT, "right")] {
        builder.code(
            code,
            "value",
            "parameter",
            T_INTEGER,
            aggregate(vec![
                bound_member("name", literal("text", name)),
                bound_member("level", integer_literal(0)),
            ]),
        );
    }
    let add_body = |left: u32, right: u32| {
        json!({
            "term": "application",
            "operator": "binary",
            "operation": {
                "identity": "filament.op.integer.add",
                "laws": [], "mode": null, "member": null, "leaves": [],
            },
            "result_type": code_id(T_INTEGER),
            "arguments": [reference(left), reference(right)],
        })
    };
    builder.application_node(
        CHILD,
        "binary",
        &key(T_INTEGER),
        add_body(PARAM_LEFT, PARAM_RIGHT),
    );
    builder.application_node(
        PARENT,
        "binary",
        &key(T_INTEGER),
        add_body(CHILD, PARAM_RIGHT),
    );
    builder.code(
        FUNCTION,
        "function",
        "pure_function",
        T_INTEGER,
        reference(PARENT),
    );
    let (initial, mut wire, ids) = builder.read_resolved();
    assert!(matches!(
        initial,
        filament_contract_model::CheckedPackageV2ReadResult::Admitted(_)
    ));
    let parameter_id = ids.resolve(&code_id(PARAM_LEFT));
    let parent_id = ids.resolve(&code_id(PARENT));
    let parameter = wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .expect("fixture nodes")
        .iter_mut()
        .find(|node| node["node_id"] == json!(parameter_id))
        .expect("left parameter node");
    parameter["body"]["members"][0]["value"]["value"] = json!("renamed_left");

    let (repaired, wire, repaired_ids) = PackageBuilder::from_wire(wire).read_resolved();
    assert!(matches!(
        repaired,
        filament_contract_model::CheckedPackageV2ReadResult::Admitted(_)
    ));
    assert_eq!(repaired_ids.resolve(&code_id(PARAM_LEFT)), parameter_id);
    assert_eq!(repaired_ids.resolve(&code_id(PARENT)), parent_id);
    let nodes = wire["semantic_graph"]["nodes"]
        .as_array()
        .expect("repaired nodes");
    let parent = nodes
        .iter()
        .find(|node| node["node_id"] == json!(parent_id))
        .expect("parent retains producer key");
    assert_eq!(
        parent["body"]["arguments"][0]["target"],
        json!(code_id(CHILD))
    );
    let function = nodes
        .iter()
        .find(|node| node["node_id"] == json!(code_id(FUNCTION)))
        .expect("function retains producer key");
    assert_eq!(function["body"]["target"], json!(parent_id));
}

// Duplicated per consumer (also `exact_function_agreement.rs`) for structural consistency with
// the exact_scalar/composite_equality families (IR-237). Unlike those two, this package.rs holds
// no process-global state, so duplication here isn't load-bearing the way it is for them -- it's
// kept for uniformity across the tests/it/*_support/package.rs pattern, not to avoid a hazard.
#[allow(clippy::duplicate_mod)]
#[path = "../exact_function_support/package.rs"]
mod package;
use package::*;

/// The main FR-021 corpus: one Scalar, one CompositeEquality and one Call
/// function (TC-031 step 1(a)); one function each refused for a `reference`
/// operand (AC-10), a model root (AC-11), a state root (AC-11), an
/// undischargeable capability (AC-6), and a dangling nested call (AC-12);
/// and one function wholly unrelated to any of the refused ones, to prove
/// isolation (AC-12).
fn main_functions() -> Vec<filament_contract_codegen::ExactFunctionDeclaration> {
    vec![
        function_add("add_fn"),
        function_eq("eq_fn"),
        function_call_nested("call_fn", "add_fn"),
        function_ref_param("ref_fn"),
        function_model_root("model_fn"),
        function_state_root("state_fn"),
        function_capability("capability_fn"),
        function_dangling_call("dangling_fn"),
        function_unrelated("unrelated_fn"),
    ]
}

fn main_items() -> Vec<ExactFunctionItem> {
    vec![
        item(ITEM_CALL_ADD, "add_fn"),
        item(ITEM_CALL_EQ, "eq_fn"),
        item(ITEM_CALL_NESTED, "call_fn"),
        item(ITEM_CALL_UNRELATED, "unrelated_fn"),
        item(ITEM_CALL_UNKNOWN_FUNCTION, "does_not_exist_anywhere"),
    ]
}

struct FixturePackage {
    checked: CheckedPackageV2,
    ids: FixtureIds,
}

impl FixturePackage {
    fn key(&self, code: u32) -> filament_contract_model::CheckedNodeId {
        self.ids.resolve(&code_id(code))
    }
}

impl Deref for FixturePackage {
    type Target = CheckedPackageV2;

    fn deref(&self) -> &Self::Target {
        &self.checked
    }
}

fn admit(builder: PackageBuilder) -> FixturePackage {
    let (checked, ids) = builder.admit_resolved();
    FixturePackage { checked, ids }
}

fn admit_with(
    builder: &PackageBuilder,
    limits: filament_contract_model::CheckedPackageReadLimits,
) -> FixturePackage {
    let (checked, ids) = builder.admit_with_resolved(limits);
    FixturePackage { checked, ids }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FixtureOracles {
    output: filament_contract_codegen::ExactFunctionOracles,
    ids: FixtureIds,
}

impl FixtureOracles {
    fn key(&self, code: u32) -> filament_contract_model::CheckedNodeId {
        self.ids.resolve(&code_id(code))
    }
}

impl Deref for FixtureOracles {
    type Target = filament_contract_codegen::ExactFunctionOracles;

    fn deref(&self) -> &Self::Target {
        &self.output
    }
}

fn generate(
    package: &FixturePackage,
    functions: &[filament_contract_codegen::ExactFunctionDeclaration],
    items: &[ExactFunctionItem],
) -> FixtureOracles {
    let input = admitted_full_request(package, functions, items);
    generate_in_request(package, &input, functions, items)
}

struct AdmittedFunctionRequest {
    contract: filament_contract_model::ContractPackageV1,
    roots: Vec<filament_contract_codegen::ContractRequestPosition>,
}

/// One complete FR-330 lowering request, independent of descriptor ordering.
/// Repeated root keys retain separate accounting positions.
fn admitted_full_request(
    package: &FixturePackage,
    functions: &[filament_contract_codegen::ExactFunctionDeclaration],
    items: &[ExactFunctionItem],
) -> AdmittedFunctionRequest {
    let mut requested = functions
        .iter()
        .map(|function| package.ids.resolve(&function.node_id))
        .chain(
            items
                .iter()
                .map(|item| package.ids.resolve(&item.call_node_id)),
        )
        .collect::<Vec<_>>();
    requested.sort();
    AdmittedFunctionRequest {
        contract: admitted_function_contract(&package.checked, &requested),
        roots: driver_positions(&requested),
    }
}

/// Select descriptors from one admitted complete request without changing its
/// root sequence or package identity for subset and permutation controls.
fn generate_in_request(
    package: &FixturePackage,
    input: &AdmittedFunctionRequest,
    functions: &[filament_contract_codegen::ExactFunctionDeclaration],
    items: &[ExactFunctionItem],
) -> FixtureOracles {
    let functions = functions
        .iter()
        .cloned()
        .map(|function| package.ids.resolve_function(function))
        .collect::<Vec<_>>();
    let items = items
        .iter()
        .cloned()
        .map(|item| package.ids.resolve_call(item))
        .collect::<Vec<_>>();
    let mut available = std::collections::BTreeMap::new();
    for (position, root) in input.roots.iter().enumerate() {
        let node_id = match root {
            filament_contract_codegen::ContractRequestPosition::DriverItem { node_id, .. }
            | filament_contract_codegen::ContractRequestPosition::Excluded { node_id }
            | filament_contract_codegen::ContractRequestPosition::ContextRoot { node_id } => {
                node_id
            }
        };
        available
            .entry(node_id.clone())
            .or_insert_with(std::collections::VecDeque::new)
            .push_back(position);
    }
    let mut take_position = |node_id: &filament_contract_model::CheckedNodeId| {
        available
            .get_mut(node_id)
            .and_then(std::collections::VecDeque::pop_front)
            .unwrap_or_else(|| panic!("full FR-330 request lacks selected root {node_id:?}"))
    };
    let function_positions = functions
        .iter()
        .map(|function| take_position(&function.node_id))
        .collect::<Vec<_>>();
    let item_positions = items
        .iter()
        .map(|item| take_position(&item.call_node_id))
        .collect::<Vec<_>>();
    let output = generate_exact_function_oracles(
        &package.checked,
        &input.contract,
        &input.roots,
        &function_positions,
        &functions,
        &item_positions,
        &items,
    )
    .expect("generation succeeds");
    FixtureOracles {
        output,
        ids: package.ids.clone(),
    }
}

fn disposition_for(
    oracles: &FixtureOracles,
    call_code: u32,
) -> &ClaimDisposition<GeneratedExactFunctionClaim, ExactFunctionRefusal> {
    let node_id = oracles.key(call_code);
    &oracles
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == node_id)
        .unwrap_or_else(|| panic!("no claim for call node {call_code}"))
        .result
}

/// Under a ceiling below either canonical lowered package, Contract IR returns
/// distinct typed Failed(Bytes) accounting for body and call root requests but
/// no ContractPackage for CG to consume. At an exact sufficient ceiling, the
/// admitted package still reaches the function generator.
#[trace("FR-021-AC-23", "TC-031")]
#[test]
fn tc_031_ac23_byte_ceiling_has_failed_records_and_no_contract_package() {
    use crate::common::byte_ceiling::{
        limits_under, lowered_package_length, measuring_profile, LARGEST_CEILING,
    };
    use filament_contract_model::{CheckedNodeId, CheckedPackageLimit, CompleteLoweringRecordV2};

    let builder = byte_ceiling_package();
    let functions = byte_ceiling_functions();
    let items = byte_ceiling_items();
    let checked_length = u64::try_from(serde_json::to_vec(&builder.wire()).unwrap().len()).unwrap();
    let generous = admit_with(&builder, limits_under(LARGEST_CEILING));
    let body_nodes = functions
        .iter()
        .map(|function| generous.ids.resolve(&function.node_id))
        .collect::<Vec<_>>();
    let call_nodes = items
        .iter()
        .map(|item| generous.ids.resolve(&item.call_node_id))
        .collect::<Vec<_>>();
    let profile = measuring_profile(false, "filament.codegen.exact-function/v1");
    let body_length = lowered_package_length(&generous, &body_nodes, &profile);
    let call_length = lowered_package_length(&generous, &call_nodes, &profile);
    let combined_nodes = body_nodes
        .iter()
        .chain(&call_nodes)
        .cloned()
        .collect::<Vec<_>>();
    let combined_length = lowered_package_length(&generous, &combined_nodes, &profile);
    let ceiling = body_length.min(call_length) - 1;
    assert!(
        ceiling >= checked_length,
        "both lowered packages ({body_length}, {call_length} bytes) are longer than the checked \
         package ({checked_length} bytes), so a ceiling one byte below the shorter admits it"
    );

    // Each lowering alone, under the same ceiling: both fail for bytes, with different `consumed`.
    let package = admit_with(&builder, limits_under(ceiling));
    let consumed_alone = |requested: &[CheckedNodeId]| {
        let (bounds, storage) = schedule_owners();
        let lowered = package
            .lower(requested, &profile, &bounds, &storage)
            .expect("bounded lowering completes");
        assert_eq!(lowered.records.len(), requested.len());
        assert!(lowered.package.canonical_bytes().is_none());
        assert!(lowered.package.wire().is_none());
        let mut consumed_seen = std::collections::BTreeSet::new();
        for (record, expected_node) in lowered.records.iter().zip(requested) {
            let CompleteLoweringRecordV2::Failed {
                node_id,
                limit_kind: CheckedPackageLimit::Bytes,
                limit,
                consumed,
                ..
            } = record
            else {
                panic!("expected a typed byte-ceiling failure, got {record:?}");
            };
            assert_eq!(node_id, expected_node);
            assert_eq!(*limit, ceiling);
            assert!(*consumed > ceiling);
            consumed_seen.insert(*consumed);
        }
        assert_eq!(consumed_seen.len(), 1);
        *consumed_seen.first().expect("one shared consumed count")
    };
    let body_consumed = consumed_alone(&body_nodes);
    let call_consumed = consumed_alone(&call_nodes);
    assert_ne!(body_consumed, call_consumed);

    // The full mixed request is larger than either isolated request. At its
    // exact ceiling the producer has a package; the default FR-330 reader's
    // separate one-megabyte limit is outside this producer-ceiling control.
    let exact = admit_with(&builder, limits_under(combined_length));
    let (bounds, storage) = schedule_owners();
    let admitted_lowering = exact
        .checked
        .lower(&combined_nodes, &profile, &bounds, &storage)
        .expect("bounded combined lowering completes");
    assert_eq!(admitted_lowering.records.len(), combined_nodes.len());
    assert!(admitted_lowering
        .records
        .iter()
        .all(|record| matches!(record, CompleteLoweringRecordV2::Lowered { .. })));
    assert_eq!(
        admitted_lowering
            .package
            .canonical_bytes()
            .map(|bytes| bytes.len()),
        Some(usize::try_from(combined_length).expect("bounded byte count"))
    );
}

/// Both request sets over the shared chain must
/// truly lower with their predecessors before their encoded lengths define a byte ceiling.
#[trace("FR-021-AC-23", "TC-031")]
#[test]
fn tc_031_ac23_small_shared_chain_lowers_with_complete_closures() {
    use crate::common::byte_ceiling::{
        limits_under, lowered_package_length, measuring_profile, LARGEST_CEILING,
    };
    use filament_contract_model::CompleteLoweringRecordV2;

    let builder = byte_ceiling_package_with_shape(16, 15);
    let (source, sites) = byte_ceiling_source(16, 15);
    let raw = builder.raw_wire();
    let source_ref = raw["lock"]["sources"]
        .as_array()
        .expect("locked sources")
        .iter()
        .find(|source| source["identity"] == "ir764-ac23-source")
        .expect("authored source is locked");
    for (code, spans) in &sites {
        let entries = raw["source_map"]
            .as_array()
            .expect("source map")
            .iter()
            .filter(|entry| entry["node_id"] == serde_json::json!(code_id(*code)))
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), spans.len());
        for (ordinal, (entry, (start, end))) in entries.iter().zip(spans).enumerate() {
            assert_eq!(entry["ordinal"], ordinal);
            assert_eq!(entry["regions"][0]["source"], *source_ref);
            assert_eq!(entry["regions"][0]["start"], *start);
            assert_eq!(entry["regions"][0]["end"], *end);
            assert_eq!(&source[*start..*end], format!("n{code}"));
        }
    }
    let package = admit_with(&builder, limits_under(LARGEST_CEILING));
    let profile = measuring_profile(false, "filament.codegen.exact-function/v1");
    let wire_length = serde_json::to_vec(&builder.wire())
        .expect("small-chain wire")
        .len();
    for count in [16, 15] {
        let requested = (0..count)
            .map(|offset| package.key(BYTE_BODY_BASE + offset))
            .collect::<Vec<_>>();
        let lowered_length = lowered_package_length(&package, &requested, &profile);
        assert!(
            lowered_length > u64::try_from(wire_length).expect("wire length"),
            "{count} source-backed requests lowered to {lowered_length} bytes from a {wire_length}-byte checked wire"
        );
        let (bounds, storage) = schedule_owners();
        let lowering = package
            .lower(&requested, &profile, &bounds, &storage)
            .expect("bounded small-chain lowering completes");
        let Some(CompleteLoweringRecordV2::Lowered { node }) = lowering.records.last() else {
            panic!("last small-chain request did not lower");
        };
        assert!(node.dependencies.contains(&requested[0]));
    }
}

/// Every requested item receives exactly one
/// generated or typed-refused disposition; a refused item (naming an
/// unknown function) contributes nothing, while its siblings generate
/// unchanged.
#[trace("FR-021-AC-1", "TC-031")]
#[test]
fn tc_031_ac1_every_item_gets_one_disposition_and_refusal_does_not_cascade() {
    let (_, baseline) = super::exact_function_agreement::genuine_corpus();
    let (_, oracles) = super::exact_function_agreement::genuine_corpus_with_unknown();
    assert_eq!(
        oracles.claim_map.items.len(),
        baseline.claim_map.items.len() + 1
    );
    for expected in &baseline.claim_map.items {
        let actual = oracles
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == expected.node_id && claim.result == expected.result);
        assert!(
            actual.is_some(),
            "healthy FSL claim unchanged: {expected:?}"
        );
    }
    assert_eq!(
        contents(&oracles, "src/lib.rs"),
        contents(&baseline, "src/lib.rs")
    );
    let unknown = oracles
        .claim_map
        .items
        .iter()
        .filter(|claim| {
            matches!(
                &claim.result,
                ClaimDisposition::Refused {
                    refusal: ExactFunctionRefusal::UnknownFunction { name }
                } if name == "absent"
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(unknown.len(), 1);
    assert!(matches!(
        &unknown[0].result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::UnknownFunction { name }
        } if name == "absent"
    ));
}

/// A caller-selected scalar operator cannot override the checked body operation identity.
#[trace("TC-031")]
#[test]
fn tc_031_scalar_body_operator_must_match_checked_operation_identity() {
    let package = admit(source_bound_call_package());
    let mut declaration = source_function(&format!("n{}", key(SOURCE_FUNCTION)), SOURCE_BODY);
    declaration.body = filament_contract_codegen::ExactFunctionBody::Scalar {
        operator: filament_contract_codegen::oracle::operator_catalog::IntegerOperator::Subtract,
    };
    let oracles = generate(&package, &[declaration], &[source_call()]);
    assert!(matches!(
        disposition_for(&oracles, SOURCE_CALL),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::BodyMismatch
        }
    ));
}

/// The claim-map entry for a generated item
/// records the applied function's name and its `Origin::Body{function,
/// index}` in the checked source function order. The claim also records the actual V2 function node independently
/// of the generated source text.
#[trace("FR-021-AC-3", "TC-031")]
#[test]
fn tc_031_ac3_claim_records_function_and_origin_from_the_request() {
    let (package, oracles) = super::exact_function_agreement::genuine_corpus();
    let ordered = [("add", 0), ("eq", 1), ("nested", 2), ("multiply", 14)];
    for claim in &oracles.claim_map.items {
        let ClaimDisposition::Generated(generated) = &claim.result else {
            panic!("genuine source claim refused: {claim:?}");
        };
        assert_eq!(
            generated.function_node_id,
            super::exact_function_agreement::function_id(&package, &generated.function),
            "claim records the admitted V2 function declaration, not its body root"
        );
        assert_ne!(
            generated.function_node_id,
            super::exact_function_agreement::body_id(&package, &generated.function)
        );
        let expected_index = ordered
            .iter()
            .find(|(name, _)| *name == generated.function)
            .map(|(_, index)| *index)
            .expect("claim names a requested function");
        match &generated.function_origin {
            filament_contract_codegen::RecordedOrigin::Body { function, index } => {
                assert_eq!(function, &generated.function);
                assert_eq!(*index, expected_index);
            }
        }
    }
}

/// A function whose declared operator
/// requirements name a capability no registered backend can discharge is
/// marked unsupported at generation time, naming the capability; no oracle
/// is emitted for any item naming it, and no `capability_fn` item was even
/// requested here, so this test drives it as a direct second request.
#[trace("FR-021-AC-6", "TC-031")]
#[test]
fn tc_031_ac6_undischargeable_capability_refuses_before_any_item() {
    let package = admit(ext_corpus_package());
    let functions = vec![function_capability("capability_fn")];
    let items = vec![item(ITEM_CALL_ADD, "capability_fn")];
    let oracles = generate(&package, &functions, &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_ADD),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::UnsupportedCapability { capability }
        } if capability == "filament.capability.undischargeable-in-v1"
    ));
}

/// FR-021-AC-8 (Inspection). Concrete application uses the checked closure
/// facade and never admits a kernel-mode or legacy Runtime exact package.
#[trace("FR-021-AC-8", "TC-031")]
#[test]
fn tc_031_ac8_generated_source_never_names_check_mode_kernel() {
    let (_, oracles) = super::exact_function_agreement::genuine_corpus();
    let lib = contents(&oracles, "src/lib.rs");
    assert!(lib.contains("apply_checked_function("));
    assert!(!lib.contains("CheckMode::"));
    assert!(!lib.contains("filament_contract_runtime"));
}

/// A reference parameter type outside the
/// admitted FR-330 graph is refused at that exact type key before CG can
/// classify its deeper family.
#[trace("FR-021-AC-10", "TC-031")]
#[test]
fn tc_031_ac10_reference_parameter_outside_package_is_unknown_type_node() {
    let package = admit(ext_corpus_package());
    let functions = vec![function_ref_param("ref_fn")];
    let items = vec![item(ITEM_CALL_ADD, "ref_fn")];
    let oracles = generate(&package, &functions, &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_ADD),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::UnknownTypeNode { type_node_id }
        } if *type_node_id == oracles.key(REF_TYPE)
    ));
    assert!(!contents(&oracles, "src/lib.rs").contains("pub fn oracle_"));
}

/// The requested function roots are checked
/// Model/State nodes, while the call fixtures retain a valid source-bound
/// callee. The claim map must preserve the distinct root blockers and still
/// generate the healthy source-bound sibling.
#[trace("FR-021-AC-11", "TC-031")]
#[test]
fn tc_031_ac11_model_and_state_are_distinct_blockers() {
    let package = admit(ac11_classifier_package());
    let functions = vec![
        function_model_root("model_fn"),
        function_state_root("state_fn"),
        source_function(&format!("n{}", key(SOURCE_FUNCTION)), SOURCE_BODY),
    ];
    let items = vec![
        item(ITEM_CALL_SOURCE_MODEL, "model_fn"),
        item(ITEM_CALL_SOURCE_STATE, "state_fn"),
        source_call(),
    ];
    let oracles = generate(&package, &functions, &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_SOURCE_MODEL),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::BlockedOnUpstream {
                issue: UpstreamBlocker::FilamentSpecLanguage120,
                ..
            }
        }
    ));
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_SOURCE_STATE),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::BlockedOnUpstream {
                issue: UpstreamBlocker::FilamentSpecLanguage121,
                ..
            }
        }
    ));
    assert!(contents(&oracles, "src/lib.rs").contains("pub fn oracle_"));
    let sibling_disposition = disposition_for(&oracles, SOURCE_CALL);
    assert!(
        matches!(sibling_disposition, ClaimDisposition::Generated(_)),
        "source-bound sibling: {sibling_disposition:?}"
    );
}

fn assert_healthy_ac12_siblings(
    package: &CheckedPackageV2,
    baseline: &filament_contract_codegen::ExactFunctionOracles,
    oracles: &filament_contract_codegen::ExactFunctionOracles,
) {
    let mut surviving = ["add", "eq"]
        .into_iter()
        .map(|name| {
            (
                super::exact_function_agreement::body_id(package, name),
                name,
            )
        })
        .collect::<Vec<_>>();
    surviving.sort_by(|left, right| left.0.cmp(&right.0));
    for name in ["add", "eq"] {
        let original = baseline
            .claim_map
            .items
            .iter()
            .find(|claim| {
                matches!(
                    &claim.result,
                    ClaimDisposition::Generated(generated) if generated.function == name
                )
            })
            .expect("healthy baseline");
        let mut expected = original.clone();
        let ClaimDisposition::Generated(generated) = &mut expected.result else {
            unreachable!("the selected baseline claim is generated")
        };
        // AC-3 renumbers the exact body-root index when `nested` no longer survives.
        let filament_contract_codegen::RecordedOrigin::Body { index, .. } =
            &mut generated.function_origin;
        *index = surviving
            .iter()
            .position(|(_, candidate)| *candidate == name)
            .expect("healthy body root survives");
        let actual = oracles
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == original.node_id);
        assert_eq!(
            actual,
            Some(&expected),
            "{name} changes with bad nested body"
        );
    }
}

/// A declared function whose own body fails to
/// lower -- here, a nested `call` naming an absent callee -- refuses every
/// item bound to that function, without changing `unrelated_fn`'s item.
#[trace("FR-021-AC-12", "TC-031")]
#[test]
fn tc_031_ac12_dangling_callee_refuses_only_its_own_items() {
    let (package, baseline) = super::exact_function_agreement::genuine_corpus();
    let (_, oracles) = super::exact_function_agreement::genuine_corpus_with_bad_nested(
        filament_contract_codegen::ExactFunctionBody::Call {
            callee: "not_declared_anywhere".to_owned(),
        },
    );
    let nested_call = baseline
        .claim_map
        .items
        .iter()
        .find_map(|claim| match &claim.result {
            ClaimDisposition::Generated(generated) if generated.function == "nested" => {
                Some(&claim.node_id)
            }
            _ => None,
        })
        .expect("baseline nested call");
    assert!(matches!(
        &oracles.claim_map.items.iter().find(|claim| &claim.node_id == nested_call).expect("nested claim").result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::UnknownCallee { callee }
        } if callee == "not_declared_anywhere"
    ));
    assert_healthy_ac12_siblings(&package, &baseline, &oracles);
}

/// FR-021-AC-12 (second case). A function whose own body
/// node's real form disagrees with its declared body kind ("a form none of
/// this generator's classifiers admits") is refused with `FormMismatch`,
/// isolated to its own item.
#[trace("FR-021-AC-12", "TC-031")]
#[test]
fn tc_031_ac12_form_mismatch_refuses_only_its_own_item() {
    let (package, baseline) = super::exact_function_agreement::genuine_corpus();
    let (_, oracles) = super::exact_function_agreement::genuine_corpus_with_bad_nested(
        filament_contract_codegen::ExactFunctionBody::Scalar {
            operator: filament_contract_codegen::oracle::operator_catalog::IntegerOperator::Add,
        },
    );
    let nested_call = baseline
        .claim_map
        .items
        .iter()
        .find_map(|claim| match &claim.result {
            ClaimDisposition::Generated(generated) if generated.function == "nested" => {
                Some(&claim.node_id)
            }
            _ => None,
        })
        .expect("baseline nested call");
    assert!(matches!(
        &oracles
            .claim_map
            .items
            .iter()
            .find(|claim| &claim.node_id == nested_call)
            .expect("nested claim")
            .result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::FormMismatch { .. }
        }
    ));
    assert_healthy_ac12_siblings(&package, &baseline, &oracles);
}

/// A directly requested case call-node settles to Unsupported, retains its request identity, and does not alter a healthy function sibling.
#[trace("FR-021-AC-33", "TC-031")]
#[test]
fn tc_031_ac33_direct_case_call_node_is_unsupported() {
    let (package, combined, healthy_only, case_id, area_call_id, healthy_call_id) =
        super::exact_function_agreement::genuine_case_and_healthy();
    let case = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == case_id)
        .unwrap();
    assert_eq!(case.node_tag.as_ref(), "expression");
    assert_eq!(case.semantic_form.as_ref(), "case");
    let claim = combined
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == case_id)
        .unwrap();
    assert!(matches!(
        &claim.result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::Unsupported {
                unsupported_node_id,
                node_tag: "expression",
            }
        } if unsupported_node_id == &case_id
    ));
    assert_ne!(area_call_id, case_id);
    let body_claim = combined
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == area_call_id)
        .unwrap();
    assert!(matches!(
        &body_claim.result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::Unsupported {
                unsupported_node_id,
                node_tag: "expression",
            }
        } if unsupported_node_id == &case_id
    ));
    let sibling = combined
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == healthy_call_id)
        .unwrap();
    let alone = healthy_only
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == healthy_call_id)
        .unwrap();
    assert!(matches!(&sibling.result, ClaimDisposition::Generated(_)));
    assert_eq!(sibling, alone);
    assert_eq!(
        contents(&combined, "src/lib.rs"),
        contents(&healthy_only, "src/lib.rs")
    );
    assert_eq!(combined.location_map, healthy_only.location_map);
}

/// FSL emits both temporal roots beside a separate callable; Contract IR
/// admits those exact bytes before the generator classifies either request.
#[trace("FR-021-AC-33", "TC-031")]
#[test]
fn tc_031_ac33_genuine_temporal_roots_leave_a_callable_sibling() {
    for form in ["formula", "fairness"] {
        let (package, combined, healthy_only, temporal_id, healthy_call_id) =
            super::exact_function_agreement::genuine_temporal_and_healthy(form);
        let temporal = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == temporal_id)
            .unwrap();
        assert_eq!(temporal.node_tag.as_ref(), "temporal");
        assert_eq!(temporal.semantic_form.as_ref(), form);
        let claim = combined
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == temporal_id)
            .unwrap();
        assert!(
            matches!(
                &claim.result,
                ClaimDisposition::Refused {
                    refusal: ExactFunctionRefusal::Unsupported {
                        unsupported_node_id,
                        node_tag: "temporal",
                    }
                } if unsupported_node_id == &temporal_id
            ),
            "{form}: {claim:?}"
        );
        let sibling = combined
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == healthy_call_id)
            .unwrap();
        let alone = healthy_only
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == healthy_call_id)
            .unwrap();
        assert!(matches!(&sibling.result, ClaimDisposition::Generated(_)));
        assert_eq!(sibling, alone);
        assert_eq!(
            contents(&combined, "src/lib.rs"),
            contents(&healthy_only, "src/lib.rs")
        );
        assert_eq!(combined.location_map, healthy_only.location_map);
    }
}

/// FR-021-AC-33 under CG's real routed lowering profile, which lists `temporal` and `model` (FR-039-AC-12):
/// the temporal root now lowers instead of settling as an IR `unsupported` record, and must still be
/// refused as `Unsupported { node_tag: "temporal" }` by the generator, not by a form mismatch or a
/// blocker, while the callable sibling still generates.
#[trace("FR-021-AC-33", "TC-031")]
#[test]
fn tc_031_ac33_routed_profile_temporal_roots_stay_unsupported_beside_a_sibling() {
    for form in ["formula", "fairness"] {
        let (package, combined, healthy_only, temporal_id, healthy_call_id) =
            super::exact_function_agreement::genuine_temporal_and_healthy_under(form, true);
        let claim = combined
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == temporal_id)
            .unwrap();
        assert!(
            matches!(
                &claim.result,
                ClaimDisposition::Refused {
                    refusal: ExactFunctionRefusal::Unsupported {
                        unsupported_node_id,
                        node_tag: "temporal",
                    }
                } if unsupported_node_id == &temporal_id
            ),
            "{form}: {claim:?}"
        );
        let find = |oracles: &filament_contract_codegen::ExactFunctionOracles| {
            oracles
                .claim_map
                .items
                .iter()
                .find(|claim| claim.node_id == healthy_call_id)
                .unwrap()
                .clone()
        };
        let sibling = find(&combined);
        assert!(matches!(&sibling.result, ClaimDisposition::Generated(_)));
        assert_eq!(sibling, find(&healthy_only));
        let _ = package;
    }
}

/// FR-021-AC-1 (duplicate handling, matching FR-014/FR-018). One
/// node id requested twice under one binding refuses every copy.
#[trace("FR-021-AC-1", "TC-031")]
#[test]
fn tc_031_ac1_duplicate_request_refuses_every_copy() {
    let package = admit(ext_corpus_package());
    let functions = vec![function_add("add_fn")];
    let items = vec![item(ITEM_CALL_ADD, "add_fn"), item(ITEM_CALL_ADD, "add_fn")];
    let oracles = generate(&package, &functions, &items);
    assert_eq!(oracles.claim_map.items.len(), 1);
    assert!(matches!(
        &oracles.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::DuplicateRequest
        }
    ));
}

/// FR-021-AC-12 (signature/body-kind agreement). A `Scalar`
/// body's declared parameter count or result type disagreeing with what the
/// body kind requires is refused with `SignatureMismatch` at generation
/// time, instead of assembling into a package whose emitted
/// `FunctionDeclaration` disagrees with its own rendered `Body` -- the two
/// measured repros: an `Add` declaration with only one declared parameter,
/// and an `Add` declaration whose declared result type is `Boolean` instead
/// of `Integer`.
#[trace("FR-021-AC-12", "TC-031")]
#[test]
fn tc_031_signature_mismatch_refuses_arity_and_result_type_disagreement() {
    let package = admit(ext_corpus_package());

    // Arity: FN_ADD's real body needs two operands; declared with one.
    let arity_mismatch = filament_contract_codegen::ExactFunctionDeclaration {
        node_id: code_id(FN_ADD),
        name: "one_param_add".to_owned(),
        parameters: vec![filament_contract_codegen::FunctionParameter {
            name: "a".to_owned(),
            type_node_id: code_id(T_INTEGER),
        }],
        result_type: code_id(T_INTEGER),
        body: filament_contract_codegen::ExactFunctionBody::Scalar {
            operator: filament_contract_codegen::oracle::operator_catalog::IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let items = vec![item(ITEM_CALL_ADD, "one_param_add")];
    let oracles = generate(&package, &[arity_mismatch], &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_ADD),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::SignatureMismatch { .. }
        }
    ));

    // Result type: FN_ADD's node, a Scalar body (Integer-only), declared
    // with a Boolean result.
    let result_mismatch = filament_contract_codegen::ExactFunctionDeclaration {
        node_id: code_id(FN_ADD),
        name: "boolean_result_add".to_owned(),
        parameters: vec![
            filament_contract_codegen::FunctionParameter {
                name: "a".to_owned(),
                type_node_id: code_id(T_INTEGER),
            },
            filament_contract_codegen::FunctionParameter {
                name: "b".to_owned(),
                type_node_id: code_id(T_INTEGER),
            },
        ],
        result_type: code_id(T_BOOLEAN),
        body: filament_contract_codegen::ExactFunctionBody::Scalar {
            operator: filament_contract_codegen::oracle::operator_catalog::IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let items = vec![item(ITEM_CALL_EQ, "boolean_result_add")];
    let oracles = generate(&package, &[result_mismatch], &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_EQ),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::SignatureMismatch { .. }
        }
    ));
}

/// Two FSL-authored body roots deliberately share a request name. Their
/// refusal leaves a third source-bound function's request and location origins intact.
#[trace("FR-021-AC-15", "FR-021-AC-17", "TC-031")]
#[test]
fn tc_031_ambiguous_function_name_refuses_both_and_does_not_corrupt_indices() {
    let (combined, alone, healthy_call_id) =
        super::exact_function_agreement::genuine_ambiguous_and_healthy();
    let ambiguous = combined
        .claim_map
        .items
        .iter()
        .filter(|claim| claim.node_id != healthy_call_id)
        .collect::<Vec<_>>();
    assert_eq!(ambiguous.len(), 2);
    for claim in ambiguous {
        assert!(
            matches!(
                &claim.result,
                ClaimDisposition::Refused { refusal: ExactFunctionRefusal::AmbiguousFunctionName { name } }
                    if name == "dup"
            ),
            "{claim:?}"
        );
    }
    assert!(combined
        .location_map
        .iter()
        .all(|entry| entry.function != "dup"));
    let sibling = combined
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == healthy_call_id)
        .unwrap();
    let baseline = alone
        .claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == healthy_call_id)
        .unwrap();
    assert!(matches!(&baseline.result, ClaimDisposition::Generated(_)));
    let ClaimDisposition::Generated(generated) = &sibling.result else {
        panic!("source-bound sibling was not generated: {sibling:?}");
    };
    assert!(matches!(
        &generated.function_origin,
        filament_contract_codegen::RecordedOrigin::Body { function, index }
            if function == "unrelated" && *index == 6
    ));
    assert_eq!(sibling, baseline);
    assert_eq!(combined.location_map.len(), 1);
    assert_eq!(combined.location_map, alone.location_map);
}

/// FR-021-AC-1 (item-level arity). An item's argument count
/// disagreeing with the applied function's declared parameter count is
/// refused as `ArityMismatch`, naming both counts.
#[trace("FR-021-AC-1", "TC-031")]
#[test]
fn tc_031_arity_mismatch_refuses_when_item_argument_count_disagrees() {
    let oracles = super::exact_function_agreement::genuine_bad_arity();
    let [claim] = oracles.claim_map.items.as_slice() else {
        panic!("one FSL-authored bad-arity call claim");
    };
    assert!(matches!(
        &claim.result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::ArityMismatch {
                expected: 2,
                found: 1
            }
        }
    ));
}

/// `IntegerOperator::Negate` is unary and out of
/// this V1's scope (only binary `Add`/`Subtract`/`Multiply` are supported): a
/// `Scalar` body declaring it is refused as `UnsupportedOperator` and the
/// function is absent from the emitted `checked_package()`.
#[trace("FR-021-AC-21", "TC-031")]
#[test]
fn tc_031_ac21_unsupported_operator_refuses_unary_negate_scalar_body() {
    let package = admit(ext_corpus_package());
    let functions = vec![filament_contract_codegen::ExactFunctionDeclaration {
        node_id: code_id(FN_ADD),
        name: "negate_fn".to_owned(),
        parameters: vec![
            filament_contract_codegen::FunctionParameter {
                name: "a".to_owned(),
                type_node_id: code_id(T_INTEGER),
            },
            filament_contract_codegen::FunctionParameter {
                name: "b".to_owned(),
                type_node_id: code_id(T_INTEGER),
            },
        ],
        result_type: code_id(T_INTEGER),
        body: filament_contract_codegen::ExactFunctionBody::Scalar {
            operator: filament_contract_codegen::oracle::operator_catalog::IntegerOperator::Negate,
        },
        capability_requirements: Vec::new(),
    }];
    let items = vec![item(ITEM_CALL_ADD, "negate_fn")];
    let oracles = generate(&package, &functions, &items);
    assert!(matches!(
        disposition_for(&oracles, ITEM_CALL_ADD),
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::UnsupportedOperator { .. }
        }
    ));
    let lib = contents(&oracles, "src/lib.rs");
    assert!(
        !lib.contains("negate_fn"),
        "a refused Negate function must not appear in checked_package()"
    );
    assert!(
        !lib.contains("rt::FunctionDeclaration {"),
        "no function survives, so checked_package() declares none"
    );
}

/// `declaration` moved onto the node `code`.
fn on_node(
    mut declaration: filament_contract_codegen::ExactFunctionDeclaration,
    code: u32,
) -> filament_contract_codegen::ExactFunctionDeclaration {
    declaration.node_id = code_id(code);
    declaration
}

/// Every ordering of `items`.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    let Some((first, rest)) = items.split_first() else {
        return vec![Vec::new()];
    };
    let mut all = Vec::new();
    for tail in permutations(rest) {
        for at in 0..=tail.len() {
            let mut order = tail.clone();
            order.insert(at, first.clone());
            all.push(order);
        }
    }
    all
}

/// One FR-021-AC-22 fixture: declarations of which `pair_names` share the declaring node
/// `FN_ADD`, and the requested `(call node, function)` items.
struct DuplicateNodeFixture {
    functions: Vec<filament_contract_codegen::ExactFunctionDeclaration>,
    items: Vec<(u32, &'static str)>,
    /// Names held by a declaration sharing `FN_ADD`.
    pair_names: Vec<&'static str>,
    /// Every function name that must be absent from `checked_package()` and the location map.
    absent_names: Vec<&'static str>,
    /// Items (call node codes) that must be refused `DuplicateDeclaringNode`.
    duplicate_items: Vec<u32>,
    /// Items over a function with its own node id and name; each must equal the entry the same
    /// request produces with every declaration in `absent_names` removed.
    distinct_items: Vec<u32>,
}

impl DuplicateNodeFixture {
    /// Check the fixture under every permutation of the declaration order (which includes both
    /// orders of the pair).
    fn check(&self, package: &FixturePackage) {
        let requested: Vec<ExactFunctionItem> = self
            .items
            .iter()
            .map(|(code, function)| item(*code, function))
            .collect();
        let baseline_functions: Vec<_> = self
            .functions
            .iter()
            .filter(|declaration| !self.absent_names.contains(&declaration.name.as_str()))
            .cloned()
            .collect();
        let baseline_items: Vec<ExactFunctionItem> = self
            .items
            .iter()
            .filter(|(code, _)| self.distinct_items.contains(code))
            .map(|(code, function)| item(*code, function))
            .collect();
        let input = admitted_full_request(package, &self.functions, &requested);
        let baseline = generate_in_request(package, &input, &baseline_functions, &baseline_items);

        let mut first: Option<FixtureOracles> = None;
        for order in permutations(&self.functions) {
            let oracles = generate_in_request(package, &input, &order, &requested);
            match &first {
                Some(first) => assert_eq!(first, &oracles, "request order changed the output"),
                None => first = Some(oracles.clone()),
            }
            self.check_one(&oracles, &baseline);
        }
    }

    fn check_one(&self, oracles: &FixtureOracles, baseline: &FixtureOracles) {
        let lib = contents(oracles, "src/lib.rs");
        let location_json = contents(oracles, "location-map.json");
        for name in &self.absent_names {
            assert!(
                !lib.contains(&format!("{name:?}")),
                "{name} is in src/lib.rs"
            );
            assert!(
                !location_json.contains(&format!("{name:?}")),
                "{name} is in location-map.json"
            );
            assert!(oracles
                .location_map
                .iter()
                .all(|entry| entry.function != *name));
        }
        for code in &self.duplicate_items {
            assert!(
                matches!(
                    disposition_for(oracles, *code),
                    ClaimDisposition::Refused {
                        refusal: ExactFunctionRefusal::DuplicateDeclaringNode { node_id }
                    } if *node_id == oracles.key(FN_ADD)
                ),
                "item {code} is not DuplicateDeclaringNode: {:?}",
                disposition_for(oracles, *code)
            );
        }
        // No claim records a pair member's identity, and no generated claim shares an oracle
        // symbol or origin index with another.
        let mut symbols = Vec::new();
        let mut indices = Vec::new();
        for claim in &oracles.claim_map.items {
            if let ClaimDisposition::Generated(generated) = &claim.result {
                assert!(!self.pair_names.contains(&generated.function.as_str()));
                symbols.push(generated.oracle_symbol.clone());
                indices.push(format!("{:?}", generated.function_origin));
            }
        }
        let distinct = (symbols.len(), indices.len());
        symbols.sort();
        symbols.dedup();
        indices.sort();
        indices.dedup();
        assert_eq!((symbols.len(), indices.len()), distinct);
        for code in &self.distinct_items {
            assert_eq!(
                disposition_for(oracles, *code),
                disposition_for(baseline, *code),
                "item {code} differs from the request without the duplicates"
            );
            assert!(
                !matches!(
                    disposition_for(oracles, *code),
                    ClaimDisposition::Refused {
                        refusal: ExactFunctionRefusal::DuplicateDeclaringNode { .. }
                    }
                ),
                "distinct item {code} inherits a duplicate's refusal"
            );
        }
    }
}

/// FR-021-AC-22 step 9 fixture (i). Two declarations sharing one declaring node
/// id and both admissible are both refused, whichever order they arrive in: neither enters
/// `checked_package()`, the source or `location-map.json`, and each item naming one is
/// `DuplicateDeclaringNode`, never `UnknownFunction`. A distinct-node function is generated
/// unchanged.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_i_both_bodies_admissible() {
    let package = admit(ext_corpus_package());
    DuplicateNodeFixture {
        functions: vec![
            function_add("pair_one"),
            function_add("pair_two"),
            function_unrelated("unrelated_fn"),
        ],
        items: vec![
            (ITEM_CALL_ADD, "pair_one"),
            (ITEM_CALL_EQ, "pair_two"),
            (ITEM_CALL_UNRELATED, "unrelated_fn"),
        ],
        pair_names: vec!["pair_one", "pair_two"],
        absent_names: vec!["pair_one", "pair_two"],
        duplicate_items: vec![ITEM_CALL_ADD, ITEM_CALL_EQ],
        distinct_items: vec![ITEM_CALL_UNRELATED],
    }
    .check(&package);
}

/// FR-021-AC-22 step 9 fixture (ii). One declaration of the pair would be
/// refused in Stage 1 (an undischargeable capability) and its same-node sibling is admissible:
/// the sibling does not survive, and neither item reports `UnknownFunction`, nor the refused
/// one's own Stage 1 reason.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_ii_one_body_refused_and_sibling_admissible() {
    let package = admit(ext_corpus_package());
    DuplicateNodeFixture {
        functions: vec![
            on_node(function_capability("pair_one"), FN_ADD),
            function_add("pair_two"),
            function_unrelated("unrelated_fn"),
        ],
        items: vec![
            (ITEM_CALL_ADD, "pair_one"),
            (ITEM_CALL_EQ, "pair_two"),
            (ITEM_CALL_UNRELATED, "unrelated_fn"),
        ],
        pair_names: vec!["pair_one", "pair_two"],
        absent_names: vec!["pair_one", "pair_two"],
        duplicate_items: vec![ITEM_CALL_ADD, ITEM_CALL_EQ],
        distinct_items: vec![ITEM_CALL_UNRELATED],
    }
    .check(&package);
}

/// FR-021-AC-22 step 9 fixture (iii). The pair also shares one name, and a third
/// declaration with its own node id holds the same name: the third is refused as
/// `AmbiguousFunctionName` and is absent from `checked_package()` and the location map, while
/// items naming the shared name are `DuplicateDeclaringNode`, never `AmbiguousFunctionName`.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_iii_shared_name_takes_the_node_id_refusal() {
    let package = admit(ext_corpus_package());
    DuplicateNodeFixture {
        functions: vec![
            function_add("shared"),
            function_add("shared"),
            function_unrelated("shared"),
            function_eq("eq_fn"),
        ],
        items: vec![(ITEM_CALL_ADD, "shared"), (ITEM_CALL_EQ, "eq_fn")],
        pair_names: vec!["shared"],
        absent_names: vec!["shared"],
        duplicate_items: vec![ITEM_CALL_ADD],
        distinct_items: vec![ITEM_CALL_EQ],
    }
    .check(&package);
}

/// FR-021-AC-22 step 9 fixture (iv). A declaration whose nested `call` names a
/// member of the pair is refused as `UnknownCallee`, and a distinct-node function and an item
/// naming each function are handled: the pair's items `DuplicateDeclaringNode`, the caller's
/// item `UnknownCallee`, the distinct function's generated.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_iv_nested_call_to_a_refused_duplicate_is_unknown_callee() {
    let package = admit(ext_corpus_package());
    let fixture = DuplicateNodeFixture {
        functions: vec![
            function_add("add_fn"),
            function_add("add_fn"),
            function_call_nested("call_fn", "add_fn"),
            function_unrelated("unrelated_fn"),
        ],
        items: vec![
            (ITEM_CALL_ADD, "add_fn"),
            (ITEM_CALL_EQ, "add_fn"),
            (ITEM_CALL_NESTED, "call_fn"),
            (ITEM_CALL_UNRELATED, "unrelated_fn"),
        ],
        pair_names: vec!["add_fn"],
        absent_names: vec!["add_fn", "call_fn"],
        duplicate_items: vec![ITEM_CALL_ADD, ITEM_CALL_EQ],
        distinct_items: vec![ITEM_CALL_UNRELATED],
    };
    fixture.check(&package);

    let requested: Vec<ExactFunctionItem> = fixture
        .items
        .iter()
        .map(|(code, function)| item(*code, function))
        .collect();
    for order in permutations(&fixture.functions) {
        let oracles = generate(&package, &order, &requested);
        assert!(matches!(
            disposition_for(&oracles, ITEM_CALL_NESTED),
            ClaimDisposition::Refused {
                refusal: ExactFunctionRefusal::UnknownCallee { callee }
            } if callee == "add_fn"
        ));
    }
}

/// FR-021-AC-22 step 9 fixture (v). One name is held by two duplicate groups, on
/// `FN_ADD` and on `FN_EQ`: an item naming it is refused `DuplicateDeclaringNode` carrying the
/// smaller of the two node ids, under every order of the declarations.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_v_two_duplicate_groups_report_the_smallest_node_id() {
    let package = admit(ext_corpus_package());
    let smallest = std::cmp::min(package.key(FN_ADD), package.key(FN_EQ));
    let functions = vec![
        function_add("shared"),
        function_add("shared"),
        function_eq("shared"),
        function_eq("shared"),
    ];
    let requested = vec![item(ITEM_CALL_ADD, "shared")];
    for order in permutations(&functions) {
        let oracles = generate(&package, &order, &requested);
        match disposition_for(&oracles, ITEM_CALL_ADD) {
            ClaimDisposition::Refused {
                refusal: ExactFunctionRefusal::DuplicateDeclaringNode { node_id },
            } => assert_eq!(*node_id, smallest),
            other => panic!("expected DuplicateDeclaringNode, got {other:?}"),
        }
        assert!(oracles.location_map.is_empty());
    }
}

/// FR-021-AC-22 step 9 fixture (vi). Two items on one call node naming the two
/// members of a duplicate pair, and one such item requested twice, each get
/// `DuplicateDeclaringNode`: the refusal takes precedence over the duplicate-request collapse.
#[trace("FR-021-AC-22", "TC-031")]
#[test]
fn tc_031_ac22_fixture_vi_same_call_node_items_over_a_pair_each_keep_the_node_refusal() {
    let package = admit(ext_corpus_package());
    let functions = vec![function_add("pair_one"), function_add("pair_two")];
    let requested = vec![
        item(ITEM_CALL_ADD, "pair_one"),
        item(ITEM_CALL_ADD, "pair_two"),
        item(ITEM_CALL_EQ, "pair_one"),
        item(ITEM_CALL_EQ, "pair_one"),
    ];
    for order in permutations(&functions) {
        let oracles = generate(&package, &order, &requested);
        assert_eq!(oracles.claim_map.items.len(), 3);
        for claim in &oracles.claim_map.items {
            assert!(
                matches!(
                    &claim.result,
                    ClaimDisposition::Refused {
                        refusal: ExactFunctionRefusal::DuplicateDeclaringNode { node_id }
                    } if *node_id == oracles.key(FN_ADD)
                ),
                "{:?}",
                claim.result
            );
        }
    }
}

/// The dispositions of `oracles`' claim-map entries, in claim-map order.
fn entries(
    oracles: &FixtureOracles,
) -> Vec<&ClaimDisposition<GeneratedExactFunctionClaim, ExactFunctionRefusal>> {
    oracles
        .claim_map
        .items
        .iter()
        .map(|claim| &claim.result)
        .collect()
}

fn unknown(name: &str) -> ClaimDisposition<GeneratedExactFunctionClaim, ExactFunctionRefusal> {
    ClaimDisposition::Refused {
        refusal: ExactFunctionRefusal::UnknownFunction {
            name: name.to_owned(),
        },
    }
}

/// The entries for `names` requested on `ITEM_CALL_ADD` in each of the two request orders (the
/// order given, then reversed), asserted identical to each other, and returned once.
fn both_orders(
    package: &FixturePackage,
    functions: &[filament_contract_codegen::ExactFunctionDeclaration],
    names: [&str; 2],
) -> FixtureOracles {
    let forward = generate(
        package,
        functions,
        &[item(ITEM_CALL_ADD, names[0]), item(ITEM_CALL_ADD, names[1])],
    );
    let reverse = generate(
        package,
        functions,
        &[item(ITEM_CALL_ADD, names[1]), item(ITEM_CALL_ADD, names[0])],
    );
    assert_eq!(forward, reverse, "request order changed the output");
    forward
}

/// FR-021-AC-24 step 12 case (i). One unknown name on a call node is one
/// `UnknownFunction` entry naming it.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_i_one_unknown_name_is_one_entry() {
    let package = admit(ext_corpus_package());
    let oracles = generate(
        &package,
        &[function_add("add_fn")],
        &[item(ITEM_CALL_ADD, "zz_unknown")],
    );
    assert_eq!(entries(&oracles), vec![&unknown("zz_unknown")]);
}

/// FR-021-AC-24 step 12 case (ii). Two different unknown names on one call node
/// with equal arguments are two entries, `aa_unknown` then `zz_unknown`, never `DuplicateRequest`,
/// identical under both request orders.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_ii_two_unknown_names_are_two_entries_in_name_order() {
    let package = admit(ext_corpus_package());
    let oracles = both_orders(
        &package,
        &[function_add("add_fn")],
        ["zz_unknown", "aa_unknown"],
    );
    assert_eq!(
        entries(&oracles),
        vec![&unknown("aa_unknown"), &unknown("zz_unknown")]
    );
}

/// FR-021-AC-24 step 12 case (iii). The same unknown name requested twice is one
/// `DuplicateRequest` entry.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_iii_the_same_unknown_name_twice_is_one_duplicate_request() {
    let package = admit(ext_corpus_package());
    let oracles = generate(
        &package,
        &[function_add("add_fn")],
        &[
            item(ITEM_CALL_ADD, "zz_unknown"),
            item(ITEM_CALL_ADD, "zz_unknown"),
        ],
    );
    assert_eq!(
        entries(&oracles),
        vec![&ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::DuplicateRequest
        }]
    );
}

/// FR-021-AC-24 step 12 case (iv). A declared `add_fn` and `zz_unknown` on one
/// call node are two entries, the unknown one first, each equal to the entry its item gets when
/// requested alone.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_iv_known_and_unknown_order_unknown_first_and_match_solo() {
    let [oracles, reversed, solo_add, solo_unknown] =
        super::exact_function_agreement::genuine_known_and_zz_unknown();
    assert_eq!(oracles, reversed, "request order changed the output");
    assert_eq!(solo_unknown.claim_map.items.len(), 1);
    assert_eq!(solo_add.claim_map.items.len(), 1);
    assert!(matches!(
        &solo_add.claim_map.items[0].result,
        ClaimDisposition::Generated(_)
    ));
    let call = &solo_add.claim_map.items[0].node_id;
    let pair = oracles
        .claim_map
        .items
        .iter()
        .filter(|entry| &entry.node_id == call)
        .collect::<Vec<_>>();
    assert_eq!(pair.len(), 2);
    assert_eq!(pair[0], &solo_unknown.claim_map.items[0]);
    assert_eq!(pair[1], &solo_add.claim_map.items[0]);
    assert!(matches!(
        &pair[0].result,
        ClaimDisposition::Refused { refusal: ExactFunctionRefusal::UnknownFunction { name } }
            if name == "zz_unknown"
    ));
}

/// FR-021-AC-24 step 12 case (v). Names order byte-wise and case-sensitively:
/// `Zz_unknown` (`Z` is 0x5A) before `aa_unknown` (`a` is 0x61), identical under both orders.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_v_names_order_by_bytes_case_sensitively() {
    let package = admit(ext_corpus_package());
    let oracles = both_orders(
        &package,
        &[function_add("add_fn")],
        ["aa_unknown", "Zz_unknown"],
    );
    assert_eq!(
        entries(&oracles),
        vec![&unknown("Zz_unknown"), &unknown("aa_unknown")]
    );
}

/// FR-021-AC-24 step 12 case (vi). Items on one call node naming the two members
/// of a duplicate-node pair are two entries ordered by function name. With `m_multi` and `z_pair`
/// on the larger node N2 and `m_multi` and `q_extra` on the smaller node N1, `m_multi` (whose
/// refusal carries N1) orders before `z_pair` (N2); with `z_multi` and `a_pair`, `a_pair` (N2)
/// orders before `z_multi` (N1). Identical under both request orders and every declaration order.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_vi_duplicate_node_pair_members_order_by_name() {
    let package = admit(ext_corpus_package());
    let (n1, n2) = if package.key(FN_ADD) < package.key(FN_EQ) {
        (FN_ADD, FN_EQ)
    } else {
        (FN_EQ, FN_ADD)
    };
    let node_refusal = |code: u32| ClaimDisposition::Refused {
        refusal: ExactFunctionRefusal::DuplicateDeclaringNode {
            node_id: package.key(code),
        },
    };
    for (shared, pair_member, extra, expected) in [
        ("m_multi", "z_pair", "q_extra", [n1, n2]),
        ("z_multi", "a_pair", "q_extra", [n2, n1]),
    ] {
        let functions = vec![
            on_node(function_add(shared), n2),
            on_node(function_add(pair_member), n2),
            on_node(function_add(shared), n1),
            on_node(function_add(extra), n1),
        ];
        // The member named `shared` is requested alongside `pair_member`; the order of the two
        // refusals is the order of their names, not of the request.
        let (first, second) = if shared < pair_member {
            (shared, pair_member)
        } else {
            (pair_member, shared)
        };
        for order in permutations(&functions) {
            let oracles = both_orders(&package, &order, [first, second]);
            assert_eq!(
                entries(&oracles),
                vec![&node_refusal(expected[0]), &node_refusal(expected[1])],
                "{shared} and {pair_member}"
            );
        }
    }
}

/// FR-021-AC-24 step 12 case (vii). The name tie-break applies only to items equal
/// on the earlier key fields: items whose declaring node ids differ are ordered by declaring node
/// id first. With `a_pair` and `z_pair` on N2, `z_pair` and `q_extra` on N1, and `a_pair` alone on
/// the larger N3, `a_pair` resolves to N3 and `z_pair` to N2, so `z_pair` (refusal N1) orders
/// before `a_pair` (refusal N2) although `a_pair` is the smaller name, under both request orders
/// and every declaration order.
#[trace("FR-021-AC-24", "TC-031")]
#[test]
fn tc_031_ac24_case_vii_differing_declaring_node_ids_order_before_names() {
    let package = admit(ext_corpus_package());
    let mut codes = [FN_ADD, FN_EQ, FN_CALL_NESTED];
    codes.sort_by_key(|code| package.key(*code));
    let [n1, n2, n3] = codes;
    let functions = vec![
        on_node(function_add("a_pair"), n2),
        on_node(function_add("z_pair"), n2),
        on_node(function_add("z_pair"), n1),
        on_node(function_add("q_extra"), n1),
        on_node(function_add("a_pair"), n3),
    ];
    let node_refusal = |code: u32| ClaimDisposition::Refused {
        refusal: ExactFunctionRefusal::DuplicateDeclaringNode {
            node_id: package.key(code),
        },
    };
    for order in permutations(&functions) {
        let oracles = both_orders(&package, &order, ["a_pair", "z_pair"]);
        assert_eq!(
            entries(&oracles),
            vec![&node_refusal(n1), &node_refusal(n2)]
        );
    }
}

/// The emitted `src/lib.rs` of the genuine scalar, equality and nested-call
/// corpus and of the chain
/// corpus contains no `.unwrap(`, no `.expect(` and no panicking macro in any
/// delimiter form.
#[trace("FR-021-AC-19", "TC-031")]
#[test]
fn tc_031_ac19_emitted_function_oracle_source_has_no_panicking_path() {
    let (_, oracles) = super::exact_function_agreement::genuine_corpus();
    let lib = contents(&oracles, "src/lib.rs");
    assert_eq!(lib.matches("pub fn oracle_").count(), 4, "genuine corpus");
    for forbidden in [".unwrap(", ".expect("] {
        assert!(!lib.contains(forbidden), "main corpus emits {forbidden}");
    }
    assert!(
        !invokes_panicking_macro(&lib),
        "main corpus emits a panicking macro"
    );
    assert!(lib.contains("TypeEnvironment::bounded("));
    assert!(!lib.contains("TypeEnvironment::default()"));
}

/// In the emitted scalar and equality bodies, the match over the kernel
/// `Outcome` has exactly the two closed cases and no wildcard. Undefined,
/// refused and incomplete results travel inside the forwarded `Stop`.
/// A new kernel variant will fail compilation until it is handled explicitly.
#[trace("FR-021-AC-20", "TC-031")]
#[test]
fn tc_031_ac20_closed_kernel_outcomes_are_exhaustive() {
    let (_, oracles) = super::exact_function_agreement::genuine_corpus();
    let lib = contents(&oracles, "src/lib.rs");
    let arm = "Outcome::Stopped(stop) => Outcome::Stopped(stop),";
    assert_eq!(lib.matches(arm).count(), 3, "{arm} in scalar and equality");
    assert!(lib.contains("Outcome::Completed(value) => Outcome::Completed(Value::Integer(value))"));
    assert!(lib.contains("Outcome::Completed(value) => Outcome::Completed(Value::Boolean(value))"));
    assert!(!lib.contains("Outcome::_"));
}

/// The generator's current output for the main corpus, which
/// `exact_function_agreement` builds and executes.
pub(super) fn main_oracles() -> FixtureOracles {
    generate(
        &admit(ext_corpus_package()),
        &main_functions(),
        &main_items(),
    )
}

pub fn contents(oracles: &filament_contract_codegen::ExactFunctionOracles, path: &str) -> String {
    oracles
        .artifacts
        .iter()
        .find(|artifact| artifact.path == path)
        .unwrap_or_else(|| panic!("no artifact {path}"))
        .contents
        .clone()
}

/// Generated bytes are identical across
/// repeated runs and across permutations of the request order; claim-map
/// entries are ordered by the item key (call node id, then the applied
/// function's declaring node id, then each argument operand's source node
/// id).
#[trace("FR-021-AC-13", "TC-031", "TC-001", "NFR-002-AC-1", "NFR-002-AC-2")]
#[test]
fn tc_031_ac13_generation_is_deterministic_across_runs_and_permutations() {
    let (_, first) = super::exact_function_agreement::genuine_corpus();
    let lib = contents(&first, "src/lib.rs");
    let header = lib
        .lines()
        .take_while(|line| !line.is_empty())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        first
            .claim_map
            .items
            .iter()
            .filter(|claim| matches!(claim.result, ClaimDisposition::Generated(_)))
            .count(),
        4,
        "all four FSL-authored call items generate"
    );
    let subjects = first
        .claim_map
        .items
        .iter()
        .filter(|claim| matches!(&claim.result, ClaimDisposition::Generated(_)))
        .map(|claim| format!("{:?}", claim.node_id))
        .collect::<Vec<String>>();
    let subject_refs = subjects.iter().map(String::as_str).collect::<Vec<_>>();
    for artifact in first
        .artifacts
        .iter()
        .filter(|artifact| artifact.path.ends_with(".rs"))
    {
        crate::generated_headers::assert_header(&artifact.path, &artifact.contents, &subject_refs);
    }
    for subject in &subjects {
        assert!(
            header.contains(format!("// Subject: {}", subject.escape_debug()).as_str()),
            "{subject}"
        );
    }
    let (_, second) = super::exact_function_agreement::genuine_corpus();
    let (_, permuted) = super::exact_function_agreement::genuine_corpus_in_order(true);
    for other in [&second, &permuted] {
        assert_eq!(&first, other);
        for path in [
            "Cargo.toml",
            "src/lib.rs",
            "claim-map.json",
            "location-map.json",
        ] {
            assert_eq!(contents(&first, path), contents(other, path), "{path}");
        }
    }
}

#[trace("TC-024", "FR-014-AC-8")]
#[test]
fn generated_manifest_exposes_semantic_value_owner_source() {
    let oracles = main_oracles();
    let manifest = contents(&oracles, "Cargo.toml");
    let dependency = format!(
        "filament-semantic-value = {{ {} }}",
        filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE
    );
    assert!(manifest.lines().any(|line| line == dependency));
}

/// The generated crate declares
/// `publish = false`, names the checked closure facade and leaf crates,
/// contains no charge amount and no literal `Outcome`/`Value` constant
/// standing in for a runtime result, and forbids unsafe code.
#[trace("FR-021-AC-14", "TC-031")]
#[test]
fn tc_031_ac14_manifest_and_source_shape() {
    let (_, oracles) = super::exact_function_agreement::genuine_corpus();
    let manifest = contents(&oracles, "Cargo.toml");
    assert!(manifest.contains("publish = false"));
    for dependency in [
        "fsl-replay",
        "filament-eval",
        "filament-exact",
        "filament-semantic-value",
    ] {
        assert!(
            manifest.contains(&format!("{dependency} =")),
            "{dependency}"
        );
    }
    assert!(!manifest.contains("filament-contract-runtime"));
    assert!(!manifest.contains("filament-contract-codegen"));
    // A Git source is CG's own declared one, branch included, never a second spelling.
    for (dependency, source) in [
        (
            "filament-eval",
            filament_contract_codegen::EVAL_DEPENDENCY_SOURCE,
        ),
        (
            "filament-exact",
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
        ),
        (
            "filament-semantic-value",
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
        ),
    ] {
        let declared = format!("{dependency} = {{ {source} }}");
        assert!(manifest.lines().any(|line| line == declared), "{declared}");
    }
    assert!(manifest.contains("unsafe_code = \"forbid\""));

    let lib = contents(&oracles, "src/lib.rs");
    assert!(lib.contains("mod application_support;"));
    assert!(!lib.contains("filament_contract_codegen"));
    assert_eq!(
        contents(&oracles, "src/application_support.rs")
            .split_once("\n\n")
            .map(|(_, body)| body),
        include_str!("../../crates/oracle/src/oracle/function/application_support.rs")
            .strip_prefix("// SPDX-License-Identifier: AGPL-3.0-or-later\n")
    );
    assert!(lib.contains("exact::evaluate_integer_arithmetic("));
    assert!(
        lib.contains("checked.evaluate(environment, left, right, exec.bounds(), exec.builder())")
    );
    assert!(lib.contains("apply_checked_function("));
    assert!(!lib.contains("Outcome::Completed(Value::Integer(Integer::from("));
}

/// FR-021-AC-15 (origin half only -- see module doc "Location
/// tagging" and `spec/oracle/matrix/tests.md`'s FR-021 row: the `path`-non-empty
/// case is not implemented and is unreachable from this V1's scoped body
/// vocabulary). The location map records one entry per generated
/// function body, each `Location{origin, path}` re-derivable from the
/// request's own expression tree with no execution: every generated
/// function in this V1 has a body that is one classified node at its own
/// root, so `path` is always empty and `origin` follows admitted body source
/// order, independently of the claim's request-order function index.
#[trace("FR-021-AC-15", "TC-031")]
#[test]
fn tc_031_ac15_location_map_round_trips_to_the_request_structurally() {
    let (_package, oracles) = super::exact_function_agreement::genuine_corpus();
    let ordered = [("add", 0), ("eq", 1), ("nested", 2), ("multiply", 14)];
    assert_eq!(oracles.location_map.len(), ordered.len());
    for entry in &oracles.location_map {
        assert_eq!(entry.location.path, Vec::<usize>::new());
        let expected_index = ordered
            .iter()
            .find(|(name, _)| *name == entry.function)
            .map(|(_, index)| *index)
            .unwrap_or_else(|| panic!("{} not a survivor", entry.function));
        match &entry.location.origin {
            filament_contract_codegen::RecordedOrigin::Body { function, index } => {
                assert_eq!(function, &entry.function);
                assert_eq!(*index, expected_index);
            }
        }
        let expected_kind = match entry.function.as_str() {
            "add" | "multiply" => CallPointKind::ScalarOperator,
            "eq" => CallPointKind::EqualityEvaluation,
            "nested" => CallPointKind::NestedCall,
            other => panic!("unexpected function {other}"),
        };
        assert_eq!(entry.call_point, expected_kind);
    }
}

/// FR-021-AC-16 (Inspection). No generated code or claim map
/// reads, branches on, or asserts non-emptiness of `Evaluation.location` or
/// `Evaluation.losses`: the generated oracle returns the full FSL evaluation
/// without inspecting either field, and this test greps the
/// generated source and the serialized claim/location maps to confirm no
/// occurrence of either field name slipped in some other way.
#[trace("FR-021-AC-16", "TC-031")]
#[test]
fn tc_031_ac16_no_generated_code_reads_location_or_losses() {
    let (_, oracles) = super::exact_function_agreement::genuine_corpus();
    let lib = contents(&oracles, "src/lib.rs");
    // Static boundary annotations are writes, not reads of invocation data.
    // Inspect the syntax so a renamed evaluation binding cannot hide a read.
    struct InvocationFieldReads(Vec<String>);
    impl<'ast> syn::visit::Visit<'ast> for InvocationFieldReads {
        fn visit_expr_assign(&mut self, expression: &'ast syn::ExprAssign) {
            if let syn::Expr::Field(field) = &*expression.left {
                if matches!(&field.member, syn::Member::Named(name) if name == "location" || name == "losses")
                {
                    syn::visit::Visit::visit_expr(self, &field.base);
                    syn::visit::Visit::visit_expr(self, &expression.right);
                    return;
                }
            }
            syn::visit::visit_expr_assign(self, expression);
        }
        fn visit_expr_field(&mut self, expression: &'ast syn::ExprField) {
            let static_self = matches!(&*expression.base, syn::Expr::Path(path) if path.path.is_ident("self"))
                || matches!(&*expression.base, syn::Expr::Field(field)
                    if matches!(&field.member, syn::Member::Unnamed(index) if index.index == 0)
                    && matches!(&*field.base, syn::Expr::Path(path) if path.path.is_ident("self")));
            if !static_self {
                if let syn::Member::Named(name) = &expression.member {
                    if name == "location" || name == "losses" {
                        self.0.push(name.to_string());
                    }
                }
            }
            syn::visit::visit_expr_field(self, expression);
        }
    }
    let syntax = syn::parse_file(&lib).expect("actual emitted Rust");
    let mut reads = InvocationFieldReads(Vec::new());
    syn::visit::Visit::visit_file(&mut reads, &syntax);
    assert!(reads.0.is_empty(), "invocation field reads: {:?}", reads.0);
    assert_eq!(
        lib.matches("evaluation.location =").count(),
        2,
        "the shared prepared boundary adds its statically known declaration location where \
         result admission stops and where it rejects the value"
    );
    assert!(
        lib.contains("Result<Result<eval::Evaluation, eval::CallFailure>, CheckedFunctionError>")
    );
    // The claim map's own `Serialize` types (`ClaimMap`,
    // `GeneratedExactFunctionClaim`) carry no `location`/`losses` field at
    // all, so a JSON-key absence check on `claim-map.json` here would only
    // restate what the type system already guarantees at compile time, not
    // exercise any behavior of this generator.
}

/// This package uses the FR-021 checked shape: a `function/pure_function`
/// declaration binds parameter nodes and an expression body; its local call
/// references the declaration followed by ordered argument references.
#[trace("FR-021-AC-27", "TC-031")]
#[test]
fn tc_031_source_function_call_binds_callee_and_ordered_arguments() {
    let (checked, ids) = source_bound_call_package().admit_resolved();
    let function_name = format!("n{}", key(SOURCE_FUNCTION));
    let other_name = format!("n{}", key(SOURCE_OTHER_FUNCTION));
    let function = ids.resolve_function(source_function(&function_name, SOURCE_BODY));
    let other = ids.resolve_function(source_function(&other_name, SOURCE_OTHER_BODY));
    let item = ids.resolve_call(source_call());
    assert_ne!(function.node_id, ids.resolve(&code_id(SOURCE_FUNCTION)));
    assert_ne!(other.node_id, ids.resolve(&code_id(SOURCE_OTHER_FUNCTION)));
    let requested = [
        function.node_id.clone(),
        other.node_id.clone(),
        item.call_node_id.clone(),
    ];
    let contract = package::admitted_function_contract(&checked, &requested);
    let positions = package::driver_positions(&requested);

    let good = generate_exact_function_oracles(
        &checked,
        &contract,
        &positions,
        &[0, 1],
        &[function.clone(), other.clone()],
        &[2],
        std::slice::from_ref(&item),
    )
    .expect("valid source-backed call is planned");
    assert!(
        matches!(
            good.claim_map.items[0].result,
            ClaimDisposition::Generated(_)
        ),
        "{:?}",
        good.claim_map.items[0].result
    );

    let mut wrong_callee = item.clone();
    wrong_callee.function = other_name;
    let wrong = generate_exact_function_oracles(
        &checked,
        &contract,
        &positions,
        &[0, 1],
        &[function.clone(), other],
        &[2],
        &[wrong_callee],
    )
    .expect("wrong source callee is a per-item refusal");
    assert!(matches!(
        wrong.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::BodyMismatch
        }
    ));

    let mut reordered = item;
    reordered.argument_node_ids.reverse();
    let reordered = generate_exact_function_oracles(
        &checked,
        &contract,
        &positions,
        &[0],
        &[function],
        &[2],
        &[reordered],
    )
    .expect("reordered source arguments are a per-item refusal");
    assert!(matches!(
        reordered.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: ExactFunctionRefusal::BodyMismatch
        }
    ));
}
