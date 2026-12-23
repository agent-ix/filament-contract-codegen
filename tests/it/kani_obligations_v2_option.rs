//! FR-054: `filament.op.option.present` and `filament.op.option.value` in a V2 clause harness.
//!
//! Each fixture is a clause compiled from FSL source through `Twin`, over an operation parameter
//! `amount` typed by an option type (an `Option<Int[0, 1000]>`, a record `Pair` of `n` and `flag`,
//! or a tuple of those leaves). The default lane measures the generated source, the draw
//! domain by host enumeration and the typed refusals; the `kani` lane (`#[ignore]`) runs the
//! installed controls through CG's two-phase runner, one at a time.

#![allow(clippy::result_large_err)]

use super::decode_v2_clause_falsification_with_test_owners as decode_v2_clause_falsification;
use filament_contract_codegen::{
    generate_v2_clause_native_oracle as generate_v2_clause_native_oracle_owned,
    negotiate_kani_native_obligations, KaniObligationOutcome, KaniObligationRequest,
    KaniRunOutcome, KaniV2ClauseObligationHarness, ObligationDisposition, ObligationItem,
    OptionNotLoweredReason, UnsupportedObligation,
};
use fsl_eval::context::{EvalContext, StorageSettings};
use ix_trace_rs::trace;

use super::kani_obligations_state_frame::{capture_recipe, native_twin::Twin};
use super::kani_obligations_v2_clause_controls::{
    append_inside_module, assert_two_phase_structure, host_source, remove_appended, run_installed,
    ScratchCrate, RESULT_CHECK,
};
use super::kani_obligations_v2_control::{negotiate_package_with_link, negotiate_twin};
use filament_contract_codegen::core::ir::clause::{option_payload, ClauseGraphView};
use filament_contract_model::CheckedNodeId;

const GUARDED: &str = "result = (present(amount) implies value(amount) <= 1000)";
const PRESENT: &str = "result = present(amount)";
/// The clause whose oracle reads the negation of the presence draw: the equivalent package of the
/// FR-054-AC-3 oracle mutant, because the runner refuses a hand-edited generated oracle.
const NOT_PRESENT: &str = "result = (not present(amount))";

const GUARDED_SUBJECT: &str = "!present || value <= 1000";
const BELOW_SUBJECT: &str = "!present || value < 1000";
const AND_SUBJECT: &str = "present && value <= 1000";

fn evaluation_context(bounds: &filament_exact::Bounds) -> EvalContext<'_> {
    EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    )
}

fn generate_v2_clause_native_oracle(
    package: &filament_contract_model::CheckedPackageV2,
    node: &CheckedNodeId,
) -> Result<
    filament_contract_codegen::oracle::clause::V2ClauseOracle,
    filament_contract_codegen::oracle::clause::V2ClauseError,
> {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    generate_v2_clause_native_oracle_owned(package, node, &bounds, &storage)
}

fn option_twin(condition: &str) -> Twin {
    Twin::with_bounded_amount_implication_condition(condition).with_option_amount()
}

fn linked_option_twin(condition: &str) -> Twin {
    let expression = condition
        .strip_prefix("result = ")
        .expect("Boolean result fixture");
    option_twin(&format!("result = ({expression} and self.balance >= 0)"))
}

fn option_link(twin: &Twin, method: &str) -> filament_contract_codegen::OwnedRuleFunctionLink {
    rule_link(twin, method, "amount to \"amount\"")
}

fn rule_link(
    twin: &Twin,
    method: &str,
    parameters: &str,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let parameters = if parameters.contains("amount to \"amount\"")
        && !parameters.contains("amount to \"amount\" means")
        && twin.amount_needs_view()
    {
        parameters.replace(
            "amount to \"amount\"",
            &format!(
                "amount to \"amount\" means {}",
                twin.amount_parameter_view()
            ),
        )
    } else {
        parameters.to_owned()
    };
    capture_recipe::bound_link::link_for(
        twin,
        "BalanceNeverDrops",
        &r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"BALANCE_VIEW; audit to "audit"AUDIT_VIEW; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::METHOD" receiver "self" (PARAMETERS);
}
"#
        .replace("METHOD", method)
        .replace("PARAMETERS", &parameters)
        .replace("BALANCE_VIEW", &twin.integer_field_view("balance"))
        .replace("AUDIT_VIEW", &twin.integer_field_view("audit")),
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    )
}

fn composite_twin(condition: &str) -> Twin {
    Twin::with_bounded_amount_implication_condition(condition).with_record_option_amount()
}

fn tuple_twin(condition: &str) -> Twin {
    Twin::with_bounded_amount_implication_condition(condition).with_tuple_option_amount()
}

fn boolean_tuple_twin(condition: &str) -> Twin {
    Twin::with_bounded_amount_implication_condition(condition).with_boolean_tuple_option_amount()
}

fn plain_boolean_tuple_twin(condition: &str) -> Twin {
    Twin::with_bounded_amount_implication_condition(condition).with_boolean_tuple_amount()
}

fn plain_tuple_parameter_twin(swapped: bool) -> Twin {
    let positions = if swapped {
        "amount[1] implies amount[0]"
    } else {
        "amount[0] implies amount[1]"
    };
    plain_boolean_tuple_twin(&format!(
        "result = (({positions}) and self.balance >= pre(self.balance))"
    ))
}

fn selected_option_tuple(package: &filament_contract_model::CheckedPackageV2) -> CheckedNodeId {
    let view = ClauseGraphView::new(package);
    package
        .resolved_graph()
        .nodes
        .iter()
        .find_map(|node| {
            let parameter = package.parameter_declaration(&node.node_id).ok()?;
            (parameter.name.as_ref() == "amount")
                .then(|| option_payload(&view, &node.semantic_type).cloned())?
        })
        .expect("the checked amount parameter has a nominal Option tuple payload")
}

fn foreign_model_tuple(
    package: &filament_contract_model::CheckedPackageV2,
    selected: &CheckedNodeId,
) -> CheckedNodeId {
    package
        .resolved_graph()
        .nodes
        .iter()
        .zip(package.node_kinds())
        .find(|(node, kind)| {
            **kind
                == filament_contract_model::CheckedNodeKind::Model(
                    filament_contract_model::ModelForm::TupleValueType,
                )
                && &node.node_id != selected
        })
        .map(|(node, _)| node.node_id.clone())
        .expect("the checked package holds a distinct tuple declaration")
}

fn harness_of(twin: &Twin) -> KaniV2ClauseObligationHarness {
    linked_harness(twin, "check_option")
}

pub(super) fn linked_harness(twin: &Twin, method: &str) -> KaniV2ClauseObligationHarness {
    linked_harness_with_parameters(twin, method, "amount to \"amount\"")
}

pub(super) fn linked_harness_with_parameters(
    twin: &Twin,
    method: &str,
    parameters: &str,
) -> KaniV2ClauseObligationHarness {
    try_linked_harness_with_parameters(twin, method, parameters).expect("linked clause")
}

pub(super) fn try_linked_harness_with_parameters(
    twin: &Twin,
    method: &str,
    parameters: &str,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = rule_link(twin, method, parameters);
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: Some(link.as_link()),
        dependencies: None,
    };
    let result = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        records,
        ..
    } = result
    else {
        panic!("linked request rejected: {:?}", result.records());
    };
    let records_debug = format!("{records:?}");
    if records.len() == 1 {
        let mut records = records.into_iter();
        if let Some(record) = records.next() {
            if let ObligationDisposition::Unsupported { reason } = record.disposition {
                return Err(reason);
            }
        }
    }
    assert_eq!(v2_clause_harnesses.len(), 1, "{records_debug}");
    Ok(v2_clause_harnesses.remove(0))
}

/// Keep direct generated-oracle option controls. The product Kani harness is native now, but
/// AC-5/6/22 still require executable stop/short-circuit evidence from the checked oracle.
fn direct_oracle_source(twin: &Twin) -> String {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let oracle = generate_v2_clause_native_oracle(&package, &clause)
        .expect("the selected native oracle generates");
    oracle.source
}

fn scalar_subject(body: &str) -> String {
    format!(
        "\nextern crate self as filament_user_crate;\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn check_option(&mut self, amount: Option<i64>) -> bool {{ let present = amount.is_some(); let value = amount.unwrap_or_default(); {body} }} }}\n"
    )
}

fn tuple_subject(bound: &str) -> String {
    format!(
        "\nextern crate self as filament_user_crate;\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn check_tuple_option(&mut self, amount: Option<(i64, bool)>) -> bool {{ amount.map_or(true, |(n, flag)| n {bound} 1000 && flag) }} }}\n"
    )
}

fn boolean_tuple_subject(swap_positions: bool) -> String {
    let body = if swap_positions {
        "!second || first"
    } else {
        "!first || second"
    };
    format!(
        "\nextern crate self as filament_user_crate;\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn check_boolean_tuple_option(&mut self, amount: Option<(bool, bool)>) -> bool {{ amount.map_or(true, |(first, second)| {body}) }} }}\n"
    )
}

fn plain_boolean_tuple_subject(swap_positions: bool) -> String {
    let body = if swap_positions {
        "!second || first"
    } else {
        "!first || second"
    };
    format!(
        "\nextern crate self as filament_user_crate;\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn check_boolean_tuple(&mut self, amount: (bool, bool)) -> bool {{ let (first, second) = amount; {body} }} }}\n"
    )
}

