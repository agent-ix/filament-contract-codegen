//! FR-021 direct-function corpus from one FSL source and separate Contract IR admission.

use filament_contract_codegen::checked_function_key;
use filament_contract_codegen::oracle::operator_catalog::IntegerOperator;
use filament_contract_codegen::{
    generate_exact_function_oracles as generate_exact_function_oracles_impl, ClaimDisposition,
    EqualityOperatorKind, ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem,
    FunctionParameter,
};
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, CheckedTerm,
};
use filament_eval::FamilyOutcome;
use filament_exact::{Integer, IntegerArithmetic, IntegerInterval, Outcome, Value};
use filament_semantic_value::object_closure::ObjectClosure;
use fsl_replay::{
    acquire_checked_closure as acquire_checked_closure_impl, ApplicationEnvironment, CompileUnit,
    DependencyInput, LibraryName, ReplayLimits, SourceIdentity, StageLimits, SuppliedLibrary,
};
use ix_trace_rs::trace;

#[allow(clippy::duplicate_mod)]
#[path = "../exact_function_support/package.rs"]
mod package;

#[allow(dead_code)]
#[path = "../clause_admission_support/mod.rs"]
mod clause_admission_support;
use super::kani_obligations_state_frame::model;

const SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function add using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x + y }\n",
    "function eq using v(x: Int[0, 9], y: Int[0, 9]): Boolean pure { x = y }\n",
    "function nested using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { add(x, y) }\n",
    "function probe_add using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { add(x, y) }\n",
    "function probe_eq using v(x: Int[0, 9], y: Int[0, 9]): Boolean pure { eq(x, y) }\n",
    "function probe_nested using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { nested(x, y) }\n",
    "function unrelated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x - y }\n",
    "function probe_unrelated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { unrelated(x, y) }\n",
    "function add_fn using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x + y }\n",
    "function probe_add_fn using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { add_fn(x, y) }\n",
    "function repeated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x + x }\n",
    "function probe_repeated using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { repeated(x, y) }\n",
    "function swapped using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { add(y, x) }\n",
    "function probe_swapped using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { swapped(x, y) }\n",
    "function multiply using v(x: Int[-9, 9], y: Int[-9, 9]): Integer pure { x * y }\n",
    "function probe_multiply using v(x: Int[-9, 9], y: Int[-9, 9]): Integer pure { multiply(x, y) }\n",
);

const LIBRARY_SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function imported_base using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x + y }\n",
    "function imported using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { imported_base(x, y) }\n",
    "function probe_imported using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { imported(x, y) }\n",
);

const IMPORTER_SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "import \"test/function-library\" as lib;\n",
    "function caller using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { lib::imported(x, y) }\n",
);

fn library_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "function-library")
}

fn importer_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "function-importer")
}

fn source_identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "ir595-agreement")
}

fn request_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

fn acquire_checked_closure(
    unit: CompileUnit<'_>,
    packages: &fsl_model_intake::ModelPackageInput,
    dependencies: &DependencyInput,
    stage_limits: StageLimits,
    replay_limits: ReplayLimits,
) -> Result<filament_contract_codegen::replay::CheckedClosureCompilation, impl std::fmt::Debug> {
    let (bounds, storage) = request_owners();
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.exact_function_agreement"),
    );
    acquire_checked_closure_impl(
        unit,
        packages,
        dependencies,
        stage_limits,
        replay_limits,
        &exec,
    )
}

fn generate_exact_function_oracles(
    source: &CheckedPackageV2,
    package: &filament_contract_model::ContractPackageV1,
    requested: &[filament_contract_codegen::ContractRequestPosition],
    function_positions: &[usize],
    functions: &[ExactFunctionDeclaration],
    item_positions: &[usize],
    items: &[ExactFunctionItem],
) -> Result<
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::OracleGenerationError,
> {
    let (bounds, storage) = request_owners();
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

fn admitted_source_text(source: &str) -> CheckedPackageV2 {
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL admits the genuine function source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read(
        acquired.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    );
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("Contract IR admits FSL's exact package bytes: {read:?}");
    };
    *package
}

fn admitted_source() -> CheckedPackageV2 {
    admitted_source_text(SOURCE)
}

pub(super) fn function_id(package: &CheckedPackageV2, name: &str) -> CheckedNodeId {
    package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration
                .as_ref()
                .is_some_and(|declaration| declaration.qualified_name == [Box::<str>::from(name)])
        })
        .unwrap_or_else(|| panic!("source function {name}"))
        .node_id
        .clone()
}

pub(super) fn body_id(package: &CheckedPackageV2, name: &str) -> CheckedNodeId {
    let function = function_id(package, name);
    let node = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == function)
        .expect("function node belongs to the admitted graph");
    let CheckedTerm::Aggregate { members, .. } = &node.body else {
        panic!("{name} has no function body binding");
    };
    members
        .iter()
        .find_map(|member| match member {
            CheckedTerm::Binding {
                name: binding,
                value,
                ..
            } if binding.as_ref() == "body" => match value.as_ref() {
                CheckedTerm::Reference { target } => Some(target.clone()),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or_else(|| panic!("{name} has no checked body root"))
}

fn type_id(package: &CheckedPackageV2, form: &str) -> CheckedNodeId {
    package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "scalar_type" && node.semantic_form.as_ref() == form)
        .unwrap_or_else(|| panic!("source type {form}"))
        .node_id
        .clone()
}

fn item(package: &CheckedPackageV2, probe: &str, function: &str) -> ExactFunctionItem {
    let call_node_id = body_id(package, probe);
    let node = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == call_node_id)
        .expect("probe body is a checked call");
    let CheckedTerm::Application { arguments, .. } = &node.body else {
        panic!("{probe} body is not an application");
    };
    let expected = function_id(package, function);
    let Some(CheckedTerm::Reference { target }) = arguments.first() else {
        panic!("{probe} has no callable target");
    };
    assert_eq!(target, &expected, "{probe} selects {function}");
    let argument_node_ids = arguments[1..]
        .iter()
        .map(|argument| match argument {
            CheckedTerm::Reference { target } => target.clone(),
            other => panic!("probe argument was not a checked reference: {other:?}"),
        })
        .collect();
    ExactFunctionItem {
        call_node_id,
        function: function.to_owned(),
        argument_node_ids,
    }
}

pub(super) fn genuine_corpus() -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    genuine_corpus_request(false, false, None)
}

pub(super) fn genuine_corpus_in_order(
    reverse: bool,
) -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    genuine_corpus_request(reverse, false, None)
}

pub(super) fn genuine_corpus_with_unknown() -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    genuine_corpus_request(false, true, None)
}

pub(super) fn genuine_corpus_with_bad_nested(
    body: ExactFunctionBody,
) -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    genuine_corpus_request(false, false, Some(body))
}

