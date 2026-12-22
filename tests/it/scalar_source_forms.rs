// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Genuine producer forms at the strict-reader and native scalar seams.

use filament_contract_codegen::{
    ClaimDisposition, ExactScalarOracles, OperationProvenance, derive_exact_scalar_items,
    generate_exact_scalar_oracles,
};
use filament_contract_model::{
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    CheckedTerm,
};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_replay::{
    CompileRequest, CompileUnit, DependencyInput, ReplayLimits, SourceIdentity, StageLimits,
    compile_package,
};
use ix_trace_rs::trace;

fn scalar_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            filament_exact::ValueLimits::default(),
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

pub(crate) fn emitted(declarations: &str) -> Vec<u8> {
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n{declarations}\n"
    );
    let (bounds, storage) = scalar_owners();
    let exec = Exec::route_root(&bounds, StorageOwner::new(storage, "storage.builder_bytes"));
    let emitted = compile_package(
        CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("test", "scalar-source-forms.native"),
                package_name: "scalar-source-forms".to_owned(),
                path: "scalar-source-forms.native",
                bytes: source.as_bytes(),
            },
            &crate::empty_model_packages(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("public FSL facade emits the authored source");
    emitted.package().bytes().to_vec()
}

pub(crate) fn compiled(declarations: &str) -> CheckedPackageV2 {
    admit(&emitted(declarations))
}

pub(crate) fn admit(bytes: &[u8]) -> CheckedPackageV2 {
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), &evidence) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("strict IR reader must admit unchanged genuine FSL bytes: {other:?}"),
    }
}

fn bound_member<'a>(term: &'a CheckedTerm, expected: &str) -> &'a CheckedTerm {
    let CheckedTerm::Aggregate { members, .. } = term else {
        panic!("owner-admitted bound aggregate");
    };
    members
        .iter()
        .find_map(|member| match member {
            CheckedTerm::Binding { name, value, .. } if name.as_ref() == expected => {
                Some(value.as_ref())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("owner-admitted {expected} member"))
}

pub(crate) fn generated(
    package: &CheckedPackageV2,
    identity: &str,
) -> (ExactScalarOracles, String) {
    let nodes = package.resolved_graph().nodes.iter().filter(|node| matches!(&node.body, CheckedTerm::Application { operation, .. } if operation.identity() == Some(identity))).collect::<Vec<_>>();
    let [node] = nodes.as_slice() else {
        panic!("one genuine {identity} application: {nodes:?}");
    };
    if identity == "filament.op.quantity.convert" {
        let CheckedTerm::Application { arguments, .. } = &node.body else {
            panic!("conversion application");
        };
        let Some(CheckedTerm::Reference { target }) = arguments.first() else {
            panic!("quantity source is an owner-emitted reference");
        };
        let source = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &node.node_id == target)
            .unwrap();
        let source_type = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == source.semantic_type)
            .unwrap();
        assert_eq!(
            source_type.semantic_form.as_ref(),
            "carried_quantity",
            "U01 reaches the carried-source admission branch"
        );
        let CheckedTerm::Reference { target: unit } = bound_member(&source_type.body, "unit")
        else {
            panic!("source retains its unit reference");
        };
        let unit = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &node.node_id == unit)
            .unwrap();
        assert_eq!(unit.semantic_form.as_ref(), "unit");
        assert_eq!(
            unit.declaration
                .as_ref()
                .unwrap()
                .qualified_name
                .last()
                .map(AsRef::as_ref),
            Some("cm")
        );
        assert!(
            matches!(bound_member(&source_type.body, "rounding"), CheckedTerm::Literal { value_kind: filament_contract_model::LiteralKind::Text, value, .. } if value.as_str() == Some("exact"))
        );
        let CheckedTerm::Reference { target: carrier } = bound_member(&source_type.body, "carrier")
        else {
            panic!("source retains its carrier reference");
        };
        let carrier = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &node.node_id == carrier)
            .unwrap();
        assert_eq!(carrier.semantic_form.as_ref(), "integer_range");
        for (name, expected) in [("min", "0"), ("max", "1000")] {
            assert!(
                matches!(bound_member(&carrier.body, name), CheckedTerm::Literal { value_kind: filament_contract_model::LiteralKind::Integer, value, .. } if value.as_str() == Some(expected)),
                "genuine source carrier {name} matches the owner-admitted native input"
            );
        }
    }
    let (bounds, storage) = scalar_owners();
    let items = derive_exact_scalar_items(
        package,
        std::slice::from_ref(&node.node_id),
        &bounds,
        &storage,
    )
    .expect("derive source operation")
    .into_iter()
    .collect::<Result<Vec<_>, _>>()
    .expect("derive genuine source operation");
    let oracles = generate_exact_scalar_oracles(package, &items, &bounds, &storage)
        .expect("generate genuine source operation");
    let [claim] = oracles.claim_map.items.as_slice() else {
        panic!("one selected source claim");
    };
    let ClaimDisposition::Generated(generated) = &claim.result else {
        panic!("genuine source form must generate: {:?}", claim.result);
    };
    assert_eq!(claim.operation.provenance, OperationProvenance::IrConfirmed);
    assert_eq!(claim.operation.identity, identity);
    assert_eq!(generated.node_id, node.node_id);
    let symbol = generated.symbol.clone();
    (oracles, symbol)
}