fn linked_plain_boolean_tuple_subject(swap_positions: bool) -> String {
    let body = if swap_positions {
        "!second || first"
    } else {
        "!first || second"
    };
    format!(
        "\nextern crate self as filament_user_crate;\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn deposit_by_boolean_tuple(&mut self, amount: (bool, bool)) -> bool {{ let (first, second) = amount; {body} }} }}\n"
    )
}

fn linked_integer_tuple_subject() -> String {
    "\nextern crate self as filament_user_crate;\npub struct Account { pub balance: i64, pub audit: i64 }\nimpl Account { pub fn deposit_by_integer_tuple(&mut self, amount: (i32, i32)) -> bool { amount.0 <= 1000 && amount.1 <= 1000 } }\n".to_owned()
}

const HOST_KANI_COMPILE_STUB: &str = r#"
mod kani {
    pub fn any<T: Default>() -> T { T::default() }
    pub fn assume(_: bool) {}
    macro_rules! cover { ($($tokens:tt)*) => {}; }
    pub(crate) use cover;
}
"#;

fn host_compile_generated_harness(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject: &str,
) {
    let source = harness
        .rust
        .contents
        .replace("#[cfg(kani)]\n", "")
        .replace("#[kani::proof]\n", "");
    let scratch = ScratchCrate::new(
        label,
        &format!("{HOST_KANI_COMPILE_STUB}\n{source}\n{subject}"),
        None,
    );
    let (compiled, output) = scratch.host_check();
    assert!(
        compiled,
        "generated linked harness failed host type-check:\n{output}\nsource:\n{source}"
    );
}

fn fsl_boolean_tuple_projection(
    first: bool,
    second: bool,
    option_payload: bool,
    swap_positions: bool,
) -> bool {
    let expression = match (option_payload, swap_positions) {
        (true, false) => "present(amount) implies (value(amount)[0] implies value(amount)[1])",
        (true, true) => "present(amount) implies (value(amount)[1] implies value(amount)[0])",
        (false, false) => "amount[0] implies amount[1]",
        (false, true) => "amount[1] implies amount[0]",
    };
    let parameter_type = if option_payload { "Option<Duo>" } else { "Duo" };
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         tuple Duo(Boolean, Boolean);\n\
         function tuple_projection using v(amount: {parameter_type}): Boolean pure {{ {expression} }}\n"
    );
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        fsl_foundation::SourceIdentity::new("ir-1683", "tuple-projection.native"),
        "tuple-projection.native",
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the FSL tuple projection fixture parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the tuple projection unit builds");
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 100_000);
    let declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "ir-1683-tuple-projection".to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the tuple projection declarations assemble");
    let graph = declarations
        .check(
            filament_semantic_value::checking::CheckMode::Linked,
            filament_semantic_value::checking::CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the tuple projection source checks");
    let tuple_type_key = graph
        .scope()
        .types()
        .composites()
        .find(|declaration| declaration.name() == "Duo")
        .expect("the checked FSL graph retains Duo")
        .key();
    let package = fsl_package::CheckedPackage::link(graph);
    let tuple_value = filament_exact::from_admitted_slots(
        tuple_type_key.clone(),
        vec![
            filament_exact::FieldValue::Present(filament_exact::Value::Boolean(first)),
            filament_exact::FieldValue::Present(filament_exact::Value::Boolean(second)),
        ]
        .into_boxed_slice(),
        &bounds,
        &storage,
    )
    .completed()
    .expect("the checked tuple is admitted");
    let exact_projection = match &tuple_value {
        filament_exact::Value::Composite(tuple) => {
            let [filament_exact::FieldValue::Present(filament_exact::Value::Boolean(first)), filament_exact::FieldValue::Present(filament_exact::Value::Boolean(second))] =
                tuple.slots()
            else {
                panic!("the exact Duo slots retain their checked positions")
            };
            if swap_positions {
                !*second || *first
            } else {
                !*first || *second
            }
        }
        other => panic!("the exact tuple is composite: {other:?}"),
    };
    let input = if option_payload {
        filament_exact::OptionValue::construct(
            filament_exact::ValueType::Composite(tuple_type_key),
            Some(tuple_value),
            &bounds,
            &storage,
        )
        .completed()
        .expect("the checked tuple is admitted by Option<Duo>")
    } else {
        tuple_value
    };
    let mut context = evaluation_context(&bounds);
    let evaluated = fsl_eval::value::CheckedPackageEvaluation::call(
        &package,
        &fsl_foundation::QualifiedName::unqualified("tuple_projection", &bounds, &storage)
            .expect("the checked function name is valid"),
        vec![input],
        &fsl_semantics::model::object_environment::ObjectEnvironment::default(),
        &mut context,
    )
    .expect("the FSL evaluator runs the checked tuple projection");
    let fsl_projection = match evaluated.outcome {
        filament_eval::FamilyOutcome::Evaluated(filament_exact::Outcome::Completed(
            filament_exact::Value::Boolean(value),
        )) => value,
        other => panic!("the FSL evaluator returns a Boolean: {other:?}"),
    };
    assert_eq!(fsl_projection, exact_projection);
    fsl_projection
}

fn fsl_integer_tuple_field_projection(values: [i64; 2], swap_positions: bool) -> (bool, bool) {
    let expression = if swap_positions {
        "amount[1] >= amount[0]"
    } else {
        "amount[0] >= amount[1]"
    };
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         tuple Duo(Integer, Integer);\n\
         function tuple_field_projection using v(amount: Duo): Boolean pure {{ {expression} }}\n"
    );
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        fsl_foundation::SourceIdentity::new("ir-1683", "tuple-field-projection.native"),
        "tuple-field-projection.native",
        source.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the tuple-field parity fixture parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the tuple-field unit builds");
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 100_000);
    let declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "ir-1683-tuple-field-projection".to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the tuple-field declarations assemble");
    let graph = declarations
        .check(
            filament_semantic_value::checking::CheckMode::Linked,
            filament_semantic_value::checking::CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the tuple-field source checks");
    let tuple_type_key = graph
        .scope()
        .types()
        .composites()
        .find(|declaration| declaration.name() == "Duo")
        .expect("the checked FSL graph retains Duo")
        .key();
    let package = fsl_package::CheckedPackage::link(graph);
    let exact_tuple = |slots: [i64; 2]| {
        filament_exact::from_admitted_slots(
            tuple_type_key.clone(),
            slots
                .into_iter()
                .map(|value| {
                    filament_exact::FieldValue::Present(filament_exact::Value::Integer(
                        filament_exact::Integer::from(value),
                    ))
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            &bounds,
            &storage,
        )
        .completed()
        .expect("the checked tuple is admitted")
    };
    let tuple_value = exact_tuple(values);
    fn exact_integer(value: &filament_exact::Value, position: usize) -> &filament_exact::Integer {
        let filament_exact::Value::Composite(tuple) = value else {
            panic!("the tuple field is a checked Exact composite: {value:?}")
        };
        let Some(filament_exact::FieldValue::Present(filament_exact::Value::Integer(value))) =
            tuple.slots().get(position)
        else {
            panic!("the selected tuple position is an admitted Exact integer")
        };
        value
    };
    let (first, second) = (
        exact_integer(&tuple_value, 0),
        exact_integer(&tuple_value, 1),
    );
    let exact_projection = if swap_positions {
        second >= first
    } else {
        first >= second
    };
    let mut context = evaluation_context(&bounds);
    let evaluated = fsl_eval::value::CheckedPackageEvaluation::call(
        &package,
        &fsl_foundation::QualifiedName::unqualified("tuple_field_projection", &bounds, &storage)
            .expect("the checked tuple-field function name is valid"),
        vec![tuple_value],
        &fsl_semantics::model::object_environment::ObjectEnvironment::default(),
        &mut context,
    )
    .expect("the FSL evaluator runs the checked tuple-field projection");
    let fsl_projection = match evaluated.outcome {
        filament_eval::FamilyOutcome::Evaluated(filament_exact::Outcome::Completed(
            filament_exact::Value::Boolean(value),
        )) => value,
        other => panic!("the FSL tuple-field evaluator returns Boolean: {other:?}"),
    };
    assert_eq!(fsl_projection, exact_projection);
    (fsl_projection, exact_projection)
}

// ---- the draw: a presence bool and native payload leaves (FR-054-AC-1, AC-2, AC-9) -----------

/// Whether the generated source declares an enum with a payload-carrying variant: a heap enum arm
/// that would carry the option's value (FR-054-AC-1).
fn carries_a_value_in_an_enum_arm(source: &str) -> bool {
    let mut inside = false;
    for line in source.lines() {
        let line = line.trim();
        if line.starts_with("enum ") || line.starts_with("pub enum ") {
            inside = true;
        } else if inside && line == "}" {
            inside = false;
        } else if inside && !line.starts_with("//") && line.ends_with("),") {
            return true;
        }
    }
    false
}

#[trace("FR-054-AC-1", "TC-068")]
#[test]
fn tc_068_an_option_is_drawn_as_a_presence_bool_and_a_native_i64() {
    let harness = harness_of(&linked_option_twin(GUARDED));
    let source = &harness.rust.contents;
    assert_eq!(
        source
            .matches("let parameter_amount_present_current: bool = kani::any();")
            .count(),
        1,
        "{source}"
    );
    assert_eq!(
        source
            .matches("let parameter_amount_value_current: i64 = kani::any();")
            .count(),
        1
    );
    let harness_body = &source[source.find("fn prove_clause()").expect("the proof")..];
    for allocating in [
        "Box::", "Vec::", "vec!", "String::", "Rc::", "Arc::", "Option<",
    ] {
        assert!(
            !harness_body.contains(allocating),
            "no allocation in the draw: {allocating}"
        );
    }
    let harness_module = &source[source
        .find("mod kob_v2_clause_")
        .expect("the harness module")..];
    assert!(!carries_a_value_in_an_enum_arm(harness_module));
    // The mutant renders the value in an enum arm that carries it.
    let mutant = format!("{harness_module}\nenum Slot {{\n    Absent,\n    Present(i64),\n}}\n");
    assert!(carries_a_value_in_an_enum_arm(&mutant));
}

/// A native result-parameter harness flattens an option into the presence and payload values and
/// keeps the payload read guarded by presence.
#[trace("FR-054-AC-1", "FR-054-AC-2", "FR-054-AC-4", "TC-068")]
#[test]
fn tc_068_native_option_result_parameter_flattens_presence_and_guarded_payload() {
    let twin = linked_option_twin(GUARDED);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = option_link(&twin, "check_option");
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: Some(link.as_link()),
        dependencies: None,
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the bounded option result parameter is native eligible");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the native option result parameter emits a harness");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one native option result harness");
    };
    let source = &harness.rust.contents;
    assert!(source.contains("parameter_amount_present_current: bool = kani::any()"));
    assert!(source.contains("parameter_amount_value_current: i64 = kani::any()"));
    assert!(source.contains("::filament_user_crate::Account::check_option(&mut linked_state"));
    assert!(source
        .contains("parameter_amount_present_current.then_some(parameter_amount_value_current)"));
    assert!(source.contains("!parameter_amount_present_current"));
    assert!(!source.contains("filament_exact"));
    assert!(!source.contains("nx::NativeInteger"));
}