pub(super) fn genuine_ambiguous_and_healthy() -> (
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::ExactFunctionOracles,
    CheckedNodeId,
) {
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let boolean = type_id(&package, "boolean");
    let declaration = |source_name: &str, name: &str, result_type, body| ExactFunctionDeclaration {
        node_id: body_id(&package, source_name),
        name: name.to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: integer.clone(),
            })
            .collect(),
        result_type,
        body,
        capability_requirements: Vec::new(),
    };
    let functions = [
        declaration(
            "add",
            "dup",
            integer.clone(),
            ExactFunctionBody::Scalar {
                operator: IntegerOperator::Add,
            },
        ),
        declaration(
            "eq",
            "dup",
            boolean,
            ExactFunctionBody::CompositeEquality {
                operator: EqualityOperatorKind::Equal,
            },
        ),
        declaration(
            "unrelated",
            "unrelated",
            integer.clone(),
            ExactFunctionBody::Scalar {
                operator: IntegerOperator::Subtract,
            },
        ),
    ];
    assert_ne!(functions[0].node_id, functions[1].node_id);
    assert_ne!(functions[0].node_id, functions[2].node_id);
    assert_ne!(functions[1].node_id, functions[2].node_id);
    let mut duplicate_item = item(&package, "probe_add", "add");
    duplicate_item.function = "dup".to_owned();
    let mut second_duplicate_item = item(&package, "probe_eq", "eq");
    second_duplicate_item.function = "dup".to_owned();
    let healthy_item = item(&package, "probe_unrelated", "unrelated");
    let healthy_call_id = healthy_item.call_node_id.clone();
    let mut roots = functions
        .iter()
        .map(|function| function.node_id.clone())
        .chain([
            duplicate_item.call_node_id.clone(),
            second_duplicate_item.call_node_id.clone(),
            healthy_call_id.clone(),
        ])
        .collect::<Vec<_>>();
    roots.sort();
    let positions = package::driver_positions(&roots);
    let position = |id: &CheckedNodeId| roots.iter().position(|root| root == id).unwrap();
    let contract = package::admitted_function_contract(&package, &roots);
    let combined = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &functions
            .iter()
            .map(|function| position(&function.node_id))
            .collect::<Vec<_>>(),
        &functions,
        &[
            position(&duplicate_item.call_node_id),
            position(&second_duplicate_item.call_node_id),
            position(&healthy_call_id),
        ],
        &[duplicate_item, second_duplicate_item, healthy_item.clone()],
    )
    .expect("ambiguous source request generates one healthy survivor");
    let only = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[position(&functions[2].node_id)],
        std::slice::from_ref(&functions[2]),
        &[position(&healthy_call_id)],
        &[healthy_item],
    )
    .expect("healthy source request generates");
    (combined, only, healthy_call_id)
}

pub(super) fn genuine_bad_arity() -> filament_contract_codegen::ExactFunctionOracles {
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let declaration = ExactFunctionDeclaration {
        node_id: body_id(&package, "add"),
        name: "add".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: integer.clone(),
            })
            .collect(),
        result_type: integer,
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let mut item = item(&package, "probe_add", "add");
    item.argument_node_ids.truncate(1);
    let mut roots = vec![declaration.node_id.clone(), item.call_node_id.clone()];
    roots.sort();
    let positions = package::driver_positions(&roots);
    let function_position = roots
        .iter()
        .position(|id| id == &declaration.node_id)
        .unwrap();
    let item_position = roots
        .iter()
        .position(|id| id == &item.call_node_id)
        .unwrap();
    let contract = package::admitted_function_contract(&package, &roots);
    generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[function_position],
        &[declaration],
        &[item_position],
        &[item],
    )
    .expect("FSL-authored call with caller-supplied bad arity is classified")
}

pub(super) fn genuine_known_and_zz_unknown() -> [filament_contract_codegen::ExactFunctionOracles; 4]
{
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let declaration = ExactFunctionDeclaration {
        node_id: body_id(&package, "add_fn"),
        name: "add_fn".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: integer.clone(),
            })
            .collect(),
        result_type: integer,
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let known = item(&package, "probe_add_fn", "add_fn");
    let mut unknown = known.clone();
    unknown.function = "zz_unknown".to_owned();
    let mut roots = vec![
        declaration.node_id.clone(),
        known.call_node_id.clone(),
        unknown.call_node_id.clone(),
    ];
    roots.sort();
    let positions = package::driver_positions(&roots);
    let contract = package::admitted_function_contract(&package, &roots);
    let mut occurrences = roots
        .iter()
        .enumerate()
        .filter(|(_, id)| *id == &known.call_node_id)
        .map(|(index, _)| index);
    let first_call = occurrences.next().expect("first call request");
    let second_call = occurrences.next().expect("second call request");
    let function_position = roots
        .iter()
        .position(|id| id == &declaration.node_id)
        .unwrap();
    let run = |item_positions: &[usize], items: &[ExactFunctionItem]| {
        generate_exact_function_oracles(
            &package,
            &contract,
            &positions,
            &[function_position],
            std::slice::from_ref(&declaration),
            item_positions,
            items,
        )
        .expect("genuine known/unknown call request")
    };
    [
        run(
            &[first_call, second_call],
            &[known.clone(), unknown.clone()],
        ),
        run(
            &[second_call, first_call],
            &[unknown.clone(), known.clone()],
        ),
        run(&[first_call], &[known]),
        run(&[second_call], &[unknown]),
    ]
}