#[trace("TC-024", "FR-014-AC-67", "FR-014-AC-69")]
#[test]
fn genuine_ieee_equality_and_intrinsics_generate() {
    let mut native = String::new();
    let mut calls = String::new();
    let mut manifest = String::new();
    let mut ordinal = 0;
    for (expression, identity) in [
        ("a = b", "numeric_equal"),
        ("filament::value::ieee::numericEqual(a, b)", "numeric_equal"),
        ("filament::value::ieee::totalOrder(a, b)", "total_order"),
        ("filament::value::ieee::bitIdentical(a, b)", "bit_identical"),
    ] {
        for width in ["Float32", "Float64"] {
            let package = compiled(&format!(
                "function subject using v(a: {width}[nearest-even], b: {width}[nearest-even]): Boolean pure {{ {expression} }}"
            ));
            let identity = format!("filament.op.ieee.{identity}");
            let (oracles, symbol) = generated(&package, &identity);
            manifest = oracles
                .artifacts
                .iter()
                .find(|artifact| artifact.path == "Cargo.toml")
                .unwrap()
                .contents
                .clone();
            let claim = match &oracles.claim_map.items[0].result {
                ClaimDisposition::Generated(claim) => claim,
                other => panic!("generated claim: {other:?}"),
            };
            assert_eq!(claim.semantic_form, "call");
            native.push_str(&format!(
                "mod case_{ordinal} {{ {} }}\n",
                claim.oracle_source
            ));
            let comparison = match identity.as_str() {
                "filament.op.ieee.numeric_equal" => "NumericEqual",
                "filament.op.ieee.total_order" => "TotalOrder",
                "filament.op.ieee.bit_identical" => "BitIdentical",
                _ => unreachable!("test cases name only IEEE relations"),
            };
            calls.push_str(&format!("check(|a, b, meter| crate::case_{ordinal}::{symbol}(a, b, meter).map_err(|stop| format!(\"{{stop:?}}\")), rt::IeeeComparison::{comparison}, {});\n", width == "Float32"));
            ordinal += 1;
        }
    }
    native.push_str(&native_ieee_checks(&calls));
    run_native("ieee-source-forms", &manifest, &native, "");
}

#[trace("TC-024", "FR-014-AC-66", "FR-014-AC-69")]
#[test]
fn genuine_carried_quantity_u01_conversion_generates() {
    let package = compiled(
        "dimension Length;\nunit m : Length = rational(1, 1);\nunit cm : Length = rational(1, 100) * m;\nfunction subject using v(a: Quantity<cm, Int[0, 1000]>): Quantity<m> pure { convert<Quantity<m>>(a) }",
    );
    let (oracles, symbol) = generated(&package, "filament.op.quantity.convert");
    let manifest = &oracles
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "Cargo.toml")
        .unwrap()
        .contents;
    let source = &oracles
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .unwrap()
        .contents;
    let native = format!(
        "{source}\n{}",
        native_quantity_checks(
            &format!("crate::{symbol}(operand, &m, &mut generated_meter)"),
            "assert_eq!(actual.magnitude(), &expected); assert_eq!(actual.unit(), &m.id());",
        )
    );
    run_native(
        "quantity-source-forms",
        manifest,
        &native,
        &format!(
            "fsl-replay = {{ {} }}\n",
            filament_contract_codegen::FSL_REPLAY_DEPENDENCY_SOURCE
        ),
    );
}