/// The host stand-in for the `kani` crate: `any` yields the bytes `concrete_playback_run` queued
/// and a failed `assume` panics with a marker the enumeration tells from an assertion failure.
const HOST_KANI: &str = r#"
mod kani {
    use std::cell::RefCell;
    thread_local! { static QUEUE: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) }; }
    pub trait Arbitrary: Sized { fn from_bytes(bytes: &[u8]) -> Self; }
    impl Arbitrary for i64 {
        fn from_bytes(bytes: &[u8]) -> Self { i64::from_le_bytes(bytes.try_into().expect("eight bytes")) }
    }
    impl Arbitrary for bool {
        fn from_bytes(bytes: &[u8]) -> Self { bytes == [1] }
    }
    pub fn any<T: Arbitrary>() -> T {
        QUEUE.with(|queue| T::from_bytes(&queue.borrow_mut().remove(0)))
    }
    pub fn assume(condition: bool) { assert!(condition, "kani::assume failed"); }
    pub fn concrete_playback_run(values: Vec<Vec<u8>>, proof: fn()) {
        QUEUE.with(|queue| *queue.borrow_mut() = values);
        proof();
    }
    macro_rules! cover { ($($tokens:tt)*) => {}; }
    pub(crate) use cover;
}
"#;

/// Every draw of the scalar option over `-2..=1003`, once, each run through the unchanged harness
/// body: whether the harness's own assumptions admit it and whether the whole body then passes.
const SCALAR_ENUMERATION: &str = r#"
    #[test]
    fn enumerate_option_domain() {
        std::panic::set_hook(Box::new(|_| {}));
        for present in [false, true] {
            for value in -2..=1003_i64 {
                let outcome = std::panic::catch_unwind(|| {
                    crate::kani::concrete_playback_run(
                        vec![vec![0; 8], vec![0; 8], vec![u8::from(present)], value.to_le_bytes().to_vec()],
                        prove_clause,
                    )
                });
                let admitted = match &outcome {
                    Ok(()) => true,
                    Err(payload) => {
                        let text = payload.downcast_ref::<String>().cloned()
                            .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
                            .unwrap_or_default();
                        !text.contains("kani::assume failed")
                    }
                };
                println!("\nDRAW {present} - {value} admitted={admitted} passed={}", outcome.is_ok());
            }
        }
    }
"#;

#[derive(Debug, PartialEq)]
struct Draw {
    present: bool,
    value: i64,
    admitted: bool,
    passed: bool,
}

fn parse_draws(output: &str) -> Vec<Draw> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("DRAW "))
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [present, "-", value, admitted, passed] = fields[..] else {
                panic!("malformed draw line `{line}`")
            };
            Draw {
                present: present == "true",
                value: value.parse().expect("a payload"),
                admitted: admitted == "admitted=true",
                passed: passed == "passed=true",
            }
        })
        .collect()
}

/// Enumerate a harness's draws on the host, with `mutation` applied to the host source.
fn enumerate(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject: &str,
    mutation: impl Fn(&str) -> String,
) -> Vec<Draw> {
    let sealed = &harness.rust.contents;
    let test = SCALAR_ENUMERATION;
    let with_test = append_inside_module(sealed, test);
    assert_eq!(remove_appended(&with_test, test), *sealed);
    let lib = format!("{}{HOST_KANI}{subject}", mutation(&host_source(&with_test)));
    let scratch = ScratchCrate::new(label, &lib, None);
    let (success, output) = scratch.host_test("enumerate_option_domain");
    assert!(success, "the enumeration runs to completion: {output}");
    let draws = parse_draws(&output);
    assert!(
        !draws.is_empty(),
        "the enumeration visited no draw: {output}"
    );
    draws
}

fn admitted_draws(draws: &[Draw]) -> Vec<&Draw> {
    draws.iter().filter(|draw| draw.admitted).collect()
}

const ABSENT_RULE: &str =
    "kani::assume(parameter_amount_present_current || (parameter_amount_value_current == 0));";

#[trace("FR-054-AC-2", "TC-068")]
#[test]
fn tc_068_the_abstract_domain_of_an_int_option_is_exactly_1002_draws() {
    let harness = harness_of(&linked_option_twin(GUARDED));
    let subject = scalar_subject(GUARDED_SUBJECT);
    let draws = enumerate("ir1448-ac2-healthy", &harness, &subject, str::to_owned);
    let admitted = admitted_draws(&draws);
    assert_eq!(admitted.len(), 1002, "1 absent draw and 1001 present draws");
    assert_eq!(
        admitted
            .iter()
            .filter(|draw| !draw.present)
            .map(|draw| draw.value)
            .collect::<Vec<_>>(),
        [0],
        "the absent draw is the canonical payload"
    );
    assert!(
        admitted
            .iter()
            .filter(|draw| draw.present)
            .map(|draw| draw.value)
            .eq(0..=1000),
        "each present payload once"
    );
    assert!(
        admitted.iter().all(|draw| draw.passed),
        "the healthy subject passes every admitted draw"
    );

    // Mutant: an unconstrained absent payload admits the absent draw at payload 1 as well.
    let free_absent = enumerate("ir1448-ac2-free-absent", &harness, &subject, |source| {
        assert_eq!(source.matches(ABSENT_RULE).count(), 1);
        source.replace(ABSENT_RULE, "")
    });
    let absent_payloads = admitted_draws(&free_absent)
        .iter()
        .filter(|draw| !draw.present)
        .map(|draw| draw.value)
        .collect::<Vec<_>>();
    assert!(absent_payloads.contains(&1), "{absent_payloads:?}");
    assert!(absent_payloads.len() > 1);

    // Mutant: a widened present bound admits payload 1001.
    let widened = enumerate("ir1448-ac2-widened", &harness, &subject, |source| {
        source.replace("1000_i64", "1001_i64")
    });
    assert!(admitted_draws(&widened)
        .iter()
        .any(|draw| draw.present && draw.value == 1001));
}

#[trace("FR-054-AC-8", "FR-054-AC-18", "TC-068")]
#[test]
fn tc_068_record_option_draws_and_links_the_admitted_record() {
    let harness = composite_harness();
    let source = &harness.rust.contents;
    let present = source
        .find("parameter_amount_present_current: bool = kani::any()")
        .unwrap();
    let flag = source
        .find("parameter_amount_value_flag_current: bool = kani::any()")
        .unwrap();
    let n = source
        .find("parameter_amount_value_n_current: i64 = kani::any()")
        .unwrap();
    assert!(present < flag && flag < n, "{source}");
    assert!(
        source.contains("parameter_amount_present_current.then_some(::filament_user_crate::Pair")
    );
    assert!(source.contains("!parameter_amount_value_flag_current"));
    assert!(source.contains("parameter_amount_value_n_current == 0"));
    let [filament_contract_codegen::V2ClauseArgumentGroup::Option {
        presence,
        record: Some(_),
        payload,
        canonical_absent: true,
        ..
    }] = harness.identity.argument_groups.as_slice()
    else {
        panic!(
            "sealed composite argument: {:?}",
            harness.identity.argument_groups
        );
    };
    assert_eq!(presence, "parameter_amount_present_current");
    assert_eq!(
        payload
            .iter()
            .map(|leaf| leaf.path.as_str())
            .collect::<Vec<_>>(),
        ["n", "flag"]
    );
    let mut mutant = harness;
    let [filament_contract_codegen::V2ClauseArgumentGroup::Option {
        canonical_absent, ..
    }] = mutant.identity.argument_groups.as_mut_slice()
    else {
        unreachable!()
    };
    *canonical_absent = false;
    assert!(!mutant.has_valid_provenance());
}