pub(super) fn genuine_case_and_healthy() -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::ExactFunctionOracles,
    CheckedNodeId,
    CheckedNodeId,
    CheckedNodeId,
) {
    const CASE_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "union Shape { Empty, Circle(Integer), Rect(Integer, Integer) }\n",
        "function area using v(s: Shape): Integer pure { case s { Empty: 0; Circle(r): r; Rect(w, h): w * h; } }\n",
        "function probe_area using v(s: Shape): Integer pure { area(s) }\n",
        "function healthy using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { x + y }\n",
        "function probe_healthy using v(x: Int[0, 9], y: Int[0, 9]): Integer pure { healthy(x, y) }\n",
    );
    let package = admitted_source_text(CASE_SOURCE);
    let case_id = body_id(&package, "area");
    let body_id = body_id(&package, "healthy");
    let healthy_item = item(&package, "probe_healthy", "healthy");
    let healthy_call_id = healthy_item.call_node_id.clone();
    let area_item = item(&package, "probe_area", "area");
    let area_call_id = area_item.call_node_id.clone();
    let mut direct_item = healthy_item.clone();
    direct_item.call_node_id = case_id.clone();
    let declaration = ExactFunctionDeclaration {
        node_id: body_id.clone(),
        name: "healthy".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: type_id(&package, "integer"),
            })
            .collect(),
        result_type: type_id(&package, "integer"),
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let shape_type = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.semantic_form.as_ref() == "union" && node.node_tag.as_ref() == "composite_type"
        })
        .expect("FSL emits the declared Shape union")
        .node_id
        .clone();
    let area_declaration = ExactFunctionDeclaration {
        node_id: case_id.clone(),
        name: "area".to_owned(),
        parameters: vec![FunctionParameter {
            name: "s".to_owned(),
            type_node_id: shape_type,
        }],
        result_type: type_id(&package, "integer"),
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Multiply,
        },
        capability_requirements: Vec::new(),
    };
    let mut roots = vec![
        body_id.clone(),
        case_id.clone(),
        healthy_call_id.clone(),
        area_call_id.clone(),
    ];
    roots.sort();
    let positions = package::driver_positions(&roots);
    let position = |id: &CheckedNodeId| roots.iter().position(|root| root == id).unwrap();
    let contract = package::admitted_function_contract(&package, &roots);
    let combined = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[position(&body_id), position(&case_id)],
        &[declaration.clone(), area_declaration],
        &[
            position(&case_id),
            position(&area_call_id),
            position(&healthy_call_id),
        ],
        &[direct_item, area_item, healthy_item.clone()],
    )
    .expect("case and healthy function share one admitted source");
    let healthy_only = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[position(&body_id)],
        &[declaration],
        &[position(&healthy_call_id)],
        &[healthy_item],
    )
    .expect("healthy function alone generates");
    (
        package,
        combined,
        healthy_only,
        case_id,
        area_call_id,
        healthy_call_id,
    )
}

pub(super) fn genuine_temporal_and_healthy(
    form: &str,
) -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::ExactFunctionOracles,
    CheckedNodeId,
    CheckedNodeId,
) {
    genuine_temporal_and_healthy_under(form, false)
}

/// As [`genuine_temporal_and_healthy`], lowered under CG's real routed profile when `routed`.
pub(super) fn genuine_temporal_and_healthy_under(
    form: &str,
    routed: bool,
) -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
    filament_contract_codegen::ExactFunctionOracles,
    CheckedNodeId,
    CheckedNodeId,
) {
    let twin = clause_admission_support::Twin::new();
    let original = String::from_utf8(twin.unit).expect("authored model source");
    let mut lines = original.lines();
    let language = lines.next().expect("language header");
    let value_profile = lines.next().expect("model-complete profile");
    let model = lines.next().expect("authored model selection");
    let model_identity: String = serde_json::from_str(
        model
            .split_once('=')
            .expect("authored model selection")
            .1
            .trim()
            .trim_end_matches(';'),
    )
    .expect("authored model package identity");
    let source = format!(
        "{language}\n{value_profile}\n\
         profile t = \"filament.temporal.infinite-trace/v1\";\n\
         {model}\n\
         temporal ReachesTwo using t over (a: Bank::Account) clock \"model-steps\" on origin {{\n\
         fair weak each Bank::Account::deposit;\n\
         always eventually holds(a.balance = 2) }}\n\
         function healthy using v(x: Int[0, 9], y: Int[0, 9]): Integer pure {{ x + y }}\n\
         function probe_healthy using v(x: Int[0, 9], y: Int[0, 9]): Integer pure {{ healthy(x, y) }}\n"
    );
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-temporal.native",
            bytes: source.as_bytes(),
        },
        &crate::model_packages([twin.domain.as_slice()]),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL admits the model-backed temporal and function source");
    let bytes = acquired.package().package().bytes();
    let wire: serde_json::Value = serde_json::from_slice(bytes).expect("FSL V2 JSON");
    let mut evidence = CheckedPackageEvidence::new();
    for feature in wire["lock"]["required_features"]
        .as_array()
        .expect("required features")
    {
        evidence.support_feature(feature.as_str().expect("feature name"));
    }
    evidence
        .insert_domain_package_document(model_identity, twin.domain.clone())
        .expect("one model document");
    let read = CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), &evidence);
    let CheckedPackageV2ReadResult::Admitted(package) = read else {
        panic!("Contract IR admits the exact FSL temporal bytes: {read:?}");
    };
    let package = *package;
    let temporal_id = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "temporal" && node.semantic_form.as_ref() == form)
        .unwrap_or_else(|| panic!("FSL emitted temporal {form}"))
        .node_id
        .clone();
    let body_id = body_id(&package, "healthy");
    let healthy_item = item(&package, "probe_healthy", "healthy");
    let healthy_call_id = healthy_item.call_node_id.clone();
    let mut temporal_item = healthy_item.clone();
    temporal_item.call_node_id = temporal_id.clone();
    let declaration = ExactFunctionDeclaration {
        node_id: body_id.clone(),
        name: "healthy".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: type_id(&package, "integer"),
            })
            .collect(),
        result_type: type_id(&package, "integer"),
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let mut roots = vec![
        body_id.clone(),
        temporal_id.clone(),
        healthy_call_id.clone(),
    ];
    roots.sort();
    let positions = package::driver_positions(&roots);
    let position = |id: &CheckedNodeId| roots.iter().position(|root| root == id).unwrap();
    let contract = if routed {
        package::admitted_function_contract_routed(&package, &roots)
    } else {
        package::admitted_function_contract(&package, &roots)
    };
    let combined = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[position(&body_id)],
        std::slice::from_ref(&declaration),
        &[position(&temporal_id), position(&healthy_call_id)],
        &[temporal_item, healthy_item.clone()],
    )
    .expect("temporal root and healthy function share one admitted source");
    let healthy_only = generate_exact_function_oracles(
        &package,
        &contract,
        &positions,
        &[position(&body_id)],
        &[declaration],
        &[position(&healthy_call_id)],
        &[healthy_item],
    )
    .expect("healthy function alone generates");
    (
        package,
        combined,
        healthy_only,
        temporal_id,
        healthy_call_id,
    )
}