pub(crate) fn run_native(label: &str, manifest: &str, source: &str, dependencies: &str) {
    use std::{fs, process::Command};
    let scratch = crate::scratch_crate::TemporaryDirectory::new(label);
    fs::create_dir_all(scratch.path.join("src")).unwrap();
    let manifest = crate::scratch_crate::per_label_package(manifest, label);
    let manifest = format!(
        "{manifest}\n[dev-dependencies]\nfilament-exact = {{ {}, features = [\"test-support\"] }}\n{dependencies}",
        filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
    );
    fs::write(scratch.path.join("Cargo.toml"), manifest).unwrap();
    fs::write(scratch.path.join("src/lib.rs"), source).unwrap();
    crate::scratch_crate::resolve_seeded_lock(&scratch.path);
    let _build = crate::scratch_crate::lock_agreement_build();
    let output = Command::new(env!("CARGO"))
        .args(["test", "--locked", "--offline", "--lib"])
        .env("CARGO_TARGET_DIR", crate::scratch_crate::agreement_target())
        .current_dir(&scratch.path)
        .output()
        .expect("compile and execute generated native scalar oracles");
    drop(_build);
    assert!(
        output.status.success(),
        "native scalar execution failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        crate::scratch_crate::tests_ran(&String::from_utf8_lossy(&output.stdout)),
        "the native scalar crate ran no tests"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("test native::values_and_ledgers ... ok"),
        "native value and ledger assertions must actually execute"
    );
}