fn composite_harness() -> KaniV2ClauseObligationHarness {
    let twin = composite_twin(
        "result = ((present(amount) implies value(amount).n <= 1000) and self.balance >= 0)",
    );
    linked_harness(&twin, "check_record_option")
}

fn composite_subject(comparison: &str) -> String {
    format!(
        r#"
extern crate self as filament_user_crate;
pub struct Pair {{ pub n: i64, pub flag: bool }}
pub struct Account {{ pub balance: i64, pub audit: i64 }}
impl Account {{
    pub fn check_record_option(&mut self, amount: Option<Pair>) -> bool {{
        amount.is_none_or(|value| value.n {comparison} 1000)
    }}
}}
"#
    )
}

const COMPOSITE_ENUMERATION: &str = r#"
    #[test]
    fn enumerate_record_domain() {
        std::panic::set_hook(Box::new(|_| {}));
        let mut absent = 0;
        let mut present = 0;
        for flag in [false, true] {
            for n in -1_i64..=1001 {
                for is_present in [false, true] {
                    let captures = vec![
                        0_i64.to_le_bytes().to_vec(), 0_i64.to_le_bytes().to_vec(),
                        vec![u8::from(is_present)], vec![u8::from(flag)], n.to_le_bytes().to_vec(),
                    ];
                    if std::panic::catch_unwind(|| kani::concrete_playback_run(captures, prove_clause)).is_ok() {
                        if is_present {
                            assert!((0..=1000).contains(&n));
                            present += 1;
                        } else {
                            assert_eq!(n, 0);
                            assert!(!flag, "an absent record carries no true flag");
                            absent += 1;
                        }
                    }
                }
            }
        }
        assert_eq!((absent, present), (1, 2002));
    }
"#;

#[trace("FR-054-AC-9", "TC-068")]
#[test]
fn tc_068_the_composite_option_admits_exactly_2003_draws() {
    let harness = composite_harness();
    let source = host_source(&append_inside_module(
        &harness.rust.contents,
        COMPOSITE_ENUMERATION,
    ));
    let subject = composite_subject("<=");
    let scratch = ScratchCrate::new(
        "ir1448-record-domain",
        &format!("{source}{HOST_KANI}{subject}"),
        None,
    );
    let (success, output) = scratch.host_test("enumerate_record_domain");
    assert!(success, "{output}");
    let mutant = source.replace("!parameter_amount_value_flag_current && ", "");
    assert_ne!(
        mutant, source,
        "the mutant removes only the absent flag constraint"
    );
    let scratch = ScratchCrate::new(
        "ir1448-record-domain-mutant",
        &format!("{mutant}{HOST_KANI}{subject}"),
        None,
    );
    let (success, output) = scratch.host_test("enumerate_record_domain");
    assert!(!success, "{output}");
    assert!(output.contains("test result: FAILED"), "{output}");
}

#[trace("FR-054-AC-8", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_composite_option_verifies() {
    let harness = composite_harness();
    let scratch = ScratchCrate::new(
        "ir1448-record-healthy",
        &format!("{}{}", harness.rust.contents, composite_subject("<=")),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));
}

#[trace("FR-054-AC-8", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_composite_option_checks_the_present_payload_boundary() {
    use filament_contract_codegen::{parse_assertion_playback, WitnessDecodeLimits};
    use fsl_replay_base::witness::{WitnessSlot, WitnessValue};
    let harness = composite_harness();
    let scratch = ScratchCrate::new(
        "ir1448-rm",
        &format!("{}{}", harness.rust.contents, composite_subject("<")),
        None,
    );
    let run = run_installed(&scratch, &harness);
    let counterexample = assert_two_phase_structure(&run, &harness, RESULT_CHECK);
    let limits = WitnessDecodeLimits {
        bytes: 65_536,
        values: 5,
    };
    let playback = parse_assertion_playback(
        &counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("selected assertion playback");
    let values = decode_v2_clause_falsification(&harness, &playback, limits)
        .expect("typed composite playback");
    let Some((_, WitnessValue::Option(Some(record)))) = values.last() else {
        panic!("present record argument")
    };
    let WitnessValue::Record { fields, .. } = record.as_ref() else {
        panic!("record payload")
    };
    assert!(fields.iter().any(|field| field.name == "n"
        && matches!(
            field.slot,
            WitnessSlot::Present(WitnessValue::Integer(1000))
        )));
}

#[trace("FR-054-AC-19", "FR-054-AC-20", "TC-068")]
#[test]
fn tc_068_composite_playback_rebuilds_the_option_and_requires_canonical_absence() {
    use filament_contract_codegen::{parse_assertion_playback, WitnessDecodeLimits};
    use fsl_replay_base::witness::{WitnessSlot, WitnessValue};
    let harness = composite_harness();
    let identity = &harness.identity;
    let limits = WitnessDecodeLimits {
        bytes: 8192,
        values: 5,
    };
    let decode = |present: u8, flag: u8, n: i64| {
        let bytes = n.to_le_bytes().map(|value| value.to_string()).join(", ");
        let transcript = format!(
            r#"/// Test generated for harness `{}::{}`
/// Check for `assertion`: "failed"
#[test]
fn kani_concrete_playback_test() {{
    let concrete_vals: Vec<Vec<u8>> = vec![
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // {present}
        vec![{present}],
        // {flag}
        vec![{flag}],
        // {n}
        vec![{bytes}],
    ];
    kani::concrete_playback_run(concrete_vals, test);
}}
"#,
            identity.module_symbol, identity.harness_symbol
        );
        let playback = parse_assertion_playback(
            &transcript,
            identity.harness_symbol.as_str(),
            identity.module_symbol.as_str(),
            limits.bytes,
            limits.values,
        )
        .expect("the complete typed playback transcript parses");
        decode_v2_clause_falsification(&harness, &playback, limits)
    };
    let absent = decode(0, 0, 0).expect("canonical absent playback");
    assert!(matches!(absent.last(), Some((name, WitnessValue::Option(None))) if name == "amount"));
    let present = decode(1, 1, 1000).expect("present playback");
    let Some((name, WitnessValue::Option(Some(record)))) = present.last() else {
        panic!("expected a grouped argument");
    };
    assert_eq!(name, "amount");
    let WitnessValue::Record { fields, .. } = record.as_ref() else {
        panic!("expected a record payload");
    };
    let [n, flag] = fields.as_slice() else {
        panic!("both record fields")
    };
    assert_eq!(n.name, "n");
    assert_eq!(flag.name, "flag");
    assert!(matches!(
        n.slot,
        WitnessSlot::Present(WitnessValue::Integer(1000))
    ));
    assert!(matches!(
        flag.slot,
        WitnessSlot::Present(WitnessValue::Boolean(true))
    ));
    for (flag, n) in [(1, 0), (0, 1)] {
        let refusal = decode(0, flag, n).expect_err("a noncanonical absent payload is refused");
        assert_eq!(refusal.code, "cg_witness_out_of_domain");
    }
}

// ---- the operations (FR-054-AC-3 to AC-7) ----------------------------------------------------

#[trace("FR-054-AC-3", "TC-068")]
#[test]
fn tc_068_the_presence_claim_lowers_to_the_presence_draw() {
    let source = harness_of(&linked_option_twin(PRESENT)).rust.contents;
    assert!(
        source.lines().any(|line| line.contains("let expected =")
            && line.contains("parameter_amount_present_current")
            && line.contains("post_balance_current")),
        "option.present reads the flattened presence leaf:\n{source}"
    );
    assert!(
        source.contains("subject_result == expected"),
        "the subject result is compared with the generated presence predicate"
    );
    assert!(!source.contains("filament_exact"));
    assert!(!source.contains("oracle_clause"));
}

#[trace("FR-054-AC-3", "TC-068")]
#[test]
fn tc_068_the_negated_presence_oracle_fails_the_presence_claim_at_every_admitted_draw() {
    // Host enumeration of the equivalent-package mutant (`not present`) against the subject
    // `present`: every one of the 1002 admitted draws, presence 1 / payload 0 included, fails.
    let harness = harness_of(&linked_option_twin(NOT_PRESENT));
    let draws = enumerate(
        "ir1448-ac3-host",
        &harness,
        &scalar_subject("present"),
        str::to_owned,
    );
    let admitted = admitted_draws(&draws);
    assert_eq!(admitted.len(), 1002);
    assert!(
        admitted.iter().all(|draw| !draw.passed),
        "no admitted draw passes"
    );
    assert!(admitted.iter().any(|draw| draw.present && draw.value == 0));
}

#[trace("FR-054-AC-4", "FR-054-AC-6", "TC-068")]
#[test]
fn tc_068_a_guarded_value_read_uses_the_flattened_payload_only_when_present() {
    let source = harness_of(&linked_option_twin(GUARDED)).rust.contents;
    assert!(source.contains(
        "! parameter_amount_present_current || (i128 :: from (parameter_amount_value_current) <= 1000_i128)"
    ), "the guarded value read uses the flattened payload only in the present branch: {source}");
    assert!(source.contains(
        "kani::assume(parameter_amount_present_current || (parameter_amount_value_current == 0));"
    ));
    assert!(!source.contains("filament_exact"));
}