fn imported_corpus() -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    let compiled = acquire_checked_closure(
        CompileUnit {
            source: library_identity(),
            package_name: "test/function-library".to_owned(),
            path: "function-library.native",
            bytes: LIBRARY_SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL admits the genuine library source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read(
        compiled.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    );
    let CheckedPackageV2ReadResult::Admitted(library) = read else {
        panic!("IR admits the exact FSL library bytes: {read:?}");
    };
    let library = *library;
    let imported_base = ExactFunctionDeclaration {
        node_id: body_id(&library, "imported_base"),
        name: "imported_base".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: type_id(&library, "integer"),
            })
            .collect(),
        result_type: type_id(&library, "integer"),
        body: ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
        capability_requirements: Vec::new(),
    };
    let declaration = ExactFunctionDeclaration {
        node_id: body_id(&library, "imported"),
        name: "imported".to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: type_id(&library, "integer"),
            })
            .collect(),
        result_type: type_id(&library, "integer"),
        body: ExactFunctionBody::Call {
            callee: "imported_base".to_owned(),
        },
        capability_requirements: Vec::new(),
    };
    let item = item(&library, "probe_imported", "imported");
    let mut roots = vec![
        imported_base.node_id.clone(),
        declaration.node_id.clone(),
        item.call_node_id.clone(),
    ];
    roots.sort();
    let positions = package::driver_positions(&roots);
    let position = |id: &CheckedNodeId| roots.iter().position(|root| root == id).unwrap();
    let contract = package::admitted_function_contract(&library, &roots);
    let generated = generate_exact_function_oracles(
        &library,
        &contract,
        &positions,
        &[
            position(&imported_base.node_id),
            position(&declaration.node_id),
        ],
        &[imported_base, declaration],
        &[position(&item.call_node_id)],
        &[item],
    )
    .expect("one imported library body and its FSL-authored call");
    (library, generated)
}

fn declared_source_body(
    package: &CheckedPackageV2,
    name: &str,
    result_type: CheckedNodeId,
    body: ExactFunctionBody,
) -> ExactFunctionDeclaration {
    let integer = type_id(package, "integer");
    ExactFunctionDeclaration {
        node_id: body_id(package, name),
        name: name.to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: integer.clone(),
            })
            .collect(),
        result_type,
        body,
        capability_requirements: Vec::new(),
    }
}

fn generated_for_source_body(
    package: &CheckedPackageV2,
    functions: &[ExactFunctionDeclaration],
    probe: &str,
    function: &str,
) -> filament_contract_codegen::ExactFunctionOracles {
    let item = item(package, probe, function);
    generated_for_source_items(package, functions, &[item])
}

fn generated_for_source_items(
    package: &CheckedPackageV2,
    functions: &[ExactFunctionDeclaration],
    items: &[ExactFunctionItem],
) -> filament_contract_codegen::ExactFunctionOracles {
    let mut roots = functions
        .iter()
        .map(|declaration| declaration.node_id.clone())
        .chain(items.iter().map(|item| item.call_node_id.clone()))
        .collect::<Vec<_>>();
    roots.sort();
    let positions = package::driver_positions(&roots);
    let position = |id: &CheckedNodeId| roots.iter().position(|root| root == id).unwrap();
    let contract = package::admitted_function_contract(package, &roots);
    generate_exact_function_oracles(
        package,
        &contract,
        &positions,
        &functions
            .iter()
            .map(|declaration| position(&declaration.node_id))
            .collect::<Vec<_>>(),
        functions,
        &items
            .iter()
            .map(|item| position(&item.call_node_id))
            .collect::<Vec<_>>(),
        items,
    )
    .expect("genuine source request generates a typed disposition")
}

/// Positional rendering cannot turn x+x into x+y.

#[trace("FR-021-AC-2", "TC-031")]
#[test]
fn tc_031_repeated_source_operand_refuses_positional_add_body() {
    let package = admitted_source();
    let requested = declared_source_body(
        &package,
        "repeated",
        type_id(&package, "integer"),
        ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
    );
    let generated = generated_for_source_body(&package, &[requested], "probe_repeated", "repeated");
    assert!(matches!(
        &generated.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: filament_contract_codegen::ExactFunctionRefusal::BodyMismatch
        }
    ));
    assert!(generated.location_map.is_empty());
}

/// A checked add(y,x) cannot render add(x,y).

#[trace("FR-021-AC-2", "TC-031")]
#[test]
fn tc_031_reordered_source_call_refuses_positional_nested_body() {
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let add = declared_source_body(
        &package,
        "add",
        integer.clone(),
        ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
    );
    let swapped = declared_source_body(
        &package,
        "swapped",
        integer,
        ExactFunctionBody::Call {
            callee: "add".to_owned(),
        },
    );
    let generated =
        generated_for_source_body(&package, &[add, swapped], "probe_swapped", "swapped");
    assert!(matches!(
        &generated.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: filament_contract_codegen::ExactFunctionRefusal::BodyMismatch
        }
    ));
    assert_eq!(generated.location_map.len(), 1, "only add may render");
}

/// A checked call to `add` cannot render a
/// request-named, same-arity call to `unrelated`.
#[trace("FR-021-AC-2", "TC-031")]
#[test]
fn tc_031_source_callee_refuses_requested_alternate_and_keeps_sibling() {
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let unrelated = declared_source_body(
        &package,
        "unrelated",
        integer.clone(),
        ExactFunctionBody::Scalar {
            operator: IntegerOperator::Subtract,
        },
    );
    let nested = declared_source_body(
        &package,
        "nested",
        integer,
        ExactFunctionBody::Call {
            callee: "unrelated".to_owned(),
        },
    );
    let healthy = item(&package, "probe_unrelated", "unrelated");
    let adverse = item(&package, "probe_nested", "nested");
    let generated = generated_for_source_items(
        &package,
        &[unrelated, nested],
        &[healthy.clone(), adverse.clone()],
    );
    let disposition = |node_id: &CheckedNodeId| {
        &generated
            .claim_map
            .items
            .iter()
            .find(|claim| &claim.node_id == node_id)
            .expect("both FSL call items retain a disposition")
            .result
    };
    assert!(matches!(
        disposition(&adverse.call_node_id),
        ClaimDisposition::Refused {
            refusal: filament_contract_codegen::ExactFunctionRefusal::BodyMismatch
        }
    ));
    assert!(matches!(
        disposition(&healthy.call_node_id),
        ClaimDisposition::Generated(item) if item.function == "unrelated"
    ));
    assert_eq!(generated.location_map.len(), 1);
    assert_eq!(generated.location_map[0].function, "unrelated");
}

/// A source `=` does not authorize a `!=` body.

#[trace("FR-021-AC-2", "TC-031")]
#[test]
fn tc_031_source_equal_refuses_requested_not_equal_body() {
    let package = admitted_source();
    let requested = declared_source_body(
        &package,
        "eq",
        type_id(&package, "boolean"),
        ExactFunctionBody::CompositeEquality {
            operator: EqualityOperatorKind::NotEqual,
        },
    );
    let generated = generated_for_source_body(&package, &[requested], "probe_eq", "eq");
    assert!(matches!(
        &generated.claim_map.items[0].result,
        ClaimDisposition::Refused {
            refusal: filament_contract_codegen::ExactFunctionRefusal::BodyMismatch
        }
    ));
    assert!(generated.location_map.is_empty());
}