fn native_ieee_checks(calls: &str) -> String {
    let support = r#"
#[cfg(test)]
mod native {
use filament_exact as rt;
const LIMITS: rt::ScalarLimits = rt::ScalarLimits {
    integer_bits: 4096, decimal_digits: 4096, scale_expansion: 4096,
    text_input_bytes: 4096, text_scalars: 4096, normalized_scalars: 4096,
    unit_edges: 4096, value_occurrences: 4096, work_units: 4096, result_units: 4096, projection_bytes: u64::MAX,
};
fn check(oracle: impl Fn(rt::IeeeValue, rt::IeeeValue, &mut rt::Meter) -> Result<rt::Outcome<bool>, String>, comparison: rt::IeeeComparison, narrow: bool) {
    let bits = if narrow {
        [0, 0x80000000, 0x3f800000, 0x40000000, 0x7f800000, 0xff800000, 0x7fc00001, 0x7fc00002]
    } else {
        [0, 0x8000000000000000, 0x3ff0000000000000, 0x4000000000000000, 0x7ff0000000000000, 0xfff0000000000000, 0x7ff8000000000001, 0x7ff8000000000002]
    };
    let value = |bits| if narrow { rt::IeeeValue::binary32(u32::try_from(bits).unwrap()) } else { rt::IeeeValue::binary64(bits) };
    for (a, b, equal, ordered, identical) in [
        (0, 1, true, false, false), (1, 0, true, true, false),
        (2, 2, true, true, true), (2, 3, false, true, false),
        (3, 2, false, false, false), (4, 4, true, true, true),
        (5, 4, false, true, false), (6, 6, false, true, true),
        (6, 7, false, true, false), (7, 6, false, false, false),
    ] {
        let expected = match comparison { rt::IeeeComparison::NumericEqual => equal, rt::IeeeComparison::TotalOrder => ordered, rt::IeeeComparison::BitIdentical => identical, _ => panic!("unexpected owner comparison") };
        for limits in [LIMITS, rt::ScalarLimits { work_units: 0, ..LIMITS }, rt::ScalarLimits { result_units: 0, projection_bytes: u64::MAX, ..LIMITS }] {
            let mut direct_meter = rt::Meter::new(limits);
            let mut generated_meter = rt::Meter::new(limits);
            let direct = rt::compare_ieee(comparison, value(bits[a]), value(bits[b]), &mut direct_meter).unwrap();
            let actual = oracle(value(bits[a]), value(bits[b]), &mut generated_meter).unwrap();
            assert_eq!(actual, direct);
            assert_eq!(generated_meter.admitted_charges(), direct_meter.admitted_charges());
            for kind in rt::LimitKind::ALL { assert_eq!(generated_meter.consumed(kind), direct_meter.consumed(kind)); }
            if limits == LIMITS {
                assert_eq!(actual, rt::Outcome::Completed(expected), "{comparison:?} ({a}, {b})");
                assert!(!generated_meter.admitted_charges().is_empty());
            } else { assert!(matches!(actual, rt::Outcome::Incomplete(_))); }
        }
    }
    let other_width = if narrow { rt::IeeeValue::binary64(0) } else { rt::IeeeValue::binary32(0) };
    let mut direct_meter = rt::Meter::new(LIMITS);
    let mut generated_meter = rt::Meter::new(LIMITS);
    assert!(rt::compare_ieee(comparison, value(bits[0]), other_width, &mut direct_meter).is_err());
    assert!(oracle(value(bits[0]), other_width, &mut generated_meter).is_err());
    assert_eq!(generated_meter.admitted_charges(), direct_meter.admitted_charges());
    assert!(generated_meter.admitted_charges().is_empty());
    for kind in rt::LimitKind::ALL { assert_eq!(generated_meter.consumed(kind), direct_meter.consumed(kind)); }
}
#[test]
fn values_and_ledgers() {
"#;
    format!("{support}{calls}\n}}\n}}\n")
}

#[trace("TC-024", "FR-014-AC-67", "FR-014-AC-68")]
#[test]
fn ieee_extension_preserves_binary_support_and_refuses_other_shapes() {
    use crate::exact_scalar_generation::package::read_mutated_wire;
    use filament_contract_codegen::{
        ExactScalarItem, ExactScalarOperation, ExactScalarRefusal, ScalarForm,
    };
    use filament_exact::{IeeeComparison, IeeeWidth};
    let bytes = emitted(
        "function subject using v(a: Float64[nearest-even], b: Float64[nearest-even]): Boolean pure { a = b }\nfunction sibling using v(a: Float64[nearest-even], b: Float64[nearest-even]): Boolean pure { filament::value::ieee::totalOrder(a, b) }",
    );
    let original: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for form in ["binary", "unary", "conversion"] {
        let mut wire = original.clone();
        let nodes = wire["semantic_graph"]["nodes"].as_array_mut().unwrap();
        let position = nodes
            .iter()
            .position(|node| {
                node["body"]["operation"]["identity"] == "filament.op.ieee.numeric_equal"
            })
            .unwrap();
        nodes[position]["semantic_form"] = form.into();
        // FR-322 "checked_term_data": an `equality_decisions` row is keyed by the equality application
        // node (named by its document-index path, which carries the operation identity); the
        // reader joins it to the node's form (a float schedule
        // needs the `call` form), so a node given another form no longer carries its row.
        let rows = wire["checked_term_data"]["equality_decisions"]
            .as_array_mut()
            .expect("the emitted package carries equality_decisions");
        let before = rows.len();
        rows.retain(|row| {
            !row["application"]["path"].as_array().is_some_and(|path| {
                path.iter()
                    .any(|segment| segment == "filament.op.ieee.numeric_equal")
            })
        });
        assert_eq!(
            rows.len() + 1,
            before,
            "exactly one equality row for the IEEE application"
        );
        let CheckedPackageV2ReadResult::Admitted(package) = read_mutated_wire(wire) else {
            panic!("IR independently admits expression forms with catalogued call bodies");
        };
        let item = ExactScalarItem {
            node_id: package.resolved_graph().nodes[position].node_id.clone(),
            operation: ExactScalarOperation::IeeeComparison {
                comparison: IeeeComparison::NumericEqual,
                width: IeeeWidth::Binary64,
            },
        };
        let (bounds, storage) = scalar_owners();
        let output = generate_exact_scalar_oracles(&package, &[item], &bounds, &storage).unwrap();
        let [claim] = output.claim_map.items.as_slice() else {
            panic!("one claim");
        };
        if form == "binary" {
            assert!(matches!(claim.result, ClaimDisposition::Generated(_)));
            assert_eq!(claim.operation.provenance, OperationProvenance::IrConfirmed);
        } else {
            assert!(
                matches!(&claim.result, ClaimDisposition::Refused { refusal: ExactScalarRefusal::FormMismatch { expected: "binary", found } } if found == form)
            );
        }
    }
    for mutation in [
        "operator", "arity", "operand", "result", "identity", "law", "mode",
    ] {
        let mut wire = original.clone();
        let nodes = wire["semantic_graph"]["nodes"].as_array_mut().unwrap();
        let boolean = nodes
            .iter()
            .find(|node| node["node_tag"] == "scalar_type" && node["semantic_form"] == "boolean")
            .unwrap()["node_id"]
            .clone();
        let float = nodes
            .iter()
            .find(|node| node["node_tag"] == "scalar_type" && node["semantic_form"] == "float64")
            .unwrap()["node_id"]
            .clone();
        let position = nodes
            .iter()
            .position(|node| {
                node["body"]["operation"]["identity"] == "filament.op.ieee.numeric_equal"
            })
            .unwrap();
        let node = &mut nodes[position];
        match mutation {
            "operator" => node["body"]["operator"] = "binary".into(),
            "arity" => {
                node["body"]["arguments"].as_array_mut().unwrap().pop();
            }
            "operand" => {
                node["body"]["arguments"][0] = serde_json::json!({"term": "literal", "type_id": boolean, "value_kind": "boolean", "value": "true"})
            }
            "result" => node["body"]["result_type"] = float,
            "identity" => node["body"]["operation"]["identity"] = "filament.op.integer.eq".into(),
            "law" => node["body"]["operation"]["laws"] = serde_json::json!([]),
            "mode" => {
                node["body"]["operation"]["mode"] =
                    serde_json::json!({"kind": "rounding", "value": "nearest-even"})
            }
            _ => unreachable!("fixed mutation cases"),
        }
        assert!(
            matches!(
                read_mutated_wire(wire),
                CheckedPackageV2ReadResult::Refused(_)
            ),
            "strict reader retains {mutation} refusal"
        );
    }
    let package = admit(&bytes);
    let node = package.resolved_graph().nodes.iter().find(|node| matches!(&node.body, CheckedTerm::Application { operation, .. } if operation.identity() == Some("filament.op.ieee.numeric_equal"))).unwrap();
    let sibling = package.resolved_graph().nodes.iter().find(|node| matches!(&node.body, CheckedTerm::Application { operation, .. } if operation.identity() == Some("filament.op.ieee.total_order"))).unwrap();
    let (bounds, storage) = scalar_owners();
    let good = derive_exact_scalar_items(
        &package,
        std::slice::from_ref(&sibling.node_id),
        &bounds,
        &storage,
    )
    .unwrap()
    .pop()
    .unwrap()
    .unwrap();
    let output = generate_exact_scalar_oracles(
        &package,
        &[
            ExactScalarItem {
                node_id: node.node_id.clone(),
                operation: ExactScalarOperation::IeeeComparison {
                    comparison: IeeeComparison::NumericEqual,
                    width: IeeeWidth::Binary32,
                },
            },
            good,
        ],
        &bounds,
        &storage,
    )
    .unwrap();
    assert!(matches!(
        output
            .claim_map
            .items
            .iter()
            .find(|claim| claim.node_id == node.node_id)
            .unwrap()
            .result,
        ClaimDisposition::Refused {
            refusal: ExactScalarRefusal::OperandTypeMismatch {
                expected: ScalarForm::Float32,
                ..
            }
        }
    ));
    assert!(
        matches!(
            output
                .claim_map
                .items
                .iter()
                .find(|claim| claim.node_id == sibling.node_id)
                .unwrap()
                .result,
            ClaimDisposition::Generated(_)
        ),
        "a refused selected shape leaves its supported sibling generated"
    );
}

fn native_quantity_checks(operation_call: &str, completed_assertions: &str) -> String {
    let support = r#"
#[cfg(test)]
mod native {
use filament_exact as rt;
use filament_semantic_value::quantity as owner;
#[test]
fn values_and_ledgers() {
    let source = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\ndimension Length;\nunit m : Length = rational(1, 1);\nunit cm : Length = rational(1, 100) * m;\nfunction subject using v(a: Quantity<cm, Int[0, 1000]>): Quantity<m> pure { convert<Quantity<m>>(a) }";
    let admitted = fsl_replay::compile_admitted(fsl_replay::CompileRequest::new(fsl_replay::CompileUnit {
        source: fsl_replay::SourceIdentity::new("test", "scalar-source-forms.native"),
        package_name: "scalar-source-forms".to_owned(), path: "scalar-source-forms.native", bytes: source.as_bytes(),
    }, &crate::empty_model_packages(), &fsl_replay::DependencyInput::default(), fsl_replay::StageLimits::default(), fsl_replay::ReplayLimits::default())).unwrap();
    let context = admitted.context();
    let unit = |name: &str| context.units().find(|unit| unit.qualified_name().last().map(|part| part.as_str()) == Some(name)).unwrap();
    let cm = unit("cm");
    let m = owner::IdentifiedUnit::new(unit("m").quantity_unit().clone()).unwrap();
    // The owner represents a carried input by its ValueType together with its Value::Quantity.
    // Admission checks the carrier before the conversion API borrows the unit-resolved view.
    let source_type = rt::ValueType::carried_quantity(rt::CarriedQuantityType::new(
        cm.id(), rt::QuantityCarrier::Integer {
            domain: rt::IntegerInterval::new(rt::Integer::from(0_i64), rt::Integer::from(1000_i64)).unwrap(),
            rounding: rt::RoundingMode::Exact,
        },
    ));
    let input = rt::Value::Quantity(rt::Quantity::new(
        rt::Rational::from_integer(rt::Integer::from(250_i64)), cm.id(),
    ));
    let types = filament_semantic_value::declaration::TypeEnvironment::default();
    assert!(types.admits(&source_type, &input).unwrap(), "owner admits the bounded carried source");
    for invalid in [
        rt::Quantity::new(rt::Rational::from_integer(rt::Integer::from(1001_i64)), cm.id()),
        rt::Quantity::new(rt::Rational::from_integer(rt::Integer::from(250_i64)), m.id()),
        rt::Quantity::new(rt::Rational::new(rt::Integer::from(1_i64), rt::Integer::from(2_i64)).unwrap(), cm.id()),
    ] {
        assert!(!types.admits(&source_type, &rt::Value::Quantity(invalid)).unwrap(), "owner rejects wrong carrier domain, unit and grid");
    }
    let rt::ValueType::CarriedQuantity(carried) = &source_type else { panic!("retained carried source type"); };
    assert_eq!(carried.unit(), &cm.id());
    let rt::QuantityCarrier::Integer { domain, rounding } = carried.carrier() else { panic!("retained integer source carrier"); };
    assert_eq!(domain.lower(), &rt::Integer::from(0_i64));
    assert_eq!(domain.upper(), &rt::Integer::from(1000_i64));
    assert_eq!(*rounding, rt::RoundingMode::Exact);
    let rt::Value::Quantity(quantity) = &input else { panic!("owner's admitted carried quantity representation"); };
    let operand = context.unit_table().resolve(quantity).unwrap();
    assert_eq!(operand.quantity().unit(), carried.unit());
    let limits = rt::ScalarLimits { integer_bits: 4096, decimal_digits: 4096, scale_expansion: 4096, text_input_bytes: 4096, text_scalars: 4096, normalized_scalars: 4096, unit_edges: 4096, value_occurrences: 4096, work_units: 4096, result_units: 4096 };
    for budget in [limits, rt::ScalarLimits { work_units: 0, ..limits }, rt::ScalarLimits { result_units: 0, projection_bytes: u64::MAX, ..limits }] {
        let mut direct_meter = rt::Meter::new(budget);
        let mut generated_meter = rt::Meter::new(budget);
        let direct = owner::convert_quantity(operand, m.unit(), &owner::QuantityTarget::Exact, &mut direct_meter).unwrap();
        let actual = OPERATION_CALL.unwrap();
        match (actual, direct) {
            (rt::Outcome::Completed(actual), rt::Outcome::Completed(direct)) => {
                let expected = rt::Rational::new(rt::Integer::from(5_i64), rt::Integer::from(2_i64)).unwrap();
                ACTUAL_COMPLETED_ASSERTIONS
                assert_eq!(direct.value(), &owner::ConvertedValue::Exact(expected));
                assert_eq!(direct.source(), quantity);
                assert_eq!(direct.unit(), m.unit());
                assert_eq!(budget, limits);
            }
            (rt::Outcome::Incomplete(actual), rt::Outcome::Incomplete(direct)) => { assert_eq!(actual, direct); assert_ne!(budget, limits); }
            other => panic!("generated and owner outcomes must agree: {other:?}"),
        }
        assert_eq!(generated_meter.admitted_charges(), direct_meter.admitted_charges());
        for kind in rt::LimitKind::ALL { assert_eq!(generated_meter.consumed(kind), direct_meter.consumed(kind)); }
    }
}
}
"#;
    support
        .replace("OPERATION_CALL", operation_call)
        .replace("ACTUAL_COMPLETED_ASSERTIONS", completed_assertions)
}

#[trace("TC-024", "FR-014-AC-68")]
#[test]
fn ieee_call_extension_does_not_admit_integer_calls() {
    use crate::exact_scalar_generation::package::read_mutated_wire;
    let bytes =
        emitted("function subject using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure { a = b }");
    let mut wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let changed = wire["semantic_graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|candidate| candidate["body"]["operation"]["identity"] == "filament.op.integer.eq")
        .unwrap();
    changed["semantic_form"] = "call".into();
    assert!(
        matches!(
            read_mutated_wire(wire),
            CheckedPackageV2ReadResult::Refused(_)
        ),
        "integer call forms retain the owner's admission refusal"
    );
}

#[trace("TC-024", "FR-014-AC-68", "FR-014-AC-12", "FR-038-AC-3")]
#[test]
fn same_shape_ieee_descriptor_mismatch_retains_caller_declared_generation() {
    use filament_contract_codegen::{ExactScalarItem, ExactScalarOperation};
    use filament_exact::{IeeeComparison, IeeeWidth};
    let (bounds, storage) = scalar_owners();
    let package = compiled(
        "function subject using v(a: Float64[nearest-even], b: Float64[nearest-even]): Boolean pure { a = b }",
    );
    let node = package.resolved_graph().nodes.iter().find(|node| matches!(&node.body, CheckedTerm::Application { operation, .. } if operation.identity() == Some("filament.op.ieee.numeric_equal"))).unwrap();
    let output = generate_exact_scalar_oracles(
        &package,
        &[ExactScalarItem {
            node_id: node.node_id.clone(),
            operation: ExactScalarOperation::IeeeComparison {
                comparison: IeeeComparison::BitIdentical,
                width: IeeeWidth::Binary64,
            },
        }],
        &bounds,
        &storage,
    )
    .unwrap();
    let [claim] = output.claim_map.items.as_slice() else {
        panic!("one descriptor mismatch");
    };
    assert!(
        matches!(claim.result, ClaimDisposition::Generated(_)),
        "existing same-shape mismatch generation remains permitted"
    );
    assert!(
        matches!(
            claim.operation.provenance,
            OperationProvenance::CallerDeclared { .. }
        ),
        "a descriptor mismatch cannot gain confirmed provenance"
    );
    assert_eq!(
        claim.operation.identity,
        "ieee.bit_identical width=binary64"
    );
}

/// Component evidence only: compile and execute the actual quantity harness with the owner
/// operation. This neither generates a CG oracle nor qualifies the reader-blocked source path.
#[trace("TC-024")]
#[test]
fn carried_input_native_harness_component_executes_owner_admission_and_conversion() {
    let manifest = format!(
        "[package]\nname = \"carried-input-harness-component\"\nversion = \"0.0.0\"\nedition = \"2021\"\n[dependencies]\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n[workspace]\n",
        filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
        filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
    );
    let native = native_quantity_checks(
        "owner::convert_quantity(operand, m.unit(), &owner::QuantityTarget::Exact, &mut generated_meter)",
        "assert_eq!(actual, direct);",
    );
    run_native(
        "carried-input-harness-component",
        &manifest,
        &native,
        &format!(
            "fsl-replay = {{ {} }}\n",
            filament_contract_codegen::FSL_REPLAY_DEPENDENCY_SOURCE
        ),
    );
}