#[trace("FR-054-AC-5", "TC-068")]
#[test]
fn tc_068_the_native_guarded_value_read_keeps_the_absent_payload_canonical() {
    let source = harness_of(&linked_option_twin(GUARDED)).rust.contents;
    assert!(source.contains(
        "kani::assume(parameter_amount_present_current || (parameter_amount_value_current == 0));"
    ));
    let draws = enumerate(
        "ir1448-ac5-native-guarded",
        &harness_of(&linked_option_twin(GUARDED)),
        &scalar_subject(GUARDED_SUBJECT),
        str::to_owned,
    );
    assert_eq!(admitted_draws(&draws).len(), 1002);
    assert!(admitted_draws(&draws).iter().all(|draw| draw.passed));
}

#[trace("FR-054-AC-6", "TC-068")]
#[test]
fn tc_068_the_native_guard_keeps_absent_and_present_payload_cases_distinct() {
    let source = harness_of(&linked_option_twin(GUARDED)).rust.contents;
    let guarded = "! parameter_amount_present_current || (i128 :: from (parameter_amount_value_current) <= 1000_i128)";
    assert!(
        source.contains(guarded),
        "the emitted predicate is guarded: {source}"
    );
    let eager = source.replace(guarded, "parameter_amount_value_current <= 1000_i64");
    assert_ne!(
        eager, source,
        "the control mutation removes the presence guard"
    );
    let absent_draw =
        "kani::assume(parameter_amount_present_current || (parameter_amount_value_current == 0));";
    assert!(eager.contains(absent_draw));
}

#[trace("FR-054-AC-5", "TC-068")]
#[test]
fn tc_068_the_fsl_checker_refuses_an_unguarded_value_read_so_no_admitted_package_holds_one() {
    let twin = Twin::with_bounded_amount_implication_condition("result = (value(amount) <= 1000)")
        .with_option_amount();
    let panic = std::panic::catch_unwind(|| twin.emitted_package("BalanceNeverDrops"))
        .expect_err("FSL refuses the unguarded read");
    let text = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or_default();
    assert!(text.contains("unproved-presence"), "{text}");
}

// ---- refusals (FR-054-AC-10 to AC-17) --------------------------------------------------------

fn option_refusal(twin: &Twin) -> (OptionNotLoweredReason, String) {
    match negotiate_twin(twin) {
        Err(UnsupportedObligation::OptionNotLowered { reason, detail, .. }) => (reason, detail),
        other => panic!("expected an option refusal, got {other:?}"),
    }
}