fn genuine_corpus_request(
    reverse: bool,
    include_unknown: bool,
    bad_nested: Option<ExactFunctionBody>,
) -> (
    CheckedPackageV2,
    filament_contract_codegen::ExactFunctionOracles,
) {
    let package = admitted_source();
    let integer = type_id(&package, "integer");
    let boolean = type_id(&package, "boolean");
    let declaration = |name: &str, result_type: CheckedNodeId, body| ExactFunctionDeclaration {
        node_id: body_id(&package, name),
        name: name.to_owned(),
        parameters: ["x", "y"]
            .into_iter()
            .map(|name| FunctionParameter {
                name: name.to_owned(),
                type_node_id: integer.clone(),
            })
            .collect(),
        result_type,
        body,
        capability_requirements: Vec::new(),
    };
    let mut functions = [
        declaration(
            "add",
            integer.clone(),
            ExactFunctionBody::Scalar {
                operator: IntegerOperator::Add,
            },
        ),
        declaration(
            "eq",
            boolean,
            ExactFunctionBody::CompositeEquality {
                operator: EqualityOperatorKind::Equal,
            },
        ),
        declaration(
            "nested",
            integer.clone(),
            ExactFunctionBody::Call {
                callee: "add".to_owned(),
            },
        ),
        declaration(
            "multiply",
            integer.clone(),
            ExactFunctionBody::Scalar {
                operator: IntegerOperator::Multiply,
            },
        ),
    ];
    if let Some(body) = bad_nested {
        functions[2].body = body;
    }
    let mut items = vec![
        item(&package, "probe_add", "add"),
        item(&package, "probe_eq", "eq"),
        item(&package, "probe_nested", "nested"),
        item(&package, "probe_multiply", "multiply"),
    ];
    if include_unknown {
        let mut unknown = items[0].clone();
        unknown.function = "absent".to_owned();
        items.push(unknown);
    }
    if reverse {
        functions.reverse();
        items.reverse();
    }
    let mut requested = functions
        .iter()
        .map(|function| function.node_id.clone())
        .chain(items.iter().map(|item| item.call_node_id.clone()))
        .collect::<Vec<_>>();
    if !include_unknown {
        // The baseline and refused-item run must share one admitted IR
        // request, including the extra accounted call occurrence.
        requested.push(item(&package, "probe_add", "add").call_node_id);
    }
    requested.sort();
    let admitted = package::admitted_function_contract(&package, &requested);
    let mut positions = std::collections::BTreeMap::<_, std::collections::VecDeque<_>>::new();
    for (position, node_id) in requested.iter().enumerate() {
        positions.entry(node_id).or_default().push_back(position);
    }
    let mut take = |node_id: &CheckedNodeId| {
        positions
            .get_mut(node_id)
            .and_then(std::collections::VecDeque::pop_front)
            .expect("canonical lowering retains every request occurrence")
    };
    let function_positions = functions
        .iter()
        .map(|function| take(&function.node_id))
        .collect::<Vec<_>>();
    let item_positions = items
        .iter()
        .map(|item| take(&item.call_node_id))
        .collect::<Vec<_>>();
    let generated = generate_exact_function_oracles(
        &package,
        &admitted,
        &package::driver_positions(&requested),
        &function_positions,
        &functions,
        &item_positions,
        &items,
    )
    .expect("one source and one IR lowering generate the corpus");
    (package, generated)
}

#[trace("FR-021-AC-32", "FR-021-AC-35", "TC-031")]
#[test]
fn tc_031_genuine_fsl_source_generates_four_direct_function_claims() {
    let (package, generated) = genuine_corpus();
    let claims = generated
        .claim_map
        .items
        .iter()
        .map(|claim| &claim.result)
        .collect::<Vec<_>>();
    assert_eq!(claims.len(), 4);
    assert!(
        claims
            .iter()
            .all(|claim| matches!(claim, ClaimDisposition::Generated(_))),
        "{claims:?}"
    );
    let nodes = package
        .resolved_graph()
        .nodes
        .iter()
        .map(|node| &node.node_id)
        .collect::<std::collections::BTreeSet<_>>();
    for claim in &generated.claim_map.items {
        let ClaimDisposition::Generated(value) = &claim.result else {
            panic!("genuine claim refused")
        };
        assert!(nodes.contains(&value.semantic_type));
        assert!(nodes.contains(&value.function_node_id));
        assert!(!value.dependencies.contains(&value.node_id));
        for id in value
            .dependencies
            .iter()
            .chain(&value.bounds)
            .chain(&value.claims)
        {
            assert!(
                nodes.contains(id),
                "claim metadata must retain its original V2 identity: {id:?}"
            );
        }
        for occurrence in &value.source_map {
            assert!(
                package.source_map().contains(occurrence),
                "source occurrence must come from the admitted V2 package"
            );
        }
    }
    let source = generated
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .expect("generated source")
        .contents
        .as_str();
    assert_eq!(source.matches("pub fn oracle_").count(), 4);
    assert!(source.contains("apply_checked_function("));
    assert!(source.contains("selected_nested_call_site("));
    assert!(!source.contains("filament_contract_runtime"));
}

/// This leg uses FSL's own
/// interpreter through an unregistered facade registry.
#[trace("FR-021-AC-2", "FR-021-AC-35", "TC-031")]
#[test]
fn tc_031_independent_fr485_session_runs_all_four_functions_without_registration() {
    let package = admitted_source();
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("fresh FSL acquisition");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner identity");
    for (name, expected) in [
        ("add", Value::Integer(Integer::from(7_u64))),
        ("eq", Value::Boolean(false)),
        ("nested", Value::Integer(Integer::from(7_u64))),
        ("multiply", Value::Integer(Integer::from(28_u64))),
    ] {
        let function = function_id(&package, name);
        let (bounds, storage) = request_owners();
        let wire = checked_function_key(&package, &function, &bounds, &storage)
            .expect("admitted function wire identity");
        let selection = handle
            .lookup_callable(&owner, &wire, &bounds, &storage)
            .expect("FSL selection");
        let mut registry = handle.registry();
        let environment = ApplicationEnvironment::new(ObjectClosure::default());
        let bounds = filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let no_origins = filament_eval::origins::CheckedOriginMaps {
            units: &[],
            expression: None,
        };
        let mut exec = filament_eval::Exec::new(
            &bounds,
            &no_origins,
            filament_eval::StorageLimits {
                builder_bytes: storage.bound(),
                pending_bytes: storage.bound(),
            },
        );
        let left = if name == "multiply" { 4_u64 } else { 3_u64 };
        let right = if name == "multiply" { 7_u64 } else { 4_u64 };
        let arguments = vec![
            Value::Integer(Integer::from(left)),
            Value::Integer(Integer::from(right)),
        ];
        let evaluation = registry
            .begin_call_default(&selection, arguments, &environment, &mut exec)
            .expect("FSL accepts a direct call")
            .run()
            .expect("FSL interpreter completes");
        match (&evaluation.outcome, expected) {
            (
                FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(actual))),
                Value::Integer(expected),
            ) => {
                assert_eq!(actual, &expected, "{name}");
            }
            (
                FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(actual))),
                Value::Boolean(expected),
            ) => {
                assert_eq!(*actual, expected, "{name}");
            }
            other => panic!("{name}: unexpected direct application {other:?}"),
        }
    }
}