#[trace("FR-054-AC-10", "TC-068")]
#[test]
fn tc_068_a_non_scalar_payload_is_refused_naming_its_family() {
    let twin = Twin::with_bounded_amount_implication_condition(PRESENT)
        .with_scalar_option_amount("string");
    let (reason, detail) = option_refusal(&twin);
    assert_eq!(reason, OptionNotLoweredReason::PayloadNotScalar);
    assert_eq!(
        detail, "text_bounds",
        "the refusal names the payload family"
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_a_tuple_payload_lowers_ordered_bounded_leaves_and_canonical_absence() {
    let twin = tuple_twin(
        "result = (present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1]))",
    );
    let harness = linked_harness(&twin, "check_tuple_option");
    let (package, _) = twin.emitted_package("BalanceNeverDrops");
    let expected_tuple = selected_option_tuple(&package);
    let source = &harness.rust.contents;
    let present = source
        .find("parameter_amount_present_current: bool = kani::any()")
        .expect("presence draw");
    let first = source
        .find("parameter_amount_value_0_current: i64 = kani::any()")
        .expect("integer tuple position draw");
    let second = source
        .find("parameter_amount_value_1_current: bool = kani::any()")
        .expect("Boolean tuple position draw");
    assert!(present < first && first < second, "{source}");
    assert!(source.contains("!parameter_amount_value_1_current"));
    assert!(source.contains("parameter_amount_value_0_current == 0"));
    assert!(source.contains(
        "parameter_amount_present_current.then_some((parameter_amount_value_0_current, parameter_amount_value_1_current))"
    ));
    let [filament_contract_codegen::V2ClauseArgumentGroup::Option {
        record: None,
        tuple: Some(tuple),
        payload,
        canonical_absent: true,
        ..
    }] = harness.identity.argument_groups.as_slice()
    else {
        panic!(
            "tuple option identity: {:?}",
            harness.identity.argument_groups
        );
    };
    assert_eq!(
        tuple, &expected_tuple,
        "the sealed option names its checked tuple"
    );
    assert_eq!(
        payload
            .iter()
            .map(|leaf| leaf.path.as_str())
            .collect::<Vec<_>>(),
        ["0", "1"]
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_qualified_primitive_tuple_option_links_with_canonical_abi_members() {
    let twin = tuple_twin(
        "result = (present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1]))",
    );
    let harness = linked_harness(&twin, "check_tuple_option_qualified");
    assert!(
        harness
            .rust
            .contents
            .contains("check_tuple_option_qualified"),
        "qualified tuple member paths link after ABI canonicalization"
    );
}

#[trace("FR-054-AC-19", "FR-054-AC-20", "FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_tuple_option_playback_preserves_positions_and_rejects_noncanonical_absence() {
    use filament_contract_codegen::{parse_assertion_playback, WitnessDecodeLimits};
    use fsl_replay_base::witness::WitnessValue;

    let twin = tuple_twin(
        "result = ((present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1])) and self.balance >= 0)",
    );
    let harness = linked_harness(&twin, "check_tuple_option");
    let (package, _) = twin.emitted_package("BalanceNeverDrops");
    let expected_tuple = selected_option_tuple(&package);
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 100_000);
    let expected_wire = fsl_package::wire_id::structural_key(&expected_tuple, &bounds, &storage)
        .expect("the checked tuple has a structural witness identity");
    let foreign_twin = tuple_twin(
        "result = ((present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1])) and self.balance >= 0)",
    )
    .with_same_layout_foreign_tuple();
    let (foreign_package, _) = foreign_twin.emitted_package("BalanceNeverDrops");
    let foreign_selected_tuple = selected_option_tuple(&foreign_package);
    assert_eq!(foreign_selected_tuple, expected_tuple);
    let foreign_tuple = foreign_model_tuple(&foreign_package, &foreign_selected_tuple);
    assert_ne!(foreign_tuple, expected_tuple);
    let mut traversal =
        filament_contract_model::CheckedNativeTraversalBudget::new(&bounds, &storage);
    let locus = filament_contract_model::NativeJoinLocus {
        source: filament_contract_model::NativeJoinLocusSource::Package,
        form: "tuple_option_foreign_control",
    };
    let selected_layout = foreign_package
        .model_tuple_positions_with_budget(&expected_tuple, &mut traversal, locus)
        .expect("the selected tuple layout is admitted");
    let foreign_layout = foreign_package
        .model_tuple_positions_with_budget(&foreign_tuple, &mut traversal, locus)
        .expect("the foreign tuple has the same admitted layout");
    assert_eq!(
        selected_layout
            .positions()
            .iter()
            .map(|position| position.member_type())
            .collect::<Vec<_>>(),
        foreign_layout
            .positions()
            .iter()
            .map(|position| position.member_type())
            .collect::<Vec<_>>(),
        "the adverse tuple is foreign by declaration identity, with identical positions"
    );
    let mut foreign_seal = harness.clone();
    let [filament_contract_codegen::V2ClauseArgumentGroup::Option {
        tuple: Some(tuple), ..
    }] = foreign_seal.identity.argument_groups.as_mut_slice()
    else {
        panic!("sealed tuple option identity")
    };
    *tuple = foreign_tuple;
    assert!(
        !foreign_seal.has_valid_provenance(),
        "a same-layout foreign tuple cannot replace the sealed declaration"
    );
    let limits = WitnessDecodeLimits {
        bytes: 8192,
        values: 5,
    };
    let decode = |present: u8, integer: i64, boolean: u8| {
        let integer_bytes = integer
            .to_le_bytes()
            .map(|value| value.to_string())
            .join(", ");
        let transcript = format!(
            r#"/// Test generated for harness `{}::{}`
/// Check for `assertion`: "failed"
#[test]
fn kani_concrete_playback_test() {{
    let concrete_vals: Vec<Vec<u8>> = vec![
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // 0
        vec![0, 0, 0, 0, 0, 0, 0, 0],
        // {present}
        vec![{present}],
        // {integer}
        vec![{integer_bytes}],
        // {boolean}
        vec![{boolean}],
    ];
    kani::concrete_playback_run(concrete_vals, test);
}}
"#,
            harness.identity.module_symbol, harness.identity.harness_symbol
        );
        let playback = parse_assertion_playback(
            &transcript,
            harness.identity.harness_symbol.as_str(),
            harness.identity.module_symbol.as_str(),
            limits.bytes,
            limits.values,
        )
        .expect("the typed tuple playback parses");
        assert_eq!(
            decode_v2_clause_falsification(&foreign_seal, &playback, limits)
                .expect_err("the foreign declaration violates the harness seal")
                .code,
            "cg_witness_harness_provenance_mismatch"
        );
        decode_v2_clause_falsification(&harness, &playback, limits)
    };
    let absent = decode(0, 0, 0).expect("canonical absent tuple");
    assert!(matches!(absent.last(), Some((name, WitnessValue::Option(None))) if name == "amount"));
    let present = decode(1, 1000, 1).expect("present tuple");
    let Some((name, WitnessValue::Option(Some(tuple)))) = present.last() else {
        panic!("present tuple argument");
    };
    assert_eq!(name, "amount");
    let WitnessValue::Tuple {
        declaration,
        components,
    } = tuple.as_ref()
    else {
        panic!("tuple payload");
    };
    assert_eq!(
        declaration, &expected_wire,
        "decoded tuple keeps its checked declaration"
    );
    assert!(matches!(
        components.as_slice(),
        [WitnessValue::Integer(1000), WitnessValue::Boolean(true)]
    ));
    assert_eq!(
        decode(0, 1, 0)
            .expect_err("absent integer must be zero")
            .code,
        "cg_witness_out_of_domain"
    );
    assert_eq!(
        decode(0, 0, 1)
            .expect_err("absent Boolean must be false")
            .code,
        "cg_witness_out_of_domain"
    );
}

#[trace("FR-054-AC-14", "FR-054-AC-17", "TC-068")]
#[test]
fn tc_068_first_refusal_follows_the_clause_walk_and_shape_precedes_bounds() {
    let mixed = |condition| {
        Twin::with_bounded_amount_implication_condition(condition).with_record_option_amount_of(&[
            ("unbounded", "ix://filament/native/Integer".to_owned()),
            ("wrong_family", "ix://filament/native/String".to_owned()),
        ])
    };
    let operator_first = mixed(r#"result = (("a" = "b") and present(amount))"#);
    assert!(matches!(
        negotiate_twin(&operator_first),
        Err(UnsupportedObligation::V2ClauseOperatorNotSupported { operation_identity, .. })
            if operation_identity == "filament.op.string.eq"
    ));
    let option_first = mixed(r#"result = (present(amount) and ("a" = "b"))"#);
    let (reason, family) = option_refusal(&option_first);
    assert_eq!(reason, OptionNotLoweredReason::PayloadNotScalar);
    assert_eq!(family, "string");
}

#[trace("FR-054-AC-12", "TC-068")]
#[test]
fn tc_068_a_record_field_read_as_an_option_is_refused_nullable_presence() {
    // The checked package types a `field?` slot and a required `Option<T>` field alike as an
    // option, so both are refused with the same reason.
    for (optional, option_typed) in [(true, false), (false, true)] {
        let twin = Twin::with_bounded_amount_implication_condition("result = present(amount.f)")
            .with_record_field_amount(optional, option_typed);
        let (reason, detail) = option_refusal(&twin);
        assert_eq!(reason, OptionNotLoweredReason::NullablePresence);
        assert_eq!(detail, "filament.op.record.project");
    }
}

#[trace("FR-054-AC-10", "TC-068")]
#[test]
fn tc_068_the_refusal_names_the_option_operation_node() {
    let twin = Twin::with_bounded_amount_implication_condition(PRESENT)
        .with_scalar_option_amount("string");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let Err(UnsupportedObligation::OptionNotLowered {
        node_id,
        option_node_id,
        ..
    }) = super::kani_obligations_v2_control::negotiate_package(&package, &clause)
    else {
        panic!("expected an option refusal")
    };
    assert_eq!(node_id, clause);
    let operation = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "presence_read")
        .expect("the presence read");
    assert_eq!(option_node_id, operation.node_id);
}

#[trace("FR-054-AC-13", "TC-068")]
#[test]
fn tc_068_a_some_constructor_leaves_no_option_operation_node_and_is_refused_generically() {
    // Measured: the FSL checker elides `Some`, so the package holds no `filament.op.option.some`
    // application and `OptionOperationNotLowered` is not reached; the generic refusal applies.
    let twin = option_twin("result = (present(amount) implies present(Some(value(amount))))");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let some = package.resolved_graph().nodes.iter().any(|node| {
        matches!(
            package.term(&node.node_id),
            Some(filament_contract_model::CheckedTerm::Application { operation, .. })
                if operation.identity() == Some("filament.op.option.some")
        )
    });
    assert!(!some, "no option.some application in the package");
    assert!(matches!(
        super::kani_obligations_v2_control::negotiate_package(&package, &clause),
        Err(UnsupportedObligation::V2ClauseConditionNotRendered { .. })
    ));
}

#[trace("FR-054-AC-11", "TC-068")]
#[test]
fn tc_068_fsl_has_no_spelling_for_an_option_of_an_option_so_nesting_is_unreachable() {
    let nested =
        Twin::with_bounded_amount_implication_condition(PRESENT).with_nested_option_amount();
    let panic = std::panic::catch_unwind(|| nested.emitted_package("BalanceNeverDrops"))
        .expect_err("the intake refuses an option of an option");
    let text = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or_default();
    assert!(text.contains("Option<Option<T>> has no spelling"), "{text}");
}

#[trace("FR-054-AC-11", "FR-054-AC-14", "TC-068")]
#[test]
fn tc_068_a_nested_option_leaf_in_an_admitted_record_keeps_its_typed_refusal() {
    let twin = Twin::with_bounded_amount_implication_condition(PRESENT)
        .with_record_option_amount_of(&[("nested", "ix://test/bank/other_option".to_owned())])
        .with_additional_option_parameter();
    // Every operation parameter has a Rust binding, so the second one is linked too.
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = rule_link(
        &twin,
        "deposit_by_amount_result",
        "amount to \"amount\", other to \"other\" means Option<Int[0, 1000]>",
    );
    let Err(UnsupportedObligation::OptionNotLowered { reason, detail, .. }) =
        negotiate_package_with_link(&package, &clause, link.as_link())
    else {
        panic!("expected an option refusal");
    };
    assert_eq!(reason, OptionNotLoweredReason::NestedOption);
    assert_eq!(detail, "option");
}

#[trace("FR-054-AC-16", "TC-068")]
#[test]
fn tc_068_an_option_of_a_native_integer_requires_the_payload_bound() {
    let twin = Twin::with_bounded_amount_implication_condition(PRESENT)
        .with_option_amount_over("ix://filament/native/Integer".to_owned());
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let payload = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.node_tag == "scalar_type" && &*node.semantic_form == "integer")
        .expect("the admitted native Integer type");
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &[ObligationItem::V2Clause {
                package: &package,
                clause: &clause,
                claim: &crate::common::v2_claim::claim_for(&package, &clause),
                link: None,
                dependencies: None,
            }],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the admitted clause settles");
    let [record] = outcome.records() else {
        panic!(
            "expected exactly one disposition, got {:?}",
            outcome.records()
        );
    };
    assert!(matches!(
        &record.disposition,
        ObligationDisposition::RequiresBound { unbounded_type } if unbounded_type == &payload.node_id
    ));
    if let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    {
        assert!(v2_clause_harnesses.is_empty());
    }
}

#[trace("FR-054-AC-15", "TC-068")]
#[test]
fn tc_068_a_refused_option_clause_spares_a_supported_sibling() {
    let twin = linked_option_twin(GUARDED);
    let (supported_package, supported_clause) = twin.emitted_package("BalanceNeverDrops");
    let link = option_link(&twin, "check_option");
    let (refused_package, refused_clause) =
        Twin::with_bounded_amount_implication_condition(PRESENT)
            .with_scalar_option_amount("string")
            .emitted_package("BalanceNeverDrops");
    let refused_claim = crate::common::v2_claim::claim_for(&refused_package, &refused_clause);
    let supported_claim = crate::common::v2_claim::claim_for(&supported_package, &supported_clause);
    let items = [
        ObligationItem::V2Clause {
            package: &refused_package,
            clause: &refused_clause,
            claim: &refused_claim,
            link: None,
            dependencies: None,
        },
        ObligationItem::V2Clause {
            package: &supported_package,
            clause: &supported_clause,
            claim: &supported_claim,
            link: Some(link.as_link()),
            dependencies: None,
        },
    ];
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("the linked sibling emits: {:?}", outcome.records());
    };
    let [sibling] = v2_clause_harnesses.as_slice() else {
        panic!("{records:?}")
    };
    let standalone = harness_of(&linked_option_twin(GUARDED));
    assert_eq!(sibling.rust.contents, standalone.rust.contents);
    assert!(matches!(
        records[0].disposition,
        filament_contract_codegen::ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::OptionNotLowered { .. },
        }
    ));
}

// ---- kani lane (FR-054-AC-21) ----------------------------------------------------------------

/// Execute a direct General/Exact oracle call with request-owned bounds and storage.
pub(super) fn direct_oracle_result(label: &str, source: &str, call: &str) -> String {
    let test = format!(
        "\n#[cfg(test)]\nmod stop_probe {{\n    use super::*;\n    #[test]\n    fn stop_at() {{\n        let bounds = rt::Bounds::new(rt::ValueLimits {{ integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX, text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX, unit_edges: u64::MAX, value_occurrences: u64::MAX }}, rt::Cancel::new());\n        let storage = rt::StorageBudget::new(rt::StorageClass::Workspace, u64::MAX);\n        let outcome = {call};\n        println!(\"RESULT {{outcome:?}}\");\n    }}\n}}\n"
    );
    let scratch = ScratchCrate::new(label, &format!("{source}{test}"), None);
    let (success, output) = scratch.host_test("stop_probe::stop_at");
    assert!(success, "{output}");
    output
        .lines()
        .find_map(|line| line.split_once("RESULT ").map(|(_, rest)| rest.trim()))
        .unwrap_or_else(|| panic!("no result line: {output}"))
        .to_owned()
}

fn direct_value_step(source: &str) -> String {
    let stop = source
        .find("return Err(ClauseStop::Undefined);")
        .expect("the absent stop");
    let head = source[..stop]
        .rfind("fn value_")
        .expect("the value step function");
    let end = source[head + 3..].find('(').expect("step parameters") + head + 3;
    source[head + 3..end].trim().to_owned()
}

#[trace("FR-054-AC-5", "FR-054-AC-22", "TC-068")]
#[test]
fn tc_068_direct_oracle_value_read_stops_undefined_and_rejects_default_payload_mutant() {
    let source = direct_oracle_source(&option_twin(GUARDED));
    let step = direct_value_step(&source);
    let absent = format!("{step}(false, &nx::NativeInteger::new(0_i128), true, &bounds, &storage)");
    let present = format!("{step}(true, &nx::NativeInteger::new(7_i128), true, &bounds, &storage)");
    assert_eq!(
        direct_oracle_result("ir1669-ac5-direct-absent", &source, &absent),
        "Err(Undefined)"
    );
    assert_eq!(
        direct_oracle_result("ir1669-ac5-direct-present", &source, &present),
        "Ok(NativeInteger(7))"
    );
    let defaulted = source.replace(
        "return Err(ClauseStop::Undefined);",
        "return Ok(nx::NativeInteger::new(0_i128));",
    );
    assert_ne!(defaulted, source);
    assert_eq!(
        direct_oracle_result("ir1669-ac5-direct-default-mutant", &defaulted, &absent),
        "Ok(NativeInteger(0))"
    );
}

#[trace("FR-054-AC-6", "FR-054-AC-22", "TC-068")]
#[test]
fn tc_068_direct_oracle_guarded_read_skips_absent_payload_and_eager_mutant_stops() {
    let source = direct_oracle_source(&option_twin(GUARDED));
    let absent = "oracle_clause(false, &nx::NativeInteger::new(0_i128), true, &bounds, &storage)";
    assert_eq!(
        direct_oracle_result("ir1669-ac6-direct-guarded", &source, absent),
        "Ok(true)",
        "the guarded implication completes at the absent draw"
    );
    let before = "let right = if !left { false } else { ";
    let start = source.find(before).expect("the implication guard");
    let end = start + source[start..].find(" };").expect("the guard end");
    let inner = &source[start + before.len()..end];
    let eager = format!(
        "{}let right = {inner};{}",
        &source[..start],
        &source[end + 3..]
    );
    assert_eq!(
        direct_oracle_result("ir1669-ac6-direct-eager-mutant", &eager, absent),
        "Err(Undefined)",
        "the eager value read retains the Undefined stop"
    );
}

fn assert_verified(label: &str, twin: &Twin, subject: &str) {
    let harness = harness_of(twin);
    let scratch = ScratchCrate::new(label, &format!("{}{subject}", harness.rust.contents), None);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the cover is satisfied"
    );
}

/// The playback vectors of a falsified run, in draw order.
fn assert_falsified(label: &str, twin: &Twin, subject: &str, expected: &[Vec<u8>]) {
    assert_falsified_with_method(label, twin, "check_option", subject, expected);
}

fn assert_falsified_with_method(
    label: &str,
    twin: &Twin,
    method: &str,
    subject: &str,
    expected: &[Vec<u8>],
) {
    let harness = linked_harness(twin, method);
    let scratch = ScratchCrate::new(label, &format!("{}{subject}", harness.rust.contents), None);
    let run = run_installed(&scratch, &harness);
    let check = if method == "check_tuple_option" {
        "the produced V2 result agrees with the machine-integer clause"
    } else {
        RESULT_CHECK
    };
    let counterexample = assert_two_phase_structure(&run, &harness, check);
    let vectors = counterexample
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("vec![") && !line.contains("concrete_vals"))
        .map(|line| {
            line.trim_start_matches("vec![")
                .split(']')
                .next()
                .unwrap()
                .split(',')
                .map(|byte| byte.trim().parse::<u8>().expect("a playback byte"))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    println!("IR1448 playback {vectors:?}");
    let [balance, audit, option @ ..] = vectors.as_slice() else {
        panic!("{counterexample}")
    };
    for field in [balance, audit] {
        assert!((0..=1000).contains(&i64::from_le_bytes(field.as_slice().try_into().unwrap())));
    }
    assert_eq!(option, expected, "{counterexample}");
}

fn payload(value: i64) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

#[trace("FR-054-AC-3", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_presence_claim_verifies() {
    assert_verified(
        "ir1448-ac3-healthy",
        &linked_option_twin(PRESENT),
        &scalar_subject("present"),
    );
}

#[trace("FR-054-AC-3", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_negated_presence_read_is_falsified() {
    // The equivalent package of the oracle that returns the negation of the presence leaf: the
    // subject `present` disagrees with `not present` at every draw.
    assert_falsified(
        "ir1448-ac3-mutant",
        &linked_option_twin(NOT_PRESENT),
        &scalar_subject("present"),
        &[vec![0], payload(0)],
    );
}

#[trace("FR-054-AC-4", "FR-054-AC-6", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_guarded_value_claim_verifies() {
    assert_verified(
        "ir1448-ac4-healthy",
        &linked_option_twin(GUARDED),
        &scalar_subject(GUARDED_SUBJECT),
    );
}

#[trace("FR-054-AC-4", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_value_below_the_bound_is_falsified_at_1000() {
    assert_falsified(
        "ir1448-ac4-mutant",
        &linked_option_twin(GUARDED),
        &scalar_subject(BELOW_SUBJECT),
        &[vec![1], payload(1000)],
    );
}