/// The exact native operation refuses 28 when the result domain is `[-9, 9]`.
#[trace("FR-014-AC-18", "FR-014-AC-21", "TC-024")]
#[test]
fn bounded_multiply_result_refuses_the_value_28() {
    let bounds = filament_exact::Bounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 4096);
    let domain = IntegerInterval::construct(
        Integer::from(-9_i64),
        Integer::from(9_i64),
        &bounds,
        &storage,
    )
    .expect("valid bounded result interval");
    let left = Integer::from(4_u64);
    let right = Integer::from(7_u64);
    let outcome = filament_exact::evaluate_integer_arithmetic(
        IntegerArithmetic::Multiply(&left, &right),
        Some(&domain),
        &bounds,
        &storage,
    );
    assert!(
        matches!(outcome, filament_exact::Outcome::Stopped(_)),
        "28 lies outside the admitted result interval"
    );
}

/// The static request origin is checked against
/// a FSL-issued site in the retained source body, not emitted Rust text.
#[trace("FR-021-AC-17", "TC-031")]
#[test]
fn tc_031_nested_static_origin_matches_the_fsl_checked_call_site() {
    let (package, generated) = genuine_corpus();
    let static_origin = &generated
        .location_map
        .iter()
        .find(|entry| entry.function == "nested")
        .expect("nested location record")
        .location
        .origin;
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: source_identity(),
            package_name: "ir595-agreement".to_owned(),
            path: "ir595-agreement.native",
            bytes: SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("fresh FSL checked closure");
    let handle = acquired.handle();
    let owner = LibraryName::new(package.name().to_owned()).expect("admitted owner");
    let (bounds, storage) = request_owners();
    let wire = checked_function_key(
        &package,
        &function_id(&package, "nested"),
        &bounds,
        &storage,
    )
    .expect("source function wire id");
    let selection = handle
        .lookup_callable(&owner, &wire, &bounds, &storage)
        .expect("FSL nested selection");
    let site = filament_contract_codegen::selected_nested_call_site(
        &package,
        &body_id(&package, "nested"),
        &acquired,
        &selection,
        &bounds,
        &storage,
    )
    .expect("FSL issues the admitted nested call site");
    let (
        filament_contract_codegen::RecordedOrigin::Body {
            function: static_name,
            index: static_index,
        },
        filament_semantic_value::location::ExpressionOwner::Body {
            function: fsl_name,
            index: fsl_index,
        },
    ) = (static_origin, &site.location().origin)
    else {
        panic!("different nested call origin kinds");
    };
    assert_eq!(static_name, fsl_name);
    assert_eq!(static_index, fsl_index);
}

/// The imported owner's static root-call origin
/// is compared with the FSL-issued site from that same locked library.
#[trace("FR-021-AC-17", "TC-031")]
#[test]
fn tc_031_imported_static_origin_matches_the_fsl_checked_call_site() {
    let (library, generated) = imported_corpus();
    let imported_claim = generated
        .claim_map
        .items
        .iter()
        .find_map(|claim| match &claim.result {
            ClaimDisposition::Generated(item) if item.function == "imported" => Some(item),
            _ => None,
        })
        .expect("imported exact claim");
    assert_eq!(
        imported_claim.function_node_id,
        function_id(&library, "imported")
    );
    let static_origin = &generated
        .location_map
        .iter()
        .find(|entry| entry.function == "imported")
        .expect("imported location record")
        .location
        .origin;
    let dependencies = DependencyInput::new([SuppliedLibrary {
        identity: "test/function-library".to_owned(),
        source: library_identity(),
        path: "function-library.native".to_owned(),
        bytes: LIBRARY_SOURCE.as_bytes().to_vec(),
    }])
    .expect("one genuine FSL library dependency");
    let acquired = acquire_checked_closure(
        CompileUnit {
            source: importer_identity(),
            package_name: "function-importer".to_owned(),
            path: "function-importer.native",
            bytes: IMPORTER_SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &dependencies,
        StageLimits::default(),
        ReplayLimits::default(),
    )
    .expect("FSL acquires importer and locked library");
    let handle = acquired.handle();
    let owner = LibraryName::new(library.name().to_owned()).expect("library owner");
    let (bounds, storage) = request_owners();
    let wire = checked_function_key(
        &library,
        &function_id(&library, "imported"),
        &bounds,
        &storage,
    )
    .expect("imported function wire id");
    let selection = handle
        .lookup_callable(&owner, &wire, &bounds, &storage)
        .expect("FSL selects imported caller");
    let site = filament_contract_codegen::selected_nested_call_site(
        &library,
        &body_id(&library, "imported"),
        &acquired,
        &selection,
        &bounds,
        &storage,
    )
    .expect("FSL issues the imported owner's call site");
    assert_eq!(site.owner_package_name(), &owner);
    let (
        filament_contract_codegen::RecordedOrigin::Body {
            function: static_name,
            index: static_index,
        },
        filament_semantic_value::location::ExpressionOwner::Body {
            function: fsl_name,
            index: fsl_index,
        },
    ) = (static_origin, &site.location().origin)
    else {
        panic!("different imported call origin kinds");
    };
    assert_eq!(static_name, fsl_name);
    assert_eq!(static_index, fsl_index);
}

#[trace("FR-021-AC-2", "FR-021-AC-32", "FR-021-AC-35", "TC-031")]
#[test]
fn tc_031_generated_function_crate_matches_independent_fr485_session() {
    let (_, generated) = genuine_corpus();
    let aliases = generated
        .claim_map
        .items
        .iter()
        .map(|claim| match &claim.result {
            ClaimDisposition::Generated(item) => (
                item.oracle_symbol.clone(),
                format!("oracle_{}", item.function),
            ),
            other => panic!("genuine item refused: {other:?}"),
        })
        .collect::<Vec<_>>();
    let names = super::exact_scalar_agreement::names_file(
        filament_contract_codegen::EXACT_FUNCTION_CRATE_NAME,
        &aliases,
        &format!("pub const SOURCE: &str = {SOURCE:?};\n"),
    );
    let artifacts = generated
        .artifacts
        .iter()
        .map(|artifact| (artifact.path.clone(), artifact.contents.clone()))
        .collect::<Vec<_>>();
    super::exact_scalar_agreement::run_agreement_cases(
        "exact-function-fr485-parity",
        artifacts
            .iter()
            .map(|(path, contents)| (path.as_str(), contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/exact_function_support/agreement_cases.rs",
    );
}

/// The generated body is owned
/// by the locked library and selected from a separately admitted importer.
#[trace("FR-021-AC-35", "FR-021-AC-36", "TC-031")]
#[test]
fn tc_031_generated_imported_owner_matches_independent_fr485_session() {
    const IMPORTED_CRATE: &str = "filament-exact-function-imported-oracles";
    let (_library, generated) = imported_corpus();
    let [claim] = generated.claim_map.items.as_slice() else {
        panic!("one imported claim");
    };
    let ClaimDisposition::Generated(claim) = &claim.result else {
        panic!("FSL library call was not generated: {claim:?}");
    };
    let names = super::exact_scalar_agreement::names_file(
        IMPORTED_CRATE,
        &[(claim.oracle_symbol.clone(), "oracle_imported".to_owned())],
        &format!(
            "pub const LIBRARY_SOURCE: &str = {LIBRARY_SOURCE:?};\n\
             pub const IMPORTER_SOURCE: &str = {IMPORTER_SOURCE:?};\n"
        ),
    );
    let artifacts = generated
        .artifacts
        .iter()
        .map(|artifact| {
            let contents = if artifact.path == "Cargo.toml" {
                artifact.contents.replacen(
                    &format!(
                        "name = {:?}",
                        filament_contract_codegen::EXACT_FUNCTION_CRATE_NAME
                    ),
                    &format!("name = {IMPORTED_CRATE:?}"),
                    1,
                )
            } else {
                artifact.contents.clone()
            };
            (artifact.path.clone(), contents)
        })
        .collect::<Vec<_>>();
    super::exact_scalar_agreement::run_agreement_cases(
        "exact-function-imported-fr485-parity",
        artifacts
            .iter()
            .map(|(path, contents)| (path.as_str(), contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/exact_function_support/imported_cases.rs",
    );
}

#[trace("TC-031", "FR-021-AC-17")]
#[test]
fn omitted_earlier_function_does_not_renumber_the_checked_origin() {
    let package = admitted_source();
    let declaration = declared_source_body(
        &package,
        "eq",
        type_id(&package, "boolean"),
        ExactFunctionBody::CompositeEquality {
            operator: EqualityOperatorKind::Equal,
        },
    );
    let generated = generated_for_source_body(&package, &[declaration], "probe_eq", "eq");
    let ClaimDisposition::Generated(claim) = &generated.claim_map.items[0].result else {
        panic!("the selected equality body must generate")
    };
    assert!(matches!(&claim.function_origin,
        filament_contract_codegen::RecordedOrigin::Body { function, index: 1 } if function == "eq"));
    assert_eq!(generated.location_map.len(), 1);
    assert_eq!(
        generated.location_map[0].location.origin,
        claim.function_origin
    );
}

#[trace("TC-031", "FR-021-AC-1")]
#[test]
fn operand_type_refusal_retains_the_original_v2_frame() {
    let package = admitted_source();
    let call = item(&package, "probe_add", "add");
    let argument = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == call.argument_node_ids[0])
        .expect("original add argument");
    let bounded = argument.semantic_type.clone();
    assert!(package
        .resolved_graph()
        .nodes
        .iter()
        .any(|node| node.node_id == bounded
            && node.node_tag.as_ref() == "bounded_domain"
            && node.semantic_form.as_ref() == "integer_range"));
    let mut declaration = declared_source_body(
        &package,
        "add",
        type_id(&package, "integer"),
        ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
    );
    declaration.parameters[0].type_node_id = bounded.clone();
    let call = item(&package, "probe_add", "add");
    let mut roots = vec![declaration.node_id.clone(), call.call_node_id.clone()];
    roots.sort();
    let lowered = package::admitted_function_contract(&package, &roots);
    let represented = lowered
        .wire()
        .semantic_graph
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "bounded_domain")
        .expect("lowering retains the bounded domain");
    assert_ne!(
        represented.node_id, bounded,
        "regression requires distinct owning graph frames"
    );
    let generated = generated_for_source_items(&package, &[declaration], &[call]);
    assert_eq!(generated.claim_map.items.len(), 1);
    assert!(generated.location_map.is_empty());
    let source = generated
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .expect("the shared crate scaffold is present");
    assert!(
        !source.contents.contains("pub fn oracle_"),
        "a refused item emits no concrete oracle"
    );
    assert!(
        matches!(&generated.claim_map.items[0].result,
        ClaimDisposition::Refused { refusal: filament_contract_codegen::ExactFunctionRefusal::UnsupportedOperandType { type_node_id } }
        if type_node_id == &bounded),
        "original-frame refusal: {:?}",
        generated.claim_map.items[0].result
    );
}

/// Real owner declarations and body mutations run together in one emitted crate.
#[trace(
    "TC-057",
    "FR-042-AC-2",
    "FR-042-AC-3",
    "FR-021-AC-38",
    "FR-021-AC-39",
    "FR-021-AC-40"
)]
#[test]
fn tc_057_generated_checked_invariant_guards_use_checked_owner_inputs() {
    const SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "tuple Pair(Boolean, Integer);\n",
        "union Choice { Empty, Some(Pair) }\n",
        "record Holder { pair: Pair; shape: Choice; flag: Boolean?; }\n",
        "function eq using v(x: Holder, y: Holder): Boolean pure { x = y }\n",
        "function bool_eq using v(x: Boolean, y: Boolean): Boolean pure { x = y }\n",
        "function add using v(x: Integer, y: Integer): Integer pure { x + y }\n",
        "function probe_eq using v(x: Holder, y: Holder): Boolean pure { eq(x, y) }\n",
        "function probe_bool using v(x: Boolean, y: Boolean): Boolean pure { bool_eq(x, y) }\n",
        "function probe_add using v(x: Integer, y: Integer): Integer pure { add(x, y) }\n",
    );
    let package = admitted_source_text(SOURCE);
    let holder = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "composite_type"
                && node
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.qualified_name == [Box::<str>::from("Holder")])
        })
        .expect("checked Holder declaration")
        .node_id
        .clone();
    let boolean = type_id(&package, "boolean");
    let mut declarations = [("eq", holder), ("bool_eq", boolean.clone())]
        .map(|(name, operand)| {
            let mut declaration = declared_source_body(
                &package,
                name,
                boolean.clone(),
                ExactFunctionBody::CompositeEquality {
                    operator: EqualityOperatorKind::Equal,
                },
            );
            for parameter in &mut declaration.parameters {
                parameter.type_node_id = operand.clone();
            }
            declaration
        })
        .to_vec();
    declarations.push(declared_source_body(
        &package,
        "add",
        type_id(&package, "integer"),
        ExactFunctionBody::Scalar {
            operator: IntegerOperator::Add,
        },
    ));
    let generated = generated_for_source_items(
        &package,
        &declarations,
        &[
            item(&package, "probe_eq", "eq"),
            item(&package, "probe_bool", "bool_eq"),
            item(&package, "probe_add", "add"),
        ],
    );
    let boolean_body_symbol = generated
        .claim_map
        .items
        .iter()
        .find_map(|claim| match &claim.result {
            ClaimDisposition::Generated(item) if item.function == "bool_eq" => item
                .oracle_symbol
                .strip_prefix("oracle_")
                .map(str::to_owned),
            _ => None,
        })
        .expect("emitted Boolean body identity");
    let aliases = generated
        .claim_map
        .items
        .iter()
        .map(|claim| {
            let ClaimDisposition::Generated(item) = &claim.result else {
                panic!("checked nominal equality renders: {:?}", claim.result);
            };
            format!(
                "pub use {} as oracle_{};\n",
                item.oracle_symbol, item.function
            )
        })
        .collect::<String>();
    let mut artifacts = generated
        .artifacts
        .iter()
        .map(|artifact| {
            let contents = artifact.contents.clone();
            (artifact.path.clone(), contents)
        })
        .collect::<Vec<_>>();
    let source = artifacts
        .iter()
        .find(|(path, _)| path == "src/lib.rs")
        .expect("generated library")
        .1
        .clone();
    // Shipped guards, present in the unmutated source: the checker-issued
    // result type, the membership call, and the stop arm that keeps resource
    // failures out of the declaration-rejection cause.
    let shipped_result = "let result = selection.signature().result()\n            .checked_copy(&resources.bounds, &resources.storage)";
    let membership = "environment.admits(&self.result, value, exec.bounds(), exec.builder())";
    let assembly_inputs =
        "declarations, [], resources.environment_limits, &resources.bounds, &resources.storage)";
    let stop_arm = "Err(sv::declaration::EnvironmentError::Stopped(stop)) => {\n                let stop = eval::settle(stop.clone())?;";
    for shipped in [shipped_result, membership, assembly_inputs, stop_arm] {
        assert_eq!(source.matches(shipped).count(), 1, "{shipped}");
    }
    let support_module = "pub mod application_support;";
    assert_eq!(source.matches(support_module).count(), 1);
    // The cases build against fsl-eval's route context.
    let manifest = &mut artifacts
        .iter_mut()
        .find(|(path, _)| path == "Cargo.toml")
        .expect("generated manifest")
        .1;
    assert_eq!(manifest.matches("[dependencies]\n").count(), 1);
    *manifest = manifest.replacen(
        "[dependencies]\n",
        &format!(
            "[dependencies]\nfsl-eval = {{ {} }}\n",
            filament_contract_codegen::FSL_REPLAY_DEPENDENCY_SOURCE
        ),
        1,
    );
    let complete = "Outcome::Completed(value) => Outcome::Completed(Value::Boolean(value))";
    assert!(
        source.contains(complete),
        "mutations change only real completed-body values"
    );
    for (label, replacement) in [
        ("healthy", None),
        (
            "wrong",
            Some(
                "Outcome::Completed(value) => { let _ = value; Outcome::Completed(Value::Integer(exact::Integer::from(7_i64))) }",
            ),
        ),
        (
            "undefined",
            Some(
                "Outcome::Completed(value) => { let _ = value; Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Undefined(exact::Undefined::DivisionByZero))) }",
            ),
        ),
        (
            "refused",
            Some(
                "Outcome::Completed(value) => { let _ = value; Outcome::Stopped(exact::Stop::Semantic(exact::SemanticStop::Refused(Refusal::CheckedInvariant { cause: exact::CheckedInvariantCause::GeneratedDescriptorReconstructionFailed }))) }",
            ),
        ),
        ("duplicate", None),
        ("constructor_storage", None),
        ("constructor_cancel", None),
        ("membership_no_storage", None),
    ] {
        let mut contents = replacement.map_or_else(
            || source.clone(),
            |replacement| source.replace(complete, replacement),
        );
        if label == "duplicate" {
            let assembly = "        let environment = TypeEnvironment::bounded(";
            assert_eq!(contents.matches(assembly).count(), 1);
            contents = contents.replacen(assembly, &format!("        if let Some(declaration) = declarations.first() {{ let copied = declaration.checked_copy(&resources.bounds, &resources.storage).map_err(CheckedFunctionError::Stopped)?; declarations.push(copied); }}\n{assembly}"), 1);
        }
        // Only the test copy changes which storage owner or cancellation
        // handle one shipped call receives. The constructor, the membership
        // walk and the emitted cause guards stay unchanged.
        if label == "constructor_storage" {
            contents = contents.replace(assembly_inputs, "declarations, [], resources.environment_limits, &resources.bounds, &exact::StorageBudget::new(exact::StorageClass::Workspace, 0))");
        }
        if label == "constructor_cancel" {
            contents = contents.replace(assembly_inputs, "declarations, [], resources.environment_limits, &{ let cancel = exact::Cancel::new(); cancel.cancel(exact::CancelCause::Requested); exact::Bounds::new(*resources.bounds.limits(), cancel) }, &resources.storage)");
        }
        if label == "membership_no_storage" {
            contents = contents.replace(membership, "environment.admits(&self.result, value, exec.bounds(), &exact::StorageBudget::new(exact::StorageClass::Builder, 0))");
        }
        // Every copy shares the library's unmutated support module.
        contents = contents.replace(
            support_module,
            "use filament_exact_function_oracles::application_support;",
        );
        contents.push_str(&format!(r#"
pub(super) fn invoke_native_body(
    declaring_package: &CheckedPackageV2,
    acquired: &fsl_replay::CheckedClosureCompilation,
    selection: &fsl_replay::CallableSelection,
    resources: &CheckedFunctionResources,
    arguments: Vec<Value>, live_context: &mut eval::LiveContext, exec: &mut eval::Exec<'_>,
) -> Result<Transition, eval::BodyFailure> {{
    let prepared = PreparedFunction::new(declaring_package, acquired, selection, resources,
        sv::location::ExpressionLocation::root(sv::location::ExpressionOwner::Expression)).expect("same checked owner");
    let factory = body_{boolean_body_symbol}::Factory(std::sync::Arc::new(prepared));
    factory.begin().resume(Resume::Start(arguments), live_context, exec)
}}
"#));
        contents.push_str(&aliases);
        contents.push_str(include_str!(
            "../exact_function_support/invariant_inspection.rs"
        ));
        artifacts.push((format!("{label}.rs"), contents));
    }
    let constants = format!("pub const SOURCE: &str = {SOURCE:?};\n");
    super::exact_scalar_agreement::run_agreement_cases(
        "exact-function-checked-invariants",
        artifacts.iter().map(|(p, c)| (p.as_str(), c.as_str())),
        &[("fixture.rs", constants.as_str())],
        "tests/exact_function_support/invariant_cases.rs",
    );
}