#[trace("FR-054-AC-7", "FR-054-AC-21", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_present_and_value_subject_is_falsified_when_absent() {
    assert_falsified(
        "ir1448-ac7-mutant",
        &linked_option_twin(GUARDED),
        &scalar_subject(AND_SUBJECT),
        &[vec![0], payload(0)],
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_tuple_option_claim_verifies() {
    let twin = tuple_twin(
        "result = (present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1]))",
    );
    let harness = linked_harness(&twin, "check_tuple_option");
    let scratch = ScratchCrate::new(
        "ir1448-tuple-option-healthy",
        &format!("{}{}", harness.rust.contents, tuple_subject("<=")),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the tuple option cover is satisfied"
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_tuple_option_mutant_falsifies_at_the_inclusive_bound() {
    let twin = tuple_twin(
        "result = (present(amount) implies (value(amount)[0] <= 1000 and value(amount)[1]))",
    );
    assert_falsified_with_method(
        "ir1448-tuple-option-mutant",
        &twin,
        "check_tuple_option",
        &tuple_subject("<"),
        &[vec![1], payload(1000), vec![1]],
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_same_typed_tuple_positions_agree_with_the_exact_clause() {
    let twin = boolean_tuple_twin(
        "result = (present(amount) implies (value(amount)[0] implies value(amount)[1]))",
    );
    let harness = linked_harness(&twin, "check_boolean_tuple_option");
    let scratch = ScratchCrate::new(
        "ir1683-tuple-position-healthy",
        &format!("{}{}", harness.rust.contents, boolean_tuple_subject(false)),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the exact clause is satisfiable over the checked tuple positions"
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_068_installed_swapped_tuple_positions_are_falsified() {
    let twin = boolean_tuple_twin(
        "result = (present(amount) implies (value(amount)[0] implies value(amount)[1]))",
    );
    let harness = linked_harness(&twin, "check_boolean_tuple_option");
    let scratch = ScratchCrate::new(
        "ir1683-tuple-position-swapped-mutant",
        &format!("{}{}", harness.rust.contents, boolean_tuple_subject(true)),
        None,
    );
    let run = run_installed(&scratch, &harness);
    let counterexample = assert_two_phase_structure(&run, &harness, RESULT_CHECK);
    let playback = counterexample
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("vec![") && !line.contains("concrete_vals"))
        .map(|line| {
            line.trim_start_matches("vec![")
                .split(']')
                .next()
                .unwrap()
                .split(',')
                .map(|byte| byte.trim().parse::<u8>().expect("a playback byte"))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let [_, _, presence, first, second] = playback.as_slice() else {
        panic!("{counterexample}")
    };
    assert_eq!(presence, &[1]);
    assert_eq!(first, &[1]);
    assert_eq!(second, &[0]);
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani` after IR-1458 A1–A10"]
fn tc_068_installed_plain_tuple_parameter_claim_verifies() {
    let twin = plain_tuple_parameter_twin(false);
    let harness =
        linked_harness_with_parameters(&twin, "deposit_by_boolean_tuple", "amount to \"amount\"");
    let scratch = ScratchCrate::new(
        "ir1683-plain-tuple-parameter-healthy",
        &format!(
            "{}{}",
            harness.rust.contents,
            linked_plain_boolean_tuple_subject(false)
        ),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the plain tuple parameter clause is satisfied"
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani` after IR-1458 A1–A10"]
fn tc_068_installed_swapped_plain_tuple_parameter_is_falsified() {
    let twin = plain_tuple_parameter_twin(true);
    let harness =
        linked_harness_with_parameters(&twin, "deposit_by_boolean_tuple", "amount to \"amount\"");
    let scratch = ScratchCrate::new(
        "ir1683-plain-tuple-parameter-swapped-mutant",
        &format!(
            "{}{}",
            harness.rust.contents,
            linked_plain_boolean_tuple_subject(false)
        ),
        None,
    );
    let run = run_installed(&scratch, &harness);
    let counterexample = assert_two_phase_structure(&run, &harness, RESULT_CHECK);
    assert!(counterexample.contains("vec!["), "{counterexample}");
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani` after IR-1458 A1–A10"]
fn tc_068_installed_tuple_state_field_claim_verifies() {
    let twin = Twin::new().with_integer_tuple_balance();
    let harness = tuple_state_field_harness(&twin);
    let scratch = ScratchCrate::new(
        "ir1683-tuple-state-field-healthy",
        &format!("{}{}", harness.rust.contents, tuple_state_field_subject()),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the tuple field clause is satisfied"
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
#[ignore = "kani lane: run serially through `make kani` after IR-1458 A1–A10"]
fn tc_068_installed_swapped_tuple_state_field_is_falsified() {
    let twin = Twin::new()
        .with_integer_tuple_balance()
        .with_integer_tuple_balance_swapped();
    let harness = tuple_state_field_harness(&twin);
    let scratch = ScratchCrate::new(
        "ir1683-tuple-state-field-swapped-mutant",
        &format!("{}{}", harness.rust.contents, tuple_state_field_subject()),
        None,
    );
    let run = run_installed(&scratch, &harness);
    let counterexample = assert_two_phase_structure(&run, &harness, RESULT_CHECK);
    assert!(counterexample.contains("vec!["), "{counterexample}");
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_plain_tuple_parameter_projects_each_checked_position() {
    let twin = plain_boolean_tuple_twin(
        "result = ((amount[0] implies amount[1]) and self.balance >= pre(self.balance))",
    );
    let harness = try_linked_harness_with_parameters(
        &twin,
        "deposit_by_boolean_tuple",
        "amount to \"amount\"",
    )
    .unwrap_or_else(|refusal| panic!("plain tuple harness refusal: {refusal:?}"));
    assert!(harness
        .rust
        .contents
        .contains("parameter_amount_position_0_current"));
    assert!(harness
        .rust
        .contents
        .contains("parameter_amount_position_1_current"));
    let healthy = plain_boolean_tuple_subject(false);
    let mutant = plain_boolean_tuple_subject(true);
    assert_ne!(healthy, mutant);
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_linked_plain_tuple_parameter_harnesses_compile_for_bool_and_i32_members() {
    let boolean_twin = plain_tuple_parameter_twin(false);
    let boolean_harness = try_linked_harness_with_parameters(
        &boolean_twin,
        "deposit_by_boolean_tuple",
        "amount to \"amount\"",
    )
    .expect("the checked Boolean tuple links");
    host_compile_generated_harness(
        "ir1683-plain-bool-tuple-compile",
        &boolean_harness,
        &linked_plain_boolean_tuple_subject(false),
    );

    let integer_twin = Twin::with_bounded_amount_implication_condition(
        "result = ((amount[0] <= 1000 and amount[1] <= 1000) and self.balance >= pre(self.balance))",
    )
    .with_integer_tuple_amount();
    let integer_harness = try_linked_harness_with_parameters(
        &integer_twin,
        "deposit_by_integer_tuple",
        "amount to \"amount\"",
    )
    .expect("the checked bounded-integer tuple links");
    host_compile_generated_harness(
        "ir1683-plain-i32-tuple-compile",
        &integer_harness,
        &linked_integer_tuple_subject(),
    );
}

fn tuple_state_field_harness_source(twin: &Twin) -> String {
    tuple_state_field_harness(twin).rust.contents
}

fn tuple_state_field_harness(twin: &Twin) -> KaniV2ClauseObligationHarness {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = capture_recipe::bound_link::link_for(
        twin,
        "BalanceNeverDrops",
        &r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "TupleAccount" { balance to "balance"; audit to "audit"AUDIT_VIEW; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "TupleAccount::deposit" receiver "self" ();
}
"#
        .replace("AUDIT_VIEW", &twin.integer_field_view("audit")),
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    );
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: Some(link.as_link()),
        dependencies: None,
    };
    let result = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        records,
        ..
    } = result
    else {
        panic!("tuple field request refused: {:?}", result.records());
    };
    assert_eq!(v2_clause_harnesses.len(), 1, "{records:?}");
    v2_clause_harnesses.remove(0)
}

fn tuple_state_field_subject() -> &'static str {
    "\nextern crate self as filament_user_crate;\npub struct TupleAccount { pub balance: (i32, i32), pub audit: i64 }\nimpl TupleAccount { pub fn deposit(&mut self) {} }\n"
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_tuple_state_field_projects_each_checked_position() {
    let twin = Twin::new().with_integer_tuple_balance();
    let source = tuple_state_field_harness_source(&twin);
    assert!(source.contains("pre_balance_current . 0"), "{source}");
    assert!(source.contains("linked_state.balance.1"), "{source}");
    let (fsl, exact) = fsl_integer_tuple_field_projection([1, 0], false);
    assert!(fsl, "the lower tuple position exceeds the upper position");
    assert_eq!(fsl, exact);
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_tuple_state_field_wrong_position_is_detected_by_fsl_and_exact() {
    let mutant = Twin::new()
        .with_integer_tuple_balance()
        .with_integer_tuple_balance_swapped();
    let source = tuple_state_field_harness_source(&mutant);
    assert!(
        source.contains("post_balance_current . 1) >= i128 :: from (pre_balance_current . 0"),
        "{source}"
    );
    let (fsl, exact) = fsl_integer_tuple_field_projection([1, 0], true);
    assert!(
        !fsl,
        "the wrong-position mutant differs on asymmetric tuple values"
    );
    assert_eq!(fsl, exact);
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_tuple_state_field_i32_linked_harness_compiles() {
    let twin = Twin::new().with_integer_tuple_balance();
    let harness = tuple_state_field_harness(&twin);
    host_compile_generated_harness(
        "ir1683-state-i32-tuple-compile",
        &harness,
        tuple_state_field_subject(),
    );
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_fsl_tuple_projection_matches_exact_composite_slots() {
    for (first, second) in [(false, false), (false, true), (true, false), (true, true)] {
        let fsl_result = fsl_boolean_tuple_projection(first, second, true, false);
        assert_eq!(fsl_result, !first || second);
    }
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_fsl_plain_tuple_projection_matches_exact_composite_slots() {
    for (first, second) in [(false, false), (false, true), (true, false), (true, true)] {
        let fsl_result = fsl_boolean_tuple_projection(first, second, false, false);
        assert_eq!(fsl_result, !first || second);
    }
}

#[trace("FR-054-AC-24", "TC-068")]
#[test]
fn tc_068_fsl_swapped_tuple_projection_is_a_distinct_exact_mutant() {
    let (first, second) = (true, false);
    let healthy = fsl_boolean_tuple_projection(first, second, false, false);
    let swapped = fsl_boolean_tuple_projection(first, second, false, true);
    assert!(!healthy);
    assert!(swapped);
}

fn panic_text(panic: Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
        .unwrap_or_default()
}

#[trace("FR-054-AC-13", "TC-068")]
#[test]
fn tc_068_a_rewritten_option_operation_identity_is_refused_at_package_admission() {
    // Measured: rewriting the `present` application to `filament.op.option.some` on the wire is
    // refused by Contract IR admission (`UnknownOperation`), so that route cannot reach the lowering.
    let twin = option_twin(PRESENT);
    let panic = std::panic::catch_unwind(|| {
        super::kani_obligations_v2_control::rewrite_nodes(
            &twin,
            "BalanceNeverDrops",
            |_, _, _, node, _, _| {
                if node["body"]["operation"]["identity"] == "filament.op.option.present" {
                    node["body"]["operation"]["identity"] =
                        serde_json::json!("filament.op.option.some");
                    return true;
                }
                false
            },
        )
    })
    .expect_err("admission refuses the rewritten identity");
    assert!(panic_text(panic).contains("UnknownOperation"));
}

#[trace("TC-068")]
#[test]
fn tc_068_an_option_read_in_a_precondition_is_refused_generically() {
    // Measured: a precondition reading the option parameter reaches the lowering and is refused by
    // the generic `V2ClauseConditionNotRendered`. An invariant has no operation parameter, so
    // `present(self.amount)` is refused by the FSL checker (`ill_typed`, type-mismatch) and
    // `result = value(amount)` is ill-typed against the fixture's Boolean result (an
    // integer-vs-Boolean mismatch only, nothing about an integer result); integer-result and
    // option state field fixtures are not built (unowned, planner to assign).
    let pre = Twin::with_bounded_amount_implication_condition("present(amount)")
        .with_option_amount()
        .with_clause_head("pre BalanceNeverDrops using v on Bank::Account::deposit");
    assert!(matches!(
        negotiate_twin(&pre),
        Err(UnsupportedObligation::V2ClauseConditionNotRendered { .. })
    ));
    for twin in [
        Twin::with_bounded_amount_implication_condition("present(self.amount)")
            .with_option_amount()
            .with_clause_head("invariant BalanceNeverDrops using v on Bank::Account at current"),
        option_twin("result = value(amount)"),
    ] {
        let text = panic_text(
            std::panic::catch_unwind(|| twin.emitted_package("BalanceNeverDrops"))
                .expect_err("the checker refuses it"),
        );
        assert!(
            text.contains("ill_typed") || text.contains("missing_declaration (missing-name)"),
            "{text}"
        );
    }
}
