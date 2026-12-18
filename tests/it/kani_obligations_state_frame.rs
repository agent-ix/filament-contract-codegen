//! FR-015 (IR-412): one `state_clause` postcondition over one integer field becomes an
//! operation-contract Kani harness and a frame-effect Kani harness, both scoped to the clause's
//! operation.
//!
//! The package is hand-built in the shape FSL lowers `post Deposit ... { self.balance >=
//! pre(self.balance) }` to: a `postcondition` `state_clause` whose condition is one
//! `filament.op.integer.ge` over `record.project(deref(self), balance)` and `pre` of the same read,
//! anchored on the `deposit` operation whose frame modifies `balance` only. The framed object
//! declares its own fields, so IR admits the field reads without a domain package.
//!
//! The default lane measures the generated source, identity and refusals. The `kani` lane
//! (`#[ignore]` here, run serially by `make kani`, whose `kani_obligations` filter this module's
//! name matches) proves the harnesses with the installed backend: a healthy subject verifies,
//! each seeded defect is falsified for the intended property, and regenerating the frame from a
//! mutated package turns a green proof red.

use filament_contract_codegen as scalar_fixture_types;
#[path = "../state_frame_support/capture.rs"]
pub(crate) mod capture_recipe;
#[path = "../state_frame_support/model.rs"]
pub(crate) mod model;
#[path = "../state_frame_support/native_twin.rs"]
pub(crate) mod native_twin;
#[path = "../exact_scalar_support/package.rs"]
#[allow(clippy::duplicate_mod)]
mod package;
#[path = "../state_frame_support/subject.rs"]
// The Kani crates run every subject variant; the test binary executes only some natively.
#[allow(dead_code)]
pub(crate) mod subject;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    time::Duration,
};

use filament_contract_codegen::kani::run::user_source::{
    execute_kani_user_proof, KaniUserProofRequest,
};
use filament_contract_codegen::{
    derive_v2_clause_descriptor, generate_v2_clause_claim_map, generate_v2_clause_native_oracle,
    generate_v2_clause_oracle,
};
use filament_contract_codegen::{
    execute_kani_obligation, generate_state_frame_obligations, negotiate_kani_native_obligations,
    negotiate_kani_obligations, BoundNotResolvedCause, FrameReplay, FrameReplayError,
    InvalidObligationItem, KaniExecutionRequest, KaniInstallation, KaniObligationError,
    KaniObligationOutcome, KaniObligationRequest, KaniRunOutcome, ModuleSymbol,
    ObligationDisposition, ObligationItem, ObligationKind, ObligationRecord, PreStateFault,
    ProofDependencyKind, ProofDependencyRequest, ProofDependencyState, ProofExecutionState,
    ProofReadiness, ReplayE9Result, ReplaySettlement, ScopeMember, SelectedTargetMember,
    StateClauseReplay, StateComparison, StateFieldDomain, StateFrameHarness, StateFrameIdentity,
    StateFrameLoweringRefusal, StateFrameObligations, StateFrameProperty, StateFrameRefusal,
    StateFrameRequest, StateFrameRole, UnsupportedFrameEffect, UnsupportedObligation,
    MAX_OBLIGATION_ITEMS, MAX_OBLIGATION_UNWIND,
};
use filament_contract_codegen::{HarnessSymbol, StateFrameRecordError};
use filament_contract_model::{
    CheckedMemberType, CheckedNodeId, CheckedOccurrence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedTerm,
};
use filament_semantic_value::catalog::Category;
use fsl_package::ObligationIdentity;
use fsl_replay::{
    CallSiteRefusal, DisagreementCause, FiniteBound, FrameChange, FrameIdentityMismatch,
    Identifier, InconclusiveCause, Integer, OccurrenceKey, OperationSite, Origin, QualifiedName,
    ReplayRefusal, ReplayResult, ReplayResultVerdict as Verdict, ReplaySource, Role, TerminalValue,
    WitnessSettlement,
};
use ix_trace_rs::{implements, trace};
use native_twin::{
    playback_text, Invocation, Run, Tamper, Twin, CLAUSES, INVOCATION_DOCUMENT, PRE_DOCUMENT,
};
use package::{
    application, code_id, integer_division_definition, key, law, literal, member, mode_kv, op,
    op_full, parameter_body, reference, text_profile_definition, Bound, PackageBuilder, FUNCTION,
    T_BOOLEAN, T_INTEGER, T_TEXT,
};
use serde_json::{json, Value};

const OBJECT: u32 = 4001;
const REFERENCE: u32 = 4002;
const SELF: u32 = 4003;
const FRAME: u32 = 4004;
const ANCHOR: u32 = 4005;
const DEREF: u32 = 4006;
const OTHER: u32 = 4011;
const OTHER_OBJECT: u32 = 4012;
const RESULT: u32 = 4014;

const STATE_FIELDS: [&str; 2] = [model::FIELDS[0].0, model::FIELDS[1].0];
const SUBJECT_PATH: &str = "crate::subject::deposit";
const REQUEST_SUBJECT: &str = "crate::request::unrelated";

#[trace("FR-014-AC-38")]
#[test]
fn fsl_emitted_state_clause_derives_a_confirmed_field_backed_oracle() {
    let (package, clause) = Twin::new().emitted_package("BalanceNeverDrops");
    let generated = generate_v2_clause_oracle(&package, &clause)
        .expect("the admitted state clause condition is supported");
    assert_eq!(generated.descriptor.node_id, clause);
    assert_eq!(
        generated.provenance,
        filament_contract_codegen::OperationProvenance::IrConfirmed
    );
    assert!(generated.source.contains("pub fn oracle_"));
    assert!(generated.source.contains("order_numbers"));
    assert!(generated.source.contains("pre_balance"));
    assert!(generated.source.contains("current_balance"));
    assert_eq!(generated.descriptor.inputs.len(), 2);
    assert!(generated
        .descriptor
        .inputs
        .iter()
        .all(|input| input.lower == 0 && input.upper == 1000));
    assert_eq!(generated.source_map.len(), 1);
    let entry = &generated.source_map[0];
    assert_eq!(entry.node_id, clause);
    assert_eq!(entry.role, "oracle_evaluation");
    assert_eq!(entry.expected_consequents, Some(0));
    let line = generated
        .source
        .lines()
        .nth((entry.probe.line - 1) as usize)
        .unwrap();
    let start = (entry.probe.start_column - 1) as usize;
    let end = (entry.probe.end_column - 1) as usize;
    assert_eq!(&line[start..end], "pub");

    let scratch = super::scratch_crate::TemporaryDirectory::new("filament-v2-clause-oracle");
    fs::write(scratch.path.join("src/lib.rs"), format!(
        "{}\n#[test]\nfn clause_values() {{\n    use rt::{{Meter, ScalarLimits}};\n    let limits = ScalarLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000, work_units: 1000, result_units: 1000 }};\n    let mut meter = Meter::new(limits);\n    let current = rt::Integer::from(5i64);\n    let pre = rt::Integer::from(4i64);\n    assert!(matches!(oracle_clause(&current, projection_bytes: u64::MAX, &pre, &mut meter), Ok(rt::Outcome::Completed(true))));\n    let mut meter = Meter::new(limits);\n    assert!(matches!(oracle_clause(&pre, &current, &mut meter), Ok(rt::Outcome::Completed(false))));\n    let lower = rt::Integer::from(0i64);\n    let upper = rt::Integer::from(1000i64);\n    let mut meter = Meter::new(limits);\n    assert!(matches!(oracle_clause(&lower, &upper, &mut meter), Ok(rt::Outcome::Completed(false))));\n    let mut meter = Meter::new(limits);\n    assert!(matches!(oracle_clause(&upper, &lower, &mut meter), Ok(rt::Outcome::Completed(true))));\n    let mut meter = Meter::new(ScalarLimits {{ work_units: 0, ..limits }});\n    assert!(matches!(oracle_clause(&current, &pre, &mut meter), Ok(rt::Outcome::Incomplete(_))));\n}}\n",
        generated.source
    )).unwrap();
    super::scratch_crate::write_manifest(
        &scratch.path,
        &format!(
            "[package]\nname = \"generated-v2-clause\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
        ),
    );
    let build = super::scratch_crate::lock_agreement_build();
    let output = std::process::Command::new("cargo")
        .args(["test", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env("RUSTFLAGS", "-Dwarnings")
        .current_dir(&scratch.path)
        .output()
        .unwrap();
    drop(build);
    assert!(
        output.status.success(),
        "generated clause failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        super::scratch_crate::tests_ran(&String::from_utf8_lossy(&output.stdout)),
        "the generated crate ran no tests: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[trace("FR-014-AC-38")]
#[test]
fn clause_claim_map_carries_the_derived_descriptor_and_typed_disposition() {
    let (package, clause) = Twin::new().emitted_package("BalanceNeverDrops");
    let clause_body = &package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == clause)
        .unwrap()
        .body;
    let CheckedTerm::Application { arguments, .. } = clause_body else {
        panic!("state clause is an application");
    };
    let CheckedTerm::Reference {
        target: condition_node,
    } = &arguments[2]
    else {
        panic!("state clause names a condition node");
    };
    let condition_node = condition_node.clone();
    let map = generate_v2_clause_claim_map(&package, &clause);
    assert_eq!(map.source.name.as_ref(), package.name());
    assert_eq!(&map.source.lock, package.lock());
    assert_eq!(map.items.len(), 1);
    assert_eq!(map.items[0].node_id, clause);
    let filament_contract_codegen::ClaimDisposition::Generated(generated) = &map.items[0].result
    else {
        panic!("the clause claim was not generated");
    };
    assert_eq!(generated.descriptor.node_id, clause);
    assert_eq!(generated.descriptor.condition_node_id, Some(condition_node));
    assert_eq!(
        generated.descriptor.operation_identities,
        ["filament.op.integer.ge"]
    );
    assert_eq!(
        derive_v2_clause_descriptor(&package, &clause),
        Ok(generated.descriptor.clone())
    );
    assert_eq!(
        generated.provenance,
        filament_contract_codegen::OperationProvenance::IrConfirmed
    );
    let encoded = serde_json::to_value(&map).unwrap();
    assert_eq!(
        encoded["items"][0]["node_id"],
        serde_json::to_value(&clause).unwrap()
    );
    assert!(!encoded.to_string().contains("pub fn oracle_clause"));
    let non_clause = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "expression")
        .unwrap();
    let refused = generate_v2_clause_claim_map(&package, &non_clause.node_id);
    assert_eq!(refused.items.len(), 1);
    assert_eq!(refused.items[0].node_id, non_clause.node_id);
    assert!(matches!(
        refused.items[0].result,
        filament_contract_codegen::ClaimDisposition::Refused {
            refusal: filament_contract_codegen::V2ClauseRefusal::NotClause
        }
    ));
}

#[trace("FR-014-AC-38")]
#[test]
fn admitted_clause_refuses_non_clause_node() {
    let twin = Twin::new();
    let (package, _) = twin.emitted_package("BalanceNeverDrops");
    let non_clause = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "expression")
        .expect("an expression node");
    assert_eq!(
        generate_v2_clause_oracle(&package, &non_clause.node_id),
        Err(filament_contract_codegen::V2ClauseRefusal::NotClause),
    );
}

#[trace("FR-014-AC-38", "TC-024")]
#[test]
fn clause_oracle_refuses_a_clause_from_another_admitted_package() {
    let admitted = fixture(&Shape::HEALTHY);
    let foreign = fixture(&Shape {
        variant: 146,
        condition: Condition::InlineTrue,
        ..Shape::HEALTHY
    });
    assert!(!admitted
        .package
        .resolved_graph()
        .nodes
        .iter()
        .any(|node| node.node_id == foreign.clause));
    assert_eq!(
        generate_v2_clause_oracle(&admitted.package, &foreign.clause),
        Err(filament_contract_codegen::V2ClauseRefusal::NotClause)
    );
}

#[trace("FR-014-AC-38")]
#[test]
fn admitted_inline_clause_keeps_the_clause_identity() {
    let admitted = fixture(&Shape {
        variant: 146,
        condition: Condition::InlineTrue,
        ..Shape::HEALTHY
    });
    let generated = generate_v2_clause_oracle(&admitted.package, &admitted.clause)
        .expect("the admitted inline Boolean condition");
    assert_eq!(generated.descriptor.node_id, admitted.clause);
    assert_eq!(
        generated.provenance,
        filament_contract_codegen::OperationProvenance::IrConfirmed
    );
    assert!(generated.descriptor.inputs.is_empty());
    assert_eq!(generated.source_map[0].expected_consequents, Some(0));
    assert!(generated.descriptor.operation_identities.is_empty());
    assert!(generated.source.contains("pub fn oracle_clause() -> bool"));
    let scratch = super::scratch_crate::TemporaryDirectory::new("filament-v2-inline-clause");
    fs::write(
        scratch.path.join("src/lib.rs"),
        format!(
            "{}\n#[test]\nfn inline_condition() {{\n    assert!(oracle_clause());\n}}\n",
            generated.source
        ),
    )
    .unwrap();
    super::scratch_crate::write_manifest(
        &scratch.path,
        &format!(
            "[package]\nname = \"generated-v2-inline-clause\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
        ),
    );
    let build = super::scratch_crate::lock_agreement_build();
    let output = std::process::Command::new("cargo")
        .args(["test", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env("RUSTFLAGS", "-Dwarnings")
        .current_dir(&scratch.path)
        .output()
        .unwrap();
    drop(build);
    assert!(
        output.status.success(),
        "inline clause failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        super::scratch_crate::tests_ran(&String::from_utf8_lossy(&output.stdout)),
        "the generated crate ran no tests: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[trace("FR-014-AC-38")]
#[test]
fn fsl_emitted_pre_of_an_expression_is_refused() {
    let (package, clause) = Twin::with_balance_condition("self.balance >= pre(self.balance + 1)")
        .emitted_package("BalanceNeverDrops");
    assert_eq!(
        generate_v2_clause_oracle(&package, &clause),
        Err(filament_contract_codegen::V2ClauseRefusal::UnsupportedCondition),
    );
}

#[trace("FR-014-AC-38")]
#[test]
fn fsl_emitted_negated_clause_composes_the_boolean_oracle() {
    let (package, clause) =
        Twin::with_negated_balance_clause().emitted_package("BalanceNeverDrops");
    let generated = generate_v2_clause_oracle(&package, &clause)
        .expect("a FSL emitted negated clause condition");
    assert_eq!(generated.descriptor.node_id, clause);
    assert!(generated.source.contains("evaluate_boolean"));
    assert!(generated.source.contains("order_numbers"));
    assert_eq!(generated.source_map[0].expected_consequents, Some(0));
}

#[trace("FR-014-AC-38")]
#[test]
fn fsl_model_field_range_is_the_clause_input_range() {
    let (package, clause) =
        Twin::with_field_ranges((-5, 10), (50, 60)).emitted_package("BalanceNeverDrops");
    let generated = generate_v2_clause_oracle(&package, &clause)
        .expect("a clause over the selected balance field");
    assert_eq!(generated.descriptor.inputs.len(), 2);
    assert!(generated
        .descriptor
        .inputs
        .iter()
        .all(|input| (input.lower, input.upper) == (-5, 10)));
}

#[trace("FR-014-AC-38")]
#[test]
fn fsl_bounded_operation_parameter_becomes_a_clause_input() {
    let (package, clause) =
        Twin::with_bounded_other_condition().emitted_package("BalanceNeverDrops");
    let generated = generate_v2_clause_oracle(&package, &clause)
        .expect("a bounded operation parameter is supported");
    assert_eq!(generated.descriptor.node_id, clause);
    assert_eq!(generated.descriptor.inputs.len(), 2);
    assert!(generated
        .descriptor
        .inputs
        .iter()
        .any(|input| input.name == "parameter_other" && (input.lower, input.upper) == (0, 1000)));
    assert!(generated
        .descriptor
        .inputs
        .iter()
        .any(|input| input.name == "current_balance" && (input.lower, input.upper) == (0, 1000)));
    let scratch = super::scratch_crate::TemporaryDirectory::new("filament-v2-param-clause");
    fs::write(
        scratch.path.join("src/lib.rs"),
        format!(
            "{}\n#[test]\nfn parameter_values() {{\n    let five = rt::Integer::from(5i64);\n    let four = rt::Integer::from(4i64);\n    let limits = rt::ScalarLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000, work_units: 1000, result_units: 1000 }};\n    let mut meter = rt::Meter::new(limits);\n    assert!(matches!(oracle_clause(&five, projection_bytes: u64::MAX, &four, &mut meter), Ok(rt::Outcome::Completed(true))));\n    let mut meter = rt::Meter::new(limits);\n    assert!(matches!(oracle_clause(&four, &five, &mut meter), Ok(rt::Outcome::Completed(false))));\n}}\n",
            generated.source
        ),
    )
    .unwrap();
    super::scratch_crate::write_manifest(
        &scratch.path,
        &format!(
            "[package]\nname = \"generated-v2-param-clause\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
        ),
    );
    let build = super::scratch_crate::lock_agreement_build();
    let output = std::process::Command::new("cargo")
        .args(["test", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env("RUSTFLAGS", "-Dwarnings")
        .current_dir(&scratch.path)
        .output()
        .unwrap();
    drop(build);
    assert!(
        output.status.success(),
        "parameter clause failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        super::scratch_crate::tests_ran(&String::from_utf8_lossy(&output.stdout)),
        "the generated crate ran no tests: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

/// A result-only oracle reads the model result through its own input.
#[trace("FR-025-AC-11", "FR-025-AC-12", "TC-036")]
#[test]
fn fsl_result_binder_is_an_oracle_input() {
    let (package, clause) =
        Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("result-only oracle");
    let [result] = oracle.descriptor.inputs.as_slice() else {
        panic!("only the result is read");
    };
    assert_eq!(result.name, "result_result");
    assert_eq!((result.lower, result.upper), (0, 1000));
}

/// The native and general oracles retain the same result binding and its checked domain.
#[trace("FR-025-AC-11", "FR-025-AC-12", "TC-036")]
#[test]
fn native_tc_036_integer_result_predicate_uses_the_result_input() {
    let (package, clause) =
        Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
    let native = generate_v2_clause_native_oracle(&package, &clause).expect("native result oracle");
    let general = generate_v2_clause_oracle(&package, &clause).expect("general result oracle");
    assert_eq!(native.descriptor, general.descriptor);
    assert_eq!(native.descriptor.inputs[0].name, "result_result");
    assert!(native.source.contains("result_result"));
}

/// An unused result is absent from the oracle input list.
#[trace("FR-025-AC-11", "TC-036")]
#[test]
fn fsl_unused_result_is_not_an_oracle_input() {
    let (package, clause) =
        Twin::with_unused_bounded_result_postcondition().emitted_package("DepositParameter");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("parameter oracle");
    let [parameter] = oracle.descriptor.inputs.as_slice() else {
        panic!("only the referenced parameter is read");
    };
    assert_eq!(parameter.name, "parameter_other");
    assert_eq!((parameter.lower, parameter.upper), (0, 1000));
}

/// The oracle binds only the referenced operation parameter and result by their model names.
#[trace("FR-025-AC-11", "TC-036")]
#[test]
fn fsl_result_oracle_reads_the_referenced_parameter_and_result() {
    let (package, clause) =
        Twin::with_two_parameter_result_postcondition().emitted_package("ResultWithParameters");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("two-input oracle");
    assert_eq!(
        oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| input.name.as_str())
            .collect::<Vec<_>>(),
        ["parameter_other", "result_result"]
    );
}

/// The emitted Boolean result oracle reads the exact returned bit for both values.
#[trace("FR-025-AC-12", "FR-025-AC-13", "TC-036")]
#[test]
fn fsl_result_boolean_uses_the_same_subject_value_for_both_bits() {
    let (package, clause) =
        Twin::with_boolean_result_postcondition("result").emitted_package("DepositResult");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("Boolean result oracle");
    let [input] = oracle.descriptor.inputs.as_slice() else {
        panic!("one result read");
    };
    assert_eq!(input.name, "result_result");
    assert!(input.boolean);

    let directory = super::scratch_crate::TemporaryDirectory::new("ir948-boolean-result-oracle");
    fs::write(
        directory.path.join("src/main.rs"),
        format!(
            "mod emitted {{\n{}\npub fn check() {{ for returned in [false, true] {{ let actual = oracle_clause(returned); assert_eq!(actual, returned); let opposite = oracle_clause(!returned); assert_ne!(opposite, returned); }} }}\n}}\nfn main() {{ emitted::check(); }}\n",
            oracle.source
        ),
    )
    .expect("oracle runner");
    super::scratch_crate::write_manifest(
        &directory.path,
        &format!(
            "[package]\nname = \"generated-v2-boolean-result\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
        ),
    );
    super::scratch_crate::resolve_seeded_lock(&directory.path);
    let output = std::process::Command::new(env!("CARGO"))
        .args(["run", "--locked", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", directory.path.join("target"))
        .current_dir(&directory.path)
        .output()
        .expect("execute Boolean result oracle");
    assert!(
        output.status.success(),
        "Boolean result oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The Boolean result oracle binds the parameter and result as distinct Boolean values.
#[trace("FR-025-AC-11", "TC-036")]
#[test]
fn fsl_result_boolean_parameter_preserves_value_binding() {
    let (package, clause) =
        Twin::with_boolean_result_parameter_postcondition().emitted_package("DepositResult");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("Boolean operation oracle");
    let [parameter, result] = oracle.descriptor.inputs.as_slice() else {
        panic!("one Boolean parameter and the result");
    };
    assert_eq!(parameter.name, "parameter_other");
    assert_eq!(result.name, "result_result");
    assert!(parameter.boolean && result.boolean);
}

/// The oracle for an operation without a result reads only its operation parameter.
#[trace("FR-025-AC-11", "TC-036")]
#[test]
fn fsl_operation_without_a_result_reads_only_its_parameter() {
    let (package, clause) =
        Twin::with_bounded_amount_condition("amount < 1000").emitted_package("BalanceNeverDrops");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("parameter-only oracle");
    let [parameter] = oracle.descriptor.inputs.as_slice() else {
        panic!("only the operation parameter is read");
    };
    assert_eq!(parameter.name, "parameter_amount");
}

/// An unbounded selected result is refused before any scalar harness is exposed.
#[trace("FR-025-AC-12", "TC-036")]
#[test]
fn fsl_result_unbounded_refuses_without_a_scalar_harness() {
    let (package, clause) =
        Twin::with_unbounded_result_postcondition().emitted_package("DepositResult");
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseResultDomainUnsupported { node_id }
        } if node_id == &clause
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("unsupported result is accounted");
    };
    assert!(v2_clause_harnesses.is_empty());
}

/// A V2 precondition is selected by its checked clause node, draws the operation parameter
/// inside the model's bound, and emits its own cover-only harness with the exact clause oracle.
#[trace("TC-025")]
#[test]
fn fsl_parameter_precondition_is_a_separate_v2_cover_obligation() {
    let (package, clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("FSL precondition oracle");
    assert_eq!(oracle.descriptor.inputs.len(), 1);
    assert_eq!(oracle.descriptor.inputs[0].name, "parameter_other");
    assert_eq!(
        (
            oracle.descriptor.inputs[0].lower,
            oracle.descriptor.inputs[0].upper
        ),
        (0, 1000)
    );

    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    let [record] = outcome.records() else {
        panic!("one selected precondition");
    };
    assert!(matches!(
        record.disposition,
        ObligationDisposition::Supported { .. }
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the precondition is admitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one precondition harness");
    };
    assert_eq!(harness.identity.kind, ObligationKind::Precondition);
    assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
    assert!(!harness.rust.contents.contains("assert!("));
    assert!(harness.rust.contents.contains("parameter_other >= 0"));
    assert!(harness.rust.contents.contains("parameter_other <= 1000"));
    assert!(harness.rust.contents.contains(&oracle.source));
}

/// A selected model field supplies its declared domain to a V2 precondition draw.
#[trace("FR-015-AC-39", "TC-025")]
#[test]
fn fsl_precondition_draws_selected_own_field_domain() {
    let (package, clause) =
        Twin::with_balance_field_precondition().emitted_package("BalanceAboveFloor");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("admitted field oracle");
    let [field_input] = oracle.descriptor.inputs.as_slice() else {
        panic!("one field input");
    };
    assert_eq!(field_input.name, "current_balance");
    assert_eq!((field_input.lower, field_input.upper), (-5, 10));
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("admitted selected model object");
    let fields = package
        .model_object_fields(&object.node_id)
        .expect("selected model fields");
    let balance = fields.field("balance").expect("declared balance field");
    let source_field = field_input.state_field.as_ref().expect("field provenance");
    assert_eq!(source_field.declaring_node_id, *balance.declaring_node_id());
    assert_eq!(source_field.field_name, balance.name());

    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    assert!(matches!(
        outcome.records()[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the selected field precondition must emit: {outcome:?}");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one field precondition harness");
    };
    assert!(
        harness.identity.arguments.is_empty(),
        "self is not an operation parameter"
    );
    let [field] = harness.identity.state_fields.as_slice() else {
        panic!("one separately identified field draw");
    };
    assert_eq!(field.declaring_node_id, *balance.declaring_node_id());
    assert_eq!(field.field_name, "balance");
    assert_eq!(field.identifier, "current_balance");
    assert_eq!((field.minimum, field.maximum), (-5, 10));
    let record: Value = serde_json::from_str(&harness.record.contents).expect("persisted identity");
    assert_eq!(
        record["identity"]["stateFields"][0],
        json!({
            "declaringNodeId": balance.declaring_node_id(),
            "fieldName": "balance",
            "identifier": "current_balance",
            "minimum": -5,
            "maximum": 10,
        })
    );
    assert!(harness.rust.contents.contains("current_balance >= -5"));
    assert!(harness.rust.contents.contains("current_balance <= 10"));
    assert!(harness
        .rust
        .contents
        .contains("oracle_clause(&current_balance, &mut meter)"));
    assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
    assert!(harness.rust.contents.contains(&oracle.source));
}

/// Two source-authored operation parameters retain their distinct inclusive IR bounds and
/// checked argument order in a single V2 precondition harness.
#[trace("FR-015-AC-39", "TC-025")]
#[test]
fn fsl_two_parameter_precondition_draws_each_declared_domain() {
    let (package, clause) =
        Twin::with_two_bounded_parameter_precondition().emitted_package("TwoParameters");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("admitted FSL clause oracle");
    let inputs = oracle
        .descriptor
        .inputs
        .iter()
        .map(|input| (input.name.as_str(), input.lower, input.upper))
        .collect::<Vec<_>>();
    assert_eq!(
        inputs,
        [("parameter_offset", -5, 10), ("parameter_other", 0, 1000)]
    );

    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    assert!(matches!(
        outcome.records()[0].disposition,
        ObligationDisposition::Supported { .. }
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the two-parameter precondition must emit: {outcome:?}");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one precondition harness");
    };
    assert_eq!(harness.identity.kind, ObligationKind::Precondition);
    assert_eq!(
        harness
            .identity
            .arguments
            .iter()
            .map(|argument| (
                argument.identifier.as_str(),
                i128::from(argument.minimum),
                i128::from(argument.maximum)
            ))
            .collect::<Vec<_>>(),
        inputs,
    );
    assert!(harness.rust.contents.contains("parameter_other >= 0"));
    assert!(harness.rust.contents.contains("parameter_other <= 1000"));
    assert!(harness.rust.contents.contains("parameter_offset >= -5"));
    assert!(harness.rust.contents.contains("parameter_offset <= 10"));
    assert!(harness
        .rust
        .contents
        .contains("oracle_clause(&parameter_offset, &parameter_other, &mut meter)"));
    assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
    assert!(harness.rust.contents.contains(&oracle.source));
}

/// Adding a second parameter does not turn an unbounded or unrepresentable IR domain into
/// a caller-supplied bound or an emitted proof claim.
#[trace("FR-015-AC-39", "FR-015-AC-181", "TC-025")]
#[test]
fn fsl_two_parameter_precondition_refuses_unrenderable_domains() {
    for (twin, unbounded) in [
        (Twin::with_unbounded_second_parameter_precondition(), true),
        (Twin::with_wide_second_parameter_precondition(), false),
    ] {
        let (package, clause) = twin.emitted_package("TwoParameters");
        let outcome = negotiate(&[ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &crate::common::v2_claim::claim_for(&package, &clause),
            link: None,
            dependencies: None,
        }]);
        match &outcome.records()[0].disposition {
            ObligationDisposition::RequiresBound { unbounded_type } if unbounded => {
                assert!(package
                    .resolved_graph()
                    .nodes
                    .iter()
                    .any(|node| &node.node_id == unbounded_type
                        && &*node.node_tag == "scalar_type"
                        && &*node.semantic_form == "integer"));
            }
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseConditionNotRendered { node_id },
            } if !unbounded => assert_eq!(node_id, &clause),
            other => panic!("unexpected disposition for unbounded={unbounded}: {other:?}"),
        }
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("a well-formed unsupported item is accounted individually");
        };
        assert!(v2_clause_harnesses.is_empty());
    }
}

/// The public V2 request embeds the clause-identified FR-014 source for each supported
/// connective and comparison, keeping the FSL clause node as the oracle's identity.
#[trace("FR-015-AC-40", "TC-025")]
#[test]
fn fsl_v2_precondition_embeds_exact_referenced_clause_oracle() {
    for (condition, operation_identity) in [
        ("other < 1000 and other >= 0", "filament.op.boolean.and"),
        ("other < 1000 or other >= 0", "filament.op.boolean.or"),
        ("not (other < 1000)", "filament.op.boolean.not"),
        (
            "other < 1000 implies other >= 0",
            "filament.op.boolean.implies",
        ),
        ("(other < 1000) = (other >= 0)", "filament.op.boolean.eq"),
        ("(other < 1000) != (other >= 0)", "filament.op.boolean.ne"),
        ("other = other", "filament.op.integer.eq"),
        ("other != other", "filament.op.integer.ne"),
        ("other < 1000", "filament.op.integer.lt"),
        ("other <= 1000", "filament.op.integer.le"),
        ("other > 0", "filament.op.integer.gt"),
        ("other >= 0", "filament.op.integer.ge"),
    ] {
        let (package, clause) = Twin::with_bounded_other_precondition_condition(condition)
            .emitted_package("OtherBelowLimit");
        let oracle = generate_v2_clause_oracle(&package, &clause)
            .unwrap_or_else(|error| panic!("{condition}: {error:?}"));
        assert_eq!(oracle.descriptor.node_id, clause, "{condition}");
        assert!(oracle.descriptor.condition_node_id.is_some(), "{condition}");
        assert!(
            oracle
                .descriptor
                .operation_identities
                .iter()
                .any(|identity| identity == operation_identity),
            "{condition}: the expected operation was not derived"
        );
        let outcome = negotiate(&[ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &crate::common::v2_claim::claim_for(&package, &clause),
            link: None,
            dependencies: None,
        }]);
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("{condition}: the admitted clause must emit");
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("{condition}: one harness must emit");
        };
        assert_eq!(harness.identity.clause, clause, "{condition}");
        assert_eq!(harness.identity.kind, ObligationKind::Precondition);
        assert_eq!(
            harness
                .rust
                .contents
                .matches(oracle.source.as_str())
                .count(),
            1,
            "{condition}: the oracle source must appear byte-identically once"
        );
    }
}

/// A checked inline Boolean literal reaches the public harness path and carries the
/// clause-identified oracle source unchanged, including the zero-input direct-Boolean form.
#[trace("FR-015-AC-40", "TC-025")]
#[test]
fn inline_v2_precondition_embeds_exact_clause_oracle() {
    let admitted = fixture(&Shape {
        variant: 2302,
        clause: "precondition",
        condition: Condition::InlineTrue,
        ..Shape::HEALTHY
    });
    let oracle = generate_v2_clause_oracle(&admitted.package, &admitted.clause)
        .expect("the checked inline condition has a clause oracle");
    assert_eq!(oracle.descriptor.node_id, admitted.clause);
    assert_eq!(oracle.descriptor.condition_node_id, None);
    assert!(oracle.descriptor.operation_identities.is_empty());
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &admitted.package,
        clause: &admitted.clause,
        claim: &crate::common::v2_claim::claim_for(&admitted.package, &admitted.clause),
        link: None,
        dependencies: None,
    }]);
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the inline condition must emit a precondition harness");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one inline precondition harness");
    };
    assert_eq!(harness.identity.clause, admitted.clause);
    assert_eq!(harness.identity.kind, ObligationKind::Precondition);
    assert!(
        harness.rust.contents.contains("kani::cover!(outcome,"),
        "the direct Boolean oracle must be the cover condition"
    );
    assert!(!harness
        .rust
        .contents
        .contains("kani::cover!(matches!(outcome,"));
    assert_eq!(
        harness
            .rust
            .contents
            .matches(oracle.source.as_str())
            .count(),
        1,
        "the inline oracle source must appear byte-identically once"
    );
}

#[trace("FR-029-AC-11", "TC-040")]
#[test]
fn ordinary_v2_clause_cannot_settle_as_a_collection_totality_failure() {
    let (package, clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("ordinary V2 clause is emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one ordinary V2 clause harness");
    };
    assert!(harness.identity.collection_precondition.is_none());
    let transcript = format!(
        "/// Test generated for harness `{}::{}`\n/// Check for `assertion`: \"ordinary clause\"\nlet concrete_vals: Vec<Vec<u8>> = vec![];",
        harness.identity.module_symbol.as_str(),
        harness.identity.harness_symbol.as_str(),
    );
    let playback = filament_contract_codegen::parse_assertion_playback(
        &transcript,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        4096,
        0,
    )
    .expect("synthetic assertion parses");
    let error = filament_contract_codegen::settle_v2_collection_precondition_falsification(
        harness,
        &playback,
        filament_contract_codegen::WitnessDecodeLimits {
            bytes: 4096,
            values: 0,
        },
    )
    .expect_err("an ordinary clause cannot be treated as collection totality");
    assert_eq!(error.code, "cg_witness_not_collection_precondition");
}

/// A malformed declaration rejects the V2 request before any harness is exposed.
#[trace("FR-015-AC-22", "FR-015-AC-44", "TC-005", "TC-025")]
#[test]
fn v2_clause_census_refuses_invalid_declared_dependencies() {
    let (package, clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let required = ProofDependencyRequest {
        proof_id: "proof_a",
        kind: ProofDependencyKind::Required,
        state: ProofDependencyState::Passed,
        original_path: None,
        replacement_path: None,
    };
    let evaluate = |dependencies: &[ProofDependencyRequest<'_>]| {
        let item = [ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &crate::common::v2_claim::claim_for(&package, &clause),
            link: None,
            dependencies: Some(dependencies),
        }];
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &item,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            },
        )
        .expect("request shape")
    };
    let invalid = [
        (
            vec![ProofDependencyRequest {
                proof_id: "",
                ..required
            }],
            InvalidObligationItem::EmptyProofDependencyIdentity { index: 0 },
        ),
        (
            vec![required, required],
            InvalidObligationItem::DuplicateProofDependencyIdentity {
                index: 1,
                first_index: 0,
            },
        ),
        (
            vec![ProofDependencyRequest {
                state: ProofDependencyState::Assumed,
                ..required
            }],
            InvalidObligationItem::InconsistentProofDependency { index: 0 },
        ),
        (
            vec![ProofDependencyRequest {
                original_path: Some("crate::predicate"),
                ..required
            }],
            InvalidObligationItem::InconsistentProofDependency { index: 0 },
        ),
        (
            vec![ProofDependencyRequest {
                kind: ProofDependencyKind::Assumed,
                state: ProofDependencyState::Assumed,
                original_path: Some("crate::predicate"),
                ..required
            }],
            InvalidObligationItem::NonRequiredProofDependency { index: 0 },
        ),
    ];
    for (dependencies, expected) in invalid {
        let KaniObligationOutcome::Rejected { records } = evaluate(&dependencies) else {
            panic!("invalid V2 census must expose no harness");
        };
        assert!(matches!(
            &records[0].disposition,
            ObligationDisposition::InvalidRequest { reason } if reason == &expected
        ));
    }
}

/// The normalized census is part of the sealed identity while generation has no run verdict.
#[trace("FR-015-AC-25", "FR-015-AC-45", "TC-005", "TC-025")]
#[test]
fn v2_clause_census_is_order_independent_and_records_readiness() {
    let (package, clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let dependency = |proof_id, state| ProofDependencyRequest {
        proof_id,
        kind: ProofDependencyKind::Required,
        state,
        original_path: None,
        replacement_path: None,
    };
    let evaluate = |dependencies: &[ProofDependencyRequest<'_>]| {
        let item = [ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &crate::common::v2_claim::claim_for(&package, &clause),
            link: None,
            dependencies: Some(dependencies),
        }];
        let outcome = negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &item,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            },
        )
        .expect("request shape");
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("valid V2 census admits the clause");
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("one V2 clause harness");
        };
        harness.clone()
    };
    let passed = [
        dependency("proof_b", ProofDependencyState::Passed),
        dependency("proof_a", ProofDependencyState::Passed),
    ];
    let reversed = [passed[1], passed[0]];
    let ready = evaluate(&passed);
    let reordered = evaluate(&reversed);
    assert_eq!(ready, reordered);
    assert_eq!(ready.identity.readiness, ProofReadiness::Ready);
    assert_eq!(
        ready.identity.proof_execution_state,
        ProofExecutionState::NotRun
    );
    assert_eq!(ready.identity.dependencies[0].proof_id, "proof_a");
    assert_eq!(ready.identity.dependencies[1].proof_id, "proof_b");
    let persisted = |harness: &filament_contract_codegen::KaniV2ClauseObligationHarness| -> Value {
        serde_json::from_str(&harness.record.contents).expect("persisted V2 identity record")
    };
    let assert_census = |record: &Value, first_state: &str, readiness: &str| {
        assert_eq!(
            record["identity"]["dependencies"],
            json!([
                {"proofId": "proof_a", "kind": "required", "state": first_state, "sourceSite": null},
                {"proofId": "proof_b", "kind": "required", "state": "passed", "sourceSite": null}
            ])
        );
        assert_eq!(record["identity"]["readiness"], readiness);
        assert_eq!(record["identity"]["proofExecutionState"], "not_run");
    };
    let ready_record = persisted(&ready);
    let reordered_record = persisted(&reordered);
    assert_census(&ready_record, "passed", "ready");
    assert_census(&reordered_record, "passed", "ready");
    assert_eq!(ready_record, reordered_record);
    for state in [ProofDependencyState::Missing, ProofDependencyState::Failed] {
        let incomplete = evaluate(&[dependency("proof_a", state), passed[0]]);
        assert_eq!(incomplete.identity.readiness, ProofReadiness::Incomplete);
        assert_ne!(ready.identity, incomplete.identity);
        assert_ne!(ready.record.contents, incomplete.record.contents);
        assert_eq!(
            incomplete.identity.proof_execution_state,
            ProofExecutionState::NotRun
        );
        assert_census(
            &persisted(&incomplete),
            match state {
                ProofDependencyState::Missing => "missing",
                ProofDependencyState::Failed => "failed",
                _ => unreachable!("the loop names only incomplete states"),
            },
            "incomplete",
        );
    }
}

#[trace("FR-015-AC-125", "TC-025")]
#[test]
fn native_v2_precondition_keeps_original_parameter_bounds_and_ordering() {
    let (package, clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let native = generate_v2_clause_native_oracle(&package, &clause)
        .expect("the original checked ordering is native eligible");
    let general = generate_v2_clause_oracle(&package, &clause).unwrap();
    assert_eq!(native.descriptor, general.descriptor);
    assert_eq!(native.descriptor.inputs[0].lower, 0);
    assert_eq!(native.descriptor.inputs[0].upper, 1000);
    assert!(native
        .source
        .contains("nx::evaluate_native_integer_ordering"));
    assert!(native.source.contains("nx::NativeInteger::new"));
    assert!(native.native_integer_selection.is_some());
    syn::parse_file(&native.source).expect("rendered native oracle is valid Rust syntax");

    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the authentic clause request is well formed");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the native clause is emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one original native clause harness");
    };
    assert_eq!(
        harness.identity.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3)
    );
    assert_eq!(
        harness.identity.solver,
        filament_contract_codegen::KaniSolver::Cadical
    );
    assert_eq!(harness.identity.arguments[0].minimum, 0);
    assert_eq!(harness.identity.arguments[0].maximum, 1000);
    assert_eq!(
        harness.identity.integer_representation,
        filament_contract_codegen::ScalarIntegerRepresentation::Native
    );
    assert_eq!(
        harness.identity.native_integer_selection,
        native.native_integer_selection
    );
    assert!(harness.rust.contents.contains(&native.source));
    syn::parse_file(&harness.rust.contents)
        .expect("the native clause harness is valid Rust syntax");
}

/// The native proof oracle stops with a payload-free Copy kind; the general oracle is the control.
#[trace("TC-025", "FR-015-AC-145", "FR-015-AC-146")]
#[test]
fn native_clause_oracle_stop_is_a_payload_free_copy_kind() {
    let (package, clause) =
        Twin::with_bounded_amount_implication().emitted_package("BalanceNeverDrops");
    let native = generate_v2_clause_native_oracle(&package, &clause).expect("native eligible");
    let general = generate_v2_clause_oracle(&package, &clause).unwrap();
    syn::parse_file(&native.source).expect("native oracle is valid Rust");
    let stop = &native.source[native.source.find("pub enum ClauseStop").unwrap()..];
    let stop = &stop[..stop.find('}').unwrap()];
    assert!(!stop.contains('('), "no variant carries a payload: {stop}");
    assert!(native
        .source
        .contains("#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub enum ClauseStop"));
    assert!(native
        .source
        .contains("-> Result<bool, ClauseStop> {\n    value_"));
    assert!(!native.source.contains("ClauseStop::Runtime"));
    assert_eq!(
        native.source.matches("core::mem::forget(reason);").count(),
        2,
        "both the undefined and the refused payload are forgotten"
    );
    assert!(native.source.contains("map_err(|_| ClauseStop::Oracle)"));
    assert!(native.source.contains("core::mem::forget(record);"));
    assert!(native.source.contains("ClauseStop::IntegerOutOfDomain"));
    // Boolean equality on the native path is a generation-time fact plus the kernel.
    assert!(native
        .source
        .contains("rt::evaluate_native_boolean_equality(left, right, meter)"));
    assert!(native
        .source
        .contains("rt::Outcome::Completed(related) => rt::Outcome::Completed(related == true)"));
    assert!(!native.source.contains("check_equality"));
    assert!(general.source.contains("check_equality"));
    // Control: the general oracle keeps the full runtime outcome.
    assert!(general.source.contains("Runtime(rt::Outcome<bool>)"));
    assert!(general
        .source
        .contains("-> Result<rt::Outcome<bool>, ClauseStop>"));
}

/// The cover condition is read into a plain `bool` before the fat values are forgotten, each
/// forget appears once, and the cover stays the last statement of the proof body.
fn assert_forgets_between_cover_condition_and_cover(text: &str, forgotten: &[&str]) {
    let reached = text
        .find("let cover_reached: bool = ")
        .expect("the cover condition is read before the forgets");
    let cover = text
        .find("kani::cover!(cover_reached, ")
        .expect("the cover observes the local");
    assert_eq!(text.matches("kani::cover!(").count(), 1);
    for name in forgotten {
        let call = format!("core::mem::forget({name});");
        assert_eq!(text.matches(&call).count(), 1, "{call} appears once");
        let at = text.find(&call).unwrap();
        assert!(
            reached < at && at < cover,
            "{call} sits between the cover condition and the cover"
        );
    }
    let after = &text[cover..];
    let body_end = after.find(");\n").unwrap() + 3;
    assert!(
        after[body_end..].trim_start().starts_with('}'),
        "nothing follows the cover inside the proof body"
    );
    let assertion = text.rfind("assert!(").unwrap();
    assert!(assertion < reached, "every assertion precedes the forgets");
}

/// A linked native machine harness uses its checked predicate directly and keeps the final cover.
#[trace("TC-025", "FR-015-AC-143", "FR-015-AC-144")]
#[test]
fn linked_native_clause_harness_uses_no_fat_runtime_values() {
    let twin = Twin::with_bounded_amount_condition(
        "amount < 1000 implies (amount + 1 <= 1000 and self.balance >= 0)",
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_method_link(&twin);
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
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one harness");
    };
    let text = &harness.rust.contents;
    syn::parse_file(text).expect("valid Rust");
    assert!(!text.contains("core::mem::forget("));
    assert!(!text.contains("let mut meter"));
    assert!(!text.contains("rt::Outcome::Completed(true)"));
    assert!(text.rfind("assert!(").unwrap() < text.find("kani::cover!(").unwrap());
}

/// The general (non-native) harness keeps the full runtime outcome, which is not `Copy`, so it
/// forgets the outcome as well as the meter, before the cover and after its condition is read.
#[trace("TC-025", "FR-015-AC-143", "FR-015-AC-149")]
#[test]
fn general_clause_harness_forgets_the_outcome_and_the_meter_before_the_final_cover() {
    let (package, clause) = Twin::with_balance_invariant().emitted_package("BalanceNonnegative");
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one harness");
    };
    let text = &harness.rust.contents;
    syn::parse_file(text).expect("valid Rust");
    assert_forgets_between_cover_condition_and_cover(text, &["outcome", "meter"]);
    assert!(text.contains("rt::Outcome::Completed(true)"));
}

#[trace("FR-015-AC-126", "TC-025")]
#[test]
fn native_v2_postcondition_keeps_guarded_arithmetic_and_independent_expectation() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = ((amount < 1000 implies amount + 1 <= 1000) and self.balance >= 0)",
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_link(&twin, "deposit_by_amount_result");
    let oracle = generate_v2_clause_native_oracle(&package, &clause)
        .expect("the checked guarded arithmetic is native eligible");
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
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the original clause request is well formed");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("the native postcondition is emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one original postcondition harness: {v2_clause_harnesses:?}; {records:?}");
    };
    assert_eq!(harness.identity.kind, ObligationKind::Postcondition);
    assert_eq!(harness.identity.arguments[0].minimum, 0);
    assert_eq!(harness.identity.arguments[0].maximum, 1000);
    assert_eq!(
        harness.identity.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3)
    );
    assert_eq!(
        harness.identity.solver,
        filament_contract_codegen::KaniSolver::Cadical
    );
    assert_eq!(
        harness.identity.native_integer_selection,
        oracle.native_integer_selection
    );
    assert!(!harness.rust.contents.contains("_i128_i128"));
    assert!(harness
        .rust
        .contents
        .contains("the generated clause intermediates stay within their derived domains"));
    assert!(harness
        .rust
        .contents
        .contains("::filament_user_crate::Account::deposit_by_amount_result"));
    assert!(harness.rust.contents.contains("let expected ="));
    assert!(harness.rust.contents.contains("subject_result == expected"));
    assert!(harness.rust.contents.contains("post_balance_current"));
    syn::parse_file(&harness.rust.contents).expect("the native harness is valid Rust syntax");
}

#[trace(
    "FR-015-AC-119",
    "FR-015-AC-126",
    "FR-015-AC-174",
    "FR-015-AC-175",
    "FR-025-AC-13",
    "TC-025"
)]
#[test]
fn checked_rule_condition_calls_the_resolved_method() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = ((amount < 1000 implies amount + 1 <= 1000) and self.balance >= 0)",
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_link(&twin, "deposit_by_amount_result");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let rule = filament_contract_codegen::SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: filament_contract_codegen::CheckedRuleKind::Condition,
        typed_values: &[],
    };
    let item = rule.with_inputs(filament_contract_codegen::CheckedRuleInputs::Condition(
        filament_contract_codegen::CheckedClauseInputs {
            claim: &claim,
            link: Some(link.as_link()),
            dependencies: None,
        },
    ));
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("admitted linked state clause request");
    let Some(filament_contract_codegen::CheckedRuleHarness::Condition(harness)) =
        outcome.checked_rule_harness(0)
    else {
        panic!(
            "linked condition emits its own harness: {:?}",
            outcome.records()
        );
    };
    assert_eq!(harness.obligation, claim.obligation);
    assert_eq!(
        outcome.records()[0]
            .checked_rule
            .as_ref()
            .unwrap()
            .occurrence,
        claim.record.occurrence
    );
    let directory = super::scratch_crate::TemporaryDirectory::new("ir948-result-subject-control");
    for (result, should_pass) in [(true, true), (false, false)] {
        let stub = format!(
            "extern crate self as kani;\npub fn any<T: Default>() -> T {{ T::default() }}\npub fn assume(condition: bool) {{ assert!(condition); }}\n#[macro_export]\nmacro_rules! cover {{ ($condition:expr, $message:expr) => {{ let _ = ($condition, $message); }}; }}\npub struct Account {{ pub balance: i64, pub audit: i64 }}\nimpl Account {{ pub fn deposit_by_amount_result(&mut self, _: i64) -> bool {{ {result} }} }}\n"
        );
        let source = format!(
            "extern crate self as filament_user_crate;\n{stub}{}",
            harness
                .rust
                .contents
                .replace("#[kani::proof]", "#[test]")
                .replace("#[cfg(kani)]", "")
        );
        fs::write(directory.path.join("proof.rs"), source).expect("generated proof source");
        let compile = std::process::Command::new("rustc")
            .args(["--edition=2021", "--test", "proof.rs", "-o", "proof"])
            .current_dir(&directory.path)
            .output()
            .expect("compile the generated proof body");
        assert!(
            compile.status.success(),
            "{}",
            String::from_utf8_lossy(&compile.stderr)
        );
        let output = std::process::Command::new(directory.path.join("proof"))
            .arg("--test-threads=4")
            .output()
            .expect("execute generated proof without Kani");
        assert_eq!(
            output.status.success(),
            should_pass,
            "produced result {result}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if !should_pass {
            assert!(
                String::from_utf8_lossy(&output.stdout).contains(
                    "the produced V2 Boolean result agrees with the independent checked condition"
                ),
                "the subject mutant must fail the generated independent assertion: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[trace("FR-015-AC-189")]
#[test]
fn ordinary_rule_refuses_crossed_typed_views_and_lowers_an_unrelated_sibling() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleInputs, CheckedRuleKind, EnumValueView,
        ObligationDisposition, SelectedCheckedRule, TypedValueKind, TypedValueSelection,
        TypedValueSlot, TypedValueView, TypedValueViewRefusal, UnsupportedObligation,
    };

    let names = ["First", "Second"];
    let declarations = names.map(|name| (name, "deposit", "balance"));
    let twin = Twin::build(&model::GRANTED, &declarations, 0);
    let (package, clause) = twin.emitted_package(names[0]);
    let links = names.map(|name| checked_rule_deposit_link(&twin, name));
    let claims = links.each_ref().map(|link| {
        let origin = link.bound.item.origin();
        let mut claim = crate::common::v2_claim::claim_for(&package, &clause);
        claim.record.occurrence.role =
            filament_contract_model::CheckedOccurrenceRole::from_wire(origin.role().as_str())
                .unwrap();
        claim.record.occurrence.ordinal = origin.ordinal();
        claim
    });
    assert_ne!(claims[0].record.occurrence, claims[1].record.occurrence);
    let selection = TypedValueSelection {
        package: filament_contract_model::ContractSourceV1 {
            name: package.name().into(),
            lock: package.lock().clone(),
        },
        occurrence: claims[0].record.occurrence.clone(),
        slot: TypedValueSlot::Parameter {
            operation: clause.clone(),
            position: 0,
            name: "not-a-selected-parameter".to_owned(),
        },
    };
    let mut wrong_package = selection.clone();
    wrong_package.package.name = "another-package".into();
    let mut wrong_occurrence = selection.clone();
    wrong_occurrence.occurrence = claims[1].record.occurrence.clone();
    for (selection, expected) in [
        (wrong_package, TypedValueViewRefusal::SelectionMismatch),
        (wrong_occurrence, TypedValueViewRefusal::SelectionMismatch),
        (selection, TypedValueViewRefusal::SlotMismatch),
    ] {
        for kind in [
            TypedValueKind::Boolean,
            TypedValueKind::Integer {
                minimum: 0,
                maximum: 1,
            },
            TypedValueKind::Enum(EnumValueView {
                declaration: clause.clone(),
                ordered: false,
                members: Vec::new(),
                mappings: Vec::new(),
            }),
        ] {
            let views = [TypedValueView {
                selection: selection.clone(),
                kind,
            }];
            let selected_item = |index: usize, typed_values| {
                SelectedCheckedRule {
                    package: &package,
                    occurrence: &claims[index].record.occurrence,
                    name: names[index],
                    kind: CheckedRuleKind::Condition,
                    typed_values,
                }
                .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
                    claim: &claims[index],
                    link: Some(links[index].as_link()),
                    dependencies: None,
                }))
            };
            let outcome = negotiate_kani_native_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::common::proof_ceilings::proof_ceilings(),
                    items: &[selected_item(0, &views), selected_item(1, &[])],
                    unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
                },
            )
            .expect("crossed typed authority is a per-item refusal");
            assert!(
                matches!(
                    &outcome.records()[0].disposition,
                    ObligationDisposition::Unsupported {
                        reason: UnsupportedObligation::TypedValueView { reason, .. }
                    } if *reason == expected
                ),
                "{:?}",
                outcome.records()[0]
            );
            assert!(
                matches!(
                    &outcome.records()[1].disposition,
                    ObligationDisposition::Supported { .. }
                ),
                "{:?}",
                outcome.records()[1]
            );
        }
    }
}

#[trace(
    "FR-015-AC-174",
    "FR-015-AC-175",
    "FR-015-AC-176",
    "FR-015-AC-177",
    "TC-025"
)]
#[test]
fn checked_rule_frame_record_and_named_refusals_preserve_selection() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
        GenerationContext, SelectedCheckedRule,
    };
    use filament_contract_model::{CheckedTraversalBudgetError, NativeJoinBudget};
    use filament_exact::{Cancel, CancelCause};

    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = checked_rule_deposit_link(&twin, "BalanceNeverDrops");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let selection = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Record,
        typed_values: &[],
    };
    let record = CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    });
    let frame = SelectedCheckedRule {
        kind: CheckedRuleKind::Frame,
        ..selection
    };
    let frame_obligation = ObligationIdentity::new(
        crate::common::v2_claim::resolved_key(&package, &clause),
        None,
        1,
    );
    let unsupported = SelectedCheckedRule {
        kind: CheckedRuleKind::Unsupported,
        name: "UnloweredRule",
        ..selection
    };
    let invariant = SelectedCheckedRule {
        kind: CheckedRuleKind::Invariant,
        name: "TransitionInvariant",
        ..selection
    };
    let items = [
        frame.with_inputs(CheckedRuleInputs::Frame {
            obligation: &frame_obligation,
            link: link.as_link(),
        }),
        ObligationItem::CheckedRule(unsupported),
        selection.with_inputs(record),
        ObligationItem::CheckedRule(invariant),
        frame.with_inputs(record),
    ];
    let request = KaniObligationRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings(),
        items: &items,
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &request,
    )
    .expect("checked rule request");
    let Some(CheckedRuleHarness::Frame(frame)) = outcome.checked_rule_harness(0) else {
        panic!(
            "frame needs its selected role and link: {:?}",
            outcome.records()[0]
        );
    };
    let Some(CheckedRuleHarness::Record(record)) = outcome.checked_rule_harness(2) else {
        panic!(
            "record needs its admitted field reads: {:?}",
            outcome.records()[2]
        );
    };
    assert_eq!(frame.identity.obligation, frame_obligation);
    assert_eq!(record.obligation, claim.obligation);
    for source in [&frame.rust.contents, &record.rust.contents] {
        assert!(source.contains("::filament_user_crate::Account::deposit"));
    }
    assert!(matches!(
        &outcome.records()[1].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CheckedRule { name, occurrence, .. }
        } if name == "UnloweredRule" && occurrence.as_ref() == selection.occurrence
    ));
    assert!(matches!(
        &outcome.records()[3].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::InvariantTransition { name, occurrence }
        } if name == "TransitionInvariant" && occurrence.as_ref() == selection.occurrence
    ));
    assert!(matches!(
        &outcome.records()[4].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CheckedRule {
                kind: CheckedRuleKind::Frame,
                ..
            }
        }
    ));
    for index in [1, 3, 4] {
        assert!(outcome.checked_rule_harness(index).is_none());
    }

    let no_link = [
        selection.with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
            claim: &claim,
            link: None,
            dependencies: None,
        })),
    ];
    let refused = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            items: &no_link,
            ..request
        },
    )
    .expect("a missing link is a per-rule refusal");
    assert!(matches!(
        &refused.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::RuleFunction { .. }
        }
    ));
    assert!(refused.checked_rule_harness(0).is_none());

    // The first admission spends one unit. The checked source selection uses the same ledger.
    let mut budget = NativeJoinBudget::new(1, 4096);
    let cancel = Cancel::new();
    let result =
        negotiate_kani_obligations(&mut GenerationContext::new(&mut budget, &cancel), &request);
    assert!(matches!(
        result,
        Err(KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted {
            locus, ..
        })) if locus.form == "select Kani rule source occurrence"
    ));
    let mut budget = NativeJoinBudget::new(4096, 4096);
    cancel.cancel(CancelCause::Requested);
    let result =
        negotiate_kani_obligations(&mut GenerationContext::new(&mut budget, &cancel), &request);
    assert!(matches!(
        result,
        Err(KaniObligationError::Stopped(
            CheckedTraversalBudgetError::Cancelled {
                cause: CancelCause::Requested,
                ..
            }
        ))
    ));
}

#[trace("FR-015-AC-175", "FR-015-AC-177", "TC-025")]
#[test]
fn checked_rule_inherited_frame_owner_preserves_the_callers_first_stop() {
    use filament_contract_codegen::{
        CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, GenerationContext,
        SelectedCheckedRule,
    };
    use filament_contract_model::{
        CheckedTraversalBudgetError, NativeJoinBudget, NativeJoinChargeKind, NativeJoinLocusSource,
    };
    use filament_exact::{Cancel, CancelCause};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, OnceLock,
    };

    let twin = Twin::new().with_two_level_inherited_fields();
    let name = "BalanceNeverDrops";
    let (package, clause) = twin.emitted_package(name);
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let link = checked_rule_deposit_link(&twin, name);
    let obligation = ObligationIdentity::new(
        crate::common::v2_claim::resolved_key(&package, &clause),
        None,
        1,
    );
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name,
        kind: CheckedRuleKind::Frame,
        typed_values: &[],
    }
    .with_inputs(CheckedRuleInputs::Frame {
        obligation: &obligation,
        link: link.as_link(),
    });
    let request = KaniObligationRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings(),
        items: &[item],
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    let run = |limit, cancel: &Cancel| {
        let mut budget = NativeJoinBudget::new(limit, 1_000_000);
        let result = negotiate_kani_native_obligations(
            &mut GenerationContext::new(&mut budget, cancel),
            &request,
        );
        (result, budget)
    };
    let live = Cancel::new();
    let (_, complete) = run(16_000_000, &live);
    let exact = complete.consumed().work;
    let (outcome, ledger) = run(exact, &live);
    let outcome = outcome.expect("exact original work allowance");
    assert_eq!(ledger.consumed(), complete.consumed());
    let Some(CheckedRuleHarness::Frame(frame)) = outcome.checked_rule_harness(0) else {
        panic!("expected inherited frame harness: {:?}", outcome.records());
    };
    assert_eq!(
        frame.identity.property,
        StateFrameProperty::Frame {
            granted: vec!["balance".into()],
            checked: vec!["audit".into()]
        }
    );

    // Locate the first owner-reader charge without freezing the preceding graph traversal cost.
    let mut low = 0;
    let mut high = exact;
    while low < high {
        let middle = low + (high - low) / 2;
        let (result, _) = run(middle, &live);
        if matches!(result, Err(KaniObligationError::Stopped(
            CheckedTraversalBudgetError::Exhausted { locus, .. }
        )) if matches!(locus.form,
            "classify Kani obligation" | "select Kani rule source occurrence"
            | "index Kani source occurrence" | "lower checked Kani frame"
            | "traverse Kani state frame" | "index Kani state frame node"
        )) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    let (first, _) = run(low, &live);
    let Err(KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted {
        denied,
        paid,
        locus,
        ..
    })) = first
    else {
        panic!("expected an inherited owner denial, got {first:?}")
    };
    assert_eq!(locus.source, NativeJoinLocusSource::PreparationOutput(0));
    assert_eq!(locus.form, "resolve Kani inherited frame owner");
    assert_eq!(denied.kind, NativeJoinChargeKind::Work);
    let one_short = paid.work + u64::try_from(denied.amount).unwrap() - 1;

    let polls = Arc::new(AtomicUsize::new(0));
    let observing = Cancel::observing({
        let polls = polls.clone();
        move || {
            polls.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (short, ledger) = run(one_short, &observing);
    assert!(
        matches!(short, Err(KaniObligationError::Stopped(stop))
            if stop == CheckedTraversalBudgetError::Exhausted { denied, bound: one_short, paid, locus }
        ),
        "{short:?}"
    );
    assert_eq!(ledger.consumed(), paid);
    assert_eq!(ledger.first_unpaid(), Some(denied));
    assert_eq!(ledger.first_unpaid_locus(), Some(locus));

    let stop_poll = polls.load(Ordering::Relaxed);
    assert!(stop_poll > 0);
    polls.store(0, Ordering::Relaxed);
    let handle = Arc::new(OnceLock::<Cancel>::new());
    let weak_handle = Arc::downgrade(&handle);
    let cancel = Cancel::observing(move || {
        if polls.fetch_add(1, Ordering::Relaxed) + 1 == stop_poll {
            weak_handle
                .upgrade()
                .unwrap()
                .get()
                .unwrap()
                .cancel(CancelCause::Requested);
        }
    });
    assert!(handle.set(cancel.clone()).is_ok());
    let (cancelled, ledger) = run(16_000_000, &cancel);
    assert!(
        matches!(cancelled, Err(KaniObligationError::Stopped(stop))
            if stop == CheckedTraversalBudgetError::Cancelled { cause: CancelCause::Requested, paid, locus }
        ),
        "{cancelled:?}"
    );
    assert_eq!(ledger.consumed(), paid);
    assert_eq!(ledger.first_unpaid(), None);
}

fn checked_rule_deposit_link(
    twin: &Twin,
    name: &str,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    capture_recipe::bound_link::link_for(
        twin,
        name,
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
}
"#,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    )
}

#[trace("FR-015-AC-175", "TC-025")]
#[test]
fn checked_rule_clause_identity_unifies_request_forms_and_separates_occurrences() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
        SelectedCheckedRule,
    };
    let names = ["First", "Second"];
    let declarations = names.map(|name| (name, "deposit", "balance"));
    let twin = Twin::build(&model::GRANTED, &declarations, 0);
    let (package, clause) = twin.emitted_package(names[0]);
    let links = names.map(|name| checked_rule_deposit_link(&twin, name));
    let claims = links.each_ref().map(|link| {
        let origin = link.bound.item.origin();
        let mut claim = crate::common::v2_claim::claim_for(&package, &clause);
        claim.record.occurrence.role =
            filament_contract_model::CheckedOccurrenceRole::from_wire(origin.role().as_str())
                .unwrap();
        claim.record.occurrence.ordinal = origin.ordinal();
        claim
    });
    assert_ne!(claims[0].record.occurrence, claims[1].record.occurrence);
    let bound = |index: usize| {
        SelectedCheckedRule {
            package: &package,
            occurrence: &claims[index].record.occurrence,
            name: names[index],
            kind: CheckedRuleKind::Condition,
            typed_values: &[],
        }
        .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
            claim: &claims[index],
            link: Some(links[index].as_link()),
            dependencies: None,
        }))
    };
    let legacy = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &claims[0],
        link: Some(links[0].as_link()),
        dependencies: None,
    };
    let generate = |items: &[ObligationItem<'_>]| {
        negotiate_kani_native_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
        )
        .expect("the clause requests settle")
    };
    for items in [[legacy, bound(0)], [bound(0), legacy]] {
        let duplicate = generate(&items);
        assert!(matches!(&duplicate, KaniObligationOutcome::Rejected { .. }));
        assert!(matches!(
            duplicate.records()[1].disposition,
            ObligationDisposition::InvalidRequest {
                reason: InvalidObligationItem::DuplicateItem { first_index: 0 }
            }
        ));
    }
    let distinct = generate(&[bound(0), bound(1)]);
    let (Some(CheckedRuleHarness::Condition(first)), Some(CheckedRuleHarness::Condition(second))) = (
        distinct.checked_rule_harness(0),
        distinct.checked_rule_harness(1),
    ) else {
        panic!(
            "each supported occurrence retains its harness: {:?}",
            distinct.records()
        );
    };
    assert_eq!(first.identity.clause, second.identity.clause);
    assert_ne!(first.identity.module_symbol, second.identity.module_symbol);
    assert_ne!(first.rust.path, second.rust.path);
    assert_ne!(first.record.path, second.record.path);
}

#[trace("FR-015-AC-177", "TC-025")]
#[test]
fn checked_rule_clause_observes_cancellation_during_lowering() {
    use filament_contract_codegen::{
        negotiate_kani_obligations_with_decider, CheckedClauseInputs, CheckedRuleInputs,
        CheckedRuleKind, ClauseFeatures, Decision, GenerationContext, IntegerRoute,
        SelectedCheckedRule, TractabilityDecider,
    };
    use filament_contract_model::{
        CheckedTraversalBudgetError, NativeJoinBudget, NativeJoinLocusSource,
    };
    use filament_exact::{Cancel, CancelCause};

    struct CancelAfterLowering<'a>(&'a Cancel);
    impl TractabilityDecider for CancelAfterLowering<'_> {
        fn decide(&self, _: &ClauseFeatures) -> Decision {
            self.0.cancel(CancelCause::Requested);
            Decision::Run
        }
    }

    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = checked_rule_deposit_link(&twin, "BalanceNeverDrops");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Condition,
        typed_values: &[],
    }
    .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let mut budget = NativeJoinBudget::new(16_000_000, 1_000_000);
    let cancel = Cancel::new();
    let result = negotiate_kani_obligations_with_decider(
        &mut GenerationContext::new(&mut budget, &cancel),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        &CancelAfterLowering(&cancel),
        IntegerRoute::Native,
    );
    assert!(
        matches!(
            result,
            Err(KaniObligationError::Stopped(CheckedTraversalBudgetError::Cancelled {
                cause: CancelCause::Requested, locus, paid,
            })) if locus.source == NativeJoinLocusSource::PreparationOutput(0)
                && locus.form == "lower Kani clause" && paid.work > 1
        ),
        "{result:?}"
    );
}

/// Decode only the actual helper-mutant playback against its healthy sealed source and record.
pub(super) fn decode_native_v2_helper_mutant_playback() {
    let path = |name| {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("explicit {name} required")))
    };
    let twin = Twin::with_bounded_amount_condition(
        "amount < 1000 implies (amount + 1 <= 1000 and self.balance >= 0)",
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_method_link(&twin);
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
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the original clause request is well formed");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the native postcondition is emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one original postcondition harness");
    };
    assert!(fs::read_to_string(path("IR705_HELPER_HEALTHY_SOURCE"))
        .unwrap()
        .contains(&harness.rust.contents));
    assert_eq!(
        fs::read(path("IR705_HELPER_HEALTHY_RECORD")).unwrap(),
        harness.record.contents.as_bytes()
    );
    let transcript = fs::read_to_string(path("IR705_HELPER_COUNTEREXAMPLE")).unwrap();
    let limits = filament_contract_codegen::WitnessDecodeLimits {
        bytes: 1024 * 1024,
        values: harness.identity.state_fields.len() + harness.identity.arguments.len(),
    };
    let playback = filament_contract_codegen::parse_assertion_playback(
        &transcript,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("actual backend playback parses once");
    let decoded =
        filament_contract_codegen::decode_v2_clause_falsification(harness, &playback, limits)
            .expect("actual playback joins the original sealed harness");
    let [.., (name, fsl_replay::WitnessValue::Integer(amount))] = decoded.as_slice() else {
        panic!("the linked receiver draws followed by the integer parameter: {decoded:?}");
    };
    assert_eq!(name, &harness.identity.arguments[0].identifier);
    assert!((0..=1000).contains(amount));
    let receipt = json!([{ "identifier": name, "type": "integer", "value": amount.to_string() }]);
    fs::write(
        path("IR705_HELPER_DECODED_WITNESS"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
}

#[trace("FR-016-AC-2", "TC-026")]
#[test]
fn native_v2_decoder_enforces_original_inclusive_bounds() {
    let twin = Twin::with_bounded_amount_condition("self.balance >= amount");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_method_link(&twin);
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
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("native clause emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one harness");
    };
    let [argument] = harness.identity.arguments.as_slice() else {
        panic!("one parameter");
    };
    let [first, second] = harness.identity.state_fields.as_slice() else {
        panic!("the linked receiver's model fields");
    };
    assert_eq!((argument.minimum, argument.maximum), (0, 1000));
    // These hand-built bytes test only the parser and cannot count as Kani proof evidence.
    let decode = |value: i64| {
        let bytes = [0_i64, 0, value]
            .map(|value| {
                let bytes = value.to_le_bytes().map(|byte| byte.to_string()).join(", ");
                format!("        // {value}\n        vec![{bytes}],\n")
            })
            .concat();
        let transcript = format!(
            "/// Test generated for harness `{}::{}`\n\
/// Check for `assertion`: \"synthetic domain decoder control\"\n\
#[test]\n\
fn kani_concrete_playback_synthetic() {{\n\
    let concrete_vals: Vec<Vec<u8>> = vec![\n\
{bytes}\n\
    ];\n\
    kani::concrete_playback_run(concrete_vals, synthetic);\n\
}}\n",
            harness.identity.module_symbol, harness.identity.harness_symbol,
        );
        let limits = filament_contract_codegen::WitnessDecodeLimits {
            bytes: 4096,
            values: 3,
        };
        let playback = filament_contract_codegen::parse_assertion_playback(
            &transcript,
            harness.identity.harness_symbol.as_str(),
            harness.identity.module_symbol.as_str(),
            limits.bytes,
            limits.values,
        )
        .expect("synthetic assertion parses once");
        filament_contract_codegen::decode_v2_clause_falsification(harness, &playback, limits)
    };
    for value in [0_i64, 1000] {
        let decoded = decode(value).expect("inclusive endpoint decoded");
        assert_eq!(
            decoded,
            vec![
                (
                    first.identifier.clone(),
                    fsl_replay::WitnessValue::Integer(0)
                ),
                (
                    second.identifier.clone(),
                    fsl_replay::WitnessValue::Integer(0)
                ),
                (
                    argument.identifier.clone(),
                    fsl_replay::WitnessValue::Integer(i128::from(value))
                ),
            ]
        );
    }
    for value in [-1_i64, 1001] {
        let refusal = decode(value).expect_err("outside the checked domain");
        assert_eq!(refusal.code, "cg_witness_out_of_domain");
    }
}

#[trace("FR-015-AC-126", "TC-025")]
#[test]
fn native_v2_postcondition_oracle_typechecks_with_direct_dependencies() {
    let twin = Twin::with_bounded_amount_condition("self.balance >= amount");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_method_link(&twin);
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
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("native clause emitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one harness");
    };
    let directory = super::scratch_crate::TemporaryDirectory::new("ir705-native-v2-typecheck");
    fs::create_dir_all(directory.path.join("src")).unwrap();
    write_v2_precondition_fixture(&directory.path, harness);
    super::scratch_crate::resolve_seeded_lock(&directory.path);
    let output = std::process::Command::new("cargo")
        .args(["check", "--locked", "--offline", "--lib", "--quiet"])
        .env(
            "CARGO_TARGET_DIR",
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
        )
        .current_dir(&directory.path)
        .output()
        .expect("typecheck generated native oracle");
    assert!(
        output.status.success(),
        "generated native oracle did not typecheck: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(harness.rust.contents.matches("#[kani::proof]").count(), 1);
    assert_eq!(harness.rust.contents.matches("#[cfg(kani)]").count(), 1);
    let stubs = r#"extern crate self as kani;
extern crate self as filament_user_crate;
pub fn any<T: Default>() -> T { T::default() }
pub fn assume(_: bool) {}
#[macro_export]
macro_rules! cover { ($condition:expr, $message:expr) => { let _ = ($condition, $message); }; }
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account { pub fn deposit_by_amount(&mut self, amount: i64) { self.balance = amount; } }
"#;
    let source = format!(
        "{stubs}{}",
        harness
            .rust
            .contents
            .replace("#[kani::proof]", "#[test]")
            .replace("#[cfg(kani)]", "")
    );
    fs::write(directory.path.join("src/lib.rs"), source).expect("active proof body");
    let output = std::process::Command::new("cargo")
        .args(["check", "--locked", "--offline", "--tests", "--quiet"])
        .env("RUSTFLAGS", "-Dwarnings")
        .env(
            "CARGO_TARGET_DIR",
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
        )
        .current_dir(&directory.path)
        .output()
        .expect("typecheck the generated native V2 proof body");
    assert!(
        output.status.success(),
        "native V2 proof body failed typecheck: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[trace("FR-015-AC-125", "TC-025")]
#[test]
fn native_v2_chained_probe_uses_selected_intermediate_interval() {
    let twin = Twin::with_bounded_amount_condition(
        "self.balance >= 0 and (amount < 1000 implies (amount + 1) * 2 <= 2000)",
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = amount_method_link(&twin);
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &[ObligationItem::V2Clause {
                package: &package,
                clause: &clause,
                claim: &crate::common::v2_claim::claim_for(&package, &clause),
                link: Some(link.as_link()),
                dependencies: None,
            }],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the checked clause request");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("the bounded native clause is admitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one native postcondition harness: {records:?}");
    };
    let selected = harness
        .identity
        .native_integer_selection
        .as_ref()
        .expect("native plan decisions");
    let add = selected
        .operations
        .iter()
        .find(|decision| decision.operation_identity == "filament.op.integer.add")
        .expect("checked Add before Multiply");
    let multiply = selected
        .operations
        .iter()
        .find(|decision| decision.operation_identity == "filament.op.integer.mul")
        .expect("checked Multiply after bounded Add");
    let add_capacity = add.capacity.as_ref().expect("Add capacity");
    let completed = add.semantic_domain.as_ref().map_or_else(
        || {
            (
                add_capacity.lower.parse::<i128>().unwrap(),
                add_capacity.upper.parse::<i128>().unwrap(),
            )
        },
        |domain| {
            (
                add_capacity
                    .lower
                    .parse::<i128>()
                    .unwrap()
                    .max(domain.lower.parse().unwrap()),
                add_capacity
                    .upper
                    .parse::<i128>()
                    .unwrap()
                    .min(domain.upper.parse().unwrap()),
            )
        },
    );
    assert_eq!(
        (
            multiply.operands[0].lower.parse::<i128>().unwrap(),
            multiply.operands[0].upper.parse::<i128>().unwrap(),
        ),
        completed,
        "the next Multiply selection consumes only the values completed by Add"
    );
    let source = &harness.rust.contents;
    assert!(
        source.contains("let expected ="),
        "the native clause was emitted"
    );
    assert!(
        source.contains("* 2_i128"),
        "the chained Multiply is emitted:\n{source}"
    );
    assert!(
        !source.contains("oracle_clause"),
        "the native path stays Exact-free"
    );
}

fn amount_method_link(twin: &Twin) -> filament_contract_codegen::OwnedRuleFunctionLink {
    amount_link(twin, "deposit_by_amount")
}

fn amount_link(twin: &Twin, method: &str) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let relation = format!(
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {{
    type Bank::Account to "Account" {{ balance to "balance"; audit to "audit"; }};
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::{method}" receiver "self" (amount to "amount");
}}
"#
    );
    capture_recipe::bound_link::link_for(
        twin,
        "BalanceNeverDrops",
        &relation,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    )
}

/// Equal checked clauses regenerate the same bytes, while unwind and subject request facts
/// remain distinct harness identities for each supported scalar V2 clause kind.
#[trace("FR-015-AC-47", "TC-025")]
#[test]
fn fsl_v2_scalar_clause_identity_tracks_request_facts() {
    for (twin, clause_name, kind) in [
        (
            Twin::with_bounded_other_precondition(),
            "OtherBelowLimit",
            ObligationKind::Precondition,
        ),
        (
            Twin::new(),
            "BalanceNeverDrops",
            ObligationKind::Postcondition,
        ),
        (
            Twin::with_balance_invariant(),
            "BalanceNonnegative",
            ObligationKind::Invariant,
        ),
    ] {
        let (package, clause) = twin.emitted_package(clause_name);
        let claim = crate::common::v2_claim::claim_for(&package, &clause);
        let generated = |unwind: u32, method: &str| {
            let link = (kind == ObligationKind::Postcondition)
                .then(|| capture_recipe::frame_link(&twin, clause_name, "deposit", method));
            let item = ObligationItem::V2Clause {
                package: &package,
                clause: &clause,
                claim: &claim,
                link: link.as_ref().map(|link| link.as_link()),
                dependencies: None,
            };
            let request = KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: std::slice::from_ref(&item),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
            };
            let outcome = if kind == ObligationKind::Precondition {
                negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
            } else {
                negotiate_kani_native_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
            }
            .expect("valid clause request");
            let KaniObligationOutcome::Emitted {
                v2_clause_harnesses,
                records,
                ..
            } = outcome
            else {
                panic!("one valid {kind:?} clause");
            };
            let [harness] = v2_clause_harnesses.as_slice() else {
                panic!("one generated {kind:?} harness: {records:?}");
            };
            assert_eq!(harness.identity.kind, kind);
            harness.clone()
        };
        let first = generated(3, "deposit");
        let same = generated(3, "deposit");
        let changed_unwind = generated(4, "deposit");
        let changed_subject = generated(3, "deposit_debiting");
        assert_eq!(first, same, "{kind:?}");
        assert_eq!(first.rust.contents, same.rust.contents, "{kind:?}");
        assert_eq!(first.record.contents, same.record.contents, "{kind:?}");
        assert_ne!(first.identity, changed_unwind.identity, "{kind:?}");
        assert_ne!(
            first.record.contents, changed_unwind.record.contents,
            "{kind:?}"
        );
        if kind == ObligationKind::Postcondition {
            assert_ne!(first.identity, changed_subject.identity);
            assert_ne!(first.record.contents, changed_subject.record.contents);
        } else {
            assert_eq!(first, changed_subject);
            assert!(first.identity.subject_path.is_empty());
            assert!(!changed_subject
                .rust
                .contents
                .contains("crate::subject::other"));
        }
    }
}

fn v2_precondition_fixture_harness(
    twin: Twin,
    clause_name: &str,
) -> filament_contract_codegen::KaniV2ClauseObligationHarness {
    let (package, clause) = twin.emitted_package(clause_name);
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    };
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: std::slice::from_ref(&item),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
        },
    )
    .expect("valid precondition request");
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the V2 precondition is admitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one V2 precondition harness");
    };
    harness.clone()
}

fn write_v2_precondition_fixture(
    directory: &std::path::Path,
    harness: &filament_contract_codegen::KaniV2ClauseObligationHarness,
) {
    fs::write(directory.join("src/lib.rs"), &harness.rust.contents).expect("generated crate");
    super::scratch_crate::write_manifest(
        directory,
        &format!(
            "[package]\nname = \"generated-v2-precondition\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE
        ),
    );
    fs::write(
        directory.join("build.rs"),
        "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
    )
    .expect("build script");
}

#[trace("TC-025", "FR-014-AC-8")]
#[test]
fn tc_025_v2_precondition_fixture_compiles_with_its_direct_dependencies() {
    let harness =
        v2_precondition_fixture_harness(Twin::with_bounded_other_precondition(), "OtherBelowLimit");
    let directory = scratch("v2-precondition-compile");
    write_v2_precondition_fixture(&directory, &harness);
    super::scratch_crate::resolve_seeded_lock(&directory);
    eprintln!("actual V2 precondition fixture: {}", directory.display());
    let output = std::process::Command::new("cargo")
        .args(["check", "--locked", "--offline", "--lib", "--quiet"])
        .env(
            "CARGO_TARGET_DIR",
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("v2-precondition-native"),
        )
        .env("RUSTFLAGS", "-Dwarnings")
        .current_dir(&directory)
        .output()
        .expect("compile the actual generated V2 precondition without Kani");
    assert!(
        output.status.success(),
        "actual V2 precondition fixture did not compile: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = fs::read_to_string(directory.join("Cargo.toml")).expect("fixture manifest");
    let source = syn::parse_file(&harness.rust.contents).expect("generated harness Rust");
    let mut imports = BTreeSet::new();
    for item in source.items {
        if let syn::Item::Use(item) = item {
            let root = match item.tree {
                syn::UseTree::Path(path) => path.ident,
                syn::UseTree::Name(name) => name.ident,
                syn::UseTree::Rename(rename) => rename.ident,
                _ => panic!("unexpected root import syntax"),
            };
            imports.insert(root.to_string().replace('_', "-"));
        }
    }
    assert!(!imports.is_empty(), "the actual oracle imports its owners");
    for dependency in imports {
        assert!(
            manifest
                .lines()
                .any(|line| line.starts_with(&format!("{dependency} = "))),
            "fixture manifest omits imported crate {dependency}"
        );
    }
    fs::remove_dir_all(directory).expect("remove the compiled fixture");
}

#[trace("FR-014-AC-38")]
#[test]
fn fsl_emitted_clause_composes_boolean_and_integer_operations() {
    let mut compiled = String::new();
    for (index, (expression, expected)) in [
        ("self.balance + 1 >= pre(self.balance)", true),
        ("self.balance - 1 >= pre(self.balance)", false),
        ("self.balance * 2 >= pre(self.balance)", true),
        ("-self.balance <= pre(self.balance)", true),
        ("self.balance >= pre(self.balance) and self.balance >= 0", true),
        ("self.balance >= pre(self.balance) or self.balance >= 0", true),
        ("self.balance >= pre(self.balance) implies self.balance >= 0", true),
        (
            "self.balance >= pre(self.balance) implies (self.balance >= 0 implies self.balance <= 1000)",
            true,
        ),
        ("self.balance = pre(self.balance)", true),
        ("self.balance != pre(self.balance)", false),
        ("self.balance < pre(self.balance)", false),
        ("self.balance <= pre(self.balance)", true),
        ("self.balance > pre(self.balance)", false),
        ("(self.balance >= 0) = (pre(self.balance) >= 0)", true),
        ("(self.balance >= 0) != (pre(self.balance) >= 0)", false),
    ]
    .into_iter()
    .enumerate()
    {
        let (package, clause) =
            Twin::with_balance_condition(expression).emitted_package("BalanceNeverDrops");
        let generated = generate_v2_clause_oracle(&package, &clause)
            .unwrap_or_else(|error| panic!("{expression}: {error:?}"));
        assert_eq!(generated.descriptor.node_id, clause);
        assert!(generated.source.contains("pub fn oracle_clause("));
        let count = u32::try_from(expression.matches("implies").count()).unwrap();
        assert_eq!(generated.source_map[0].expected_consequents, Some(count));
        assert_eq!(generated.source_map.len(), 1 + count as usize);
        for consequent in generated.source_map.iter().skip(1) {
            assert_eq!(consequent.role, "implication_consequent");
            assert_eq!(consequent.node_id, clause);
            let line = generated
                .source
                .lines()
                .nth((consequent.probe.line - 1) as usize)
                .unwrap();
            let start = (consequent.probe.start_column - 1) as usize;
            let end = (consequent.probe.end_column - 1) as usize;
            assert!(line[start..end].starts_with("value_"));
        }
        let arguments = "&value, ".repeat(generated.descriptor.inputs.len());
        compiled.push_str(&format!(
            "pub mod case_{index} {{\n{}\n#[test]\nfn runs() {{\n    let value = rt::Integer::from(0i64);\n    let mut meter = rt::Meter::new(rt::ScalarLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000, work_units: 1000, result_units: 1000 }});\n    assert!(matches!(oracle_clause({arguments}&mut meter), projection_bytes: u64::MAX, Ok(rt::Outcome::Completed({expected}))));\n}}\n}}\n",
            generated.source,
        ));
    }
    let scratch = super::scratch_crate::TemporaryDirectory::new("filament-v2-clause-corpus");
    fs::write(scratch.path.join("src/lib.rs"), compiled).unwrap();
    super::scratch_crate::write_manifest(
        &scratch.path,
        &format!(
            "[package]\nname = \"generated-v2-clause-corpus\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE
        ),
    );
    let clause_corpus_cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let build = super::scratch_crate::lock_agreement_build();
    let output = std::process::Command::new(clause_corpus_cargo)
        .args(["test", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env("RUSTFLAGS", "-Dwarnings")
        .current_dir(&scratch.path)
        .output()
        .unwrap();
    drop(build);
    assert!(
        output.status.success(),
        "generated clause corpus failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        super::scratch_crate::tests_ran(&String::from_utf8_lossy(&output.stdout)),
        "the generated crate ran no tests: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[trace("FR-014-AC-38")]
#[test]
fn skipped_v2_clause_consequent_has_a_measured_zero_native_probe() {
    let (package, clause) =
        Twin::with_balance_condition("self.balance > pre(self.balance) implies self.balance >= 0")
            .emitted_package("BalanceNeverDrops");
    let generated = generate_v2_clause_oracle(&package, &clause).unwrap();
    let consequents = generated
        .source_map
        .iter()
        .filter(|region| region.role == "implication_consequent")
        .collect::<Vec<_>>();
    assert_eq!(consequents.len(), 1);
    let scratch = super::scratch_crate::TemporaryDirectory::new("filament-v2-clause-native-probe");
    fs::write(
        scratch.path.join("src/lib.rs"),
        format!(
            "{}\n#[test]\nfn skipped_consequent() {{\n    let zero = rt::Integer::from(0i64);\n    let mut meter = rt::Meter::new(rt::ScalarLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000, work_units: 1000, result_units: 1000 }});\n    assert!(matches!(oracle_clause(&zero, projection_bytes: u64::MAX, &zero, &mut meter), Ok(rt::Outcome::Completed(true))));\n}}\n",
            generated.source
        ),
    )
    .unwrap();
    super::scratch_crate::write_manifest(
        &scratch.path,
        &format!(
            "[package]\nname = \"generated-v2-clause-native-probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE
        ),
    );
    let Some(toolchain) = option_env!("RUSTUP_TOOLCHAIN") else {
        panic!("native coverage requires the running test's recorded rustup toolchain");
    };
    let sysroot = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .output()
        .unwrap();
    assert!(sysroot.status.success());
    let tools = PathBuf::from(String::from_utf8(sysroot.stdout).unwrap().trim())
        .join("lib/rustlib/x86_64-unknown-linux-gnu/bin");
    for tool in ["llvm-cov", "llvm-profdata"] {
        assert!(tools.join(tool).is_file(), "qualified tool missing");
    }
    let output = std::process::Command::new("cargo")
        .args(["llvm-cov", "--offline", "--json", "--output-path"])
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .arg(scratch.path.join("coverage.json"))
        .current_dir(&scratch.path)
        .env("CARGO_TARGET_DIR", scratch.path.join("target"))
        .env("LLVM_COV", tools.join("llvm-cov"))
        .env("LLVM_PROFDATA", tools.join("llvm-profdata"))
        .env("CARGO_PROFILE_TEST_OPT_LEVEL", "0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "native LLVM: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let coverage = fs::read(scratch.path.join("coverage.json")).unwrap();
    let measured =
        filament_contract_codegen::parse_llvm_coverage(&coverage, scratch.path.to_str().unwrap())
            .unwrap();
    assert_eq!(
        measured
            .observe(&consequents[0].artifact_path, consequents[0].probe)
            .unwrap()
            .count(),
        0
    );
}

/// One variant of the fixture. Each variant owns its node codes, because the test binary's
/// fixture registry refuses one code bound to two different bodies.
struct Shape {
    variant: u32,
    clause: &'static str,
    modifies: &'static [&'static str],
    frame_effect: FrameEffect,
    condition: Condition,
    /// The range the object's `balance` member declares; `None` types it by the plain integer.
    balance_bound: Option<(i64, i64)>,
    audit_bound: (i64, i64),
    /// Whether the clause binds a `result` parameter, as FR-341 binds one exactly when the
    /// operation declares a result.
    result: bool,
    /// The name of the object's `balance` member, which the clause's reads carry in the graph.
    condition_field: &'static str,
    /// What the object's `balance` member holds, when it is not the `balance_bound` reference.
    member: Member,
    /// Types `audit` by the plain integer too, so with an unbounded `balance` no bound is
    /// reachable from the clause and lowering itself refuses it for a missing bound.
    audit_unbounded: bool,
    /// `0` shares the framed object, frame, anchor and `self` of every other shape of scope `0`,
    /// as two clauses of one operation do. Any other value gives the shape nodes of its own, so
    /// shapes of different scopes whose objects or frames differ share one package.
    scope: u32,
    /// Makes a `function` node, outside the lowering profile, reachable from the framed object,
    /// so lowering refuses the clause for an unsupported family.
    reaches_function: bool,
}

/// What the operation a fixture's clause anchors declares beyond `self`, for the state-clause
/// replay, which supports only an operation that declares neither.
#[derive(Clone, Copy)]
pub(crate) enum Declares {
    /// One parameter, `other`.
    Parameter,
    /// A result.
    Result,
}

/// The object's `balance` member, for the grounds on which it gives the clause no `i64` range.
#[derive(Clone, Copy, PartialEq)]
enum Member {
    /// A reference to the `balance_bound` range or plain integer type.
    Declared,
    /// A reference to a bound that is not an `integer_range`.
    RationalBound,
    /// A reference to an `integer_range` whose maximum is one past `i64::MAX`.
    WideRange,
    /// A literal value, not a reference.
    Literal,
}

/// What a frame does beyond granting fields.
#[derive(Clone, Copy, PartialEq)]
enum FrameEffect {
    None,
    Creates,
    Deletes,
    /// `deletes_scoped` holds the `receiver` entry: the operation deletes `self`.
    DeletesSelf,
    /// `deletes_scoped` holds a `parameter` entry naming the operation's `other` parameter.
    DeletesParameter,
    GrantsRelationship,
    GrantsForeignField,
}

#[derive(Clone, Copy)]
enum Condition {
    /// A direct Boolean condition in the clause's third argument.
    InlineTrue,
    /// `post(self.balance) >= pre(self.balance)`.
    PostGePre,
    /// `post(self.balance) >= post(self.balance)`.
    PostGePost,
    /// `post(self.balance) >= pre(self.audit)`.
    BalanceAgainstAudit,
    /// `post(self.balance) >= pre(other.balance)`, `other` a second parameter of the object type.
    BalanceAgainstOther,
    /// `post(self.balance) >= 0`.
    BalanceAgainstLiteral,
    /// `not (post(self.balance) >= pre(self.balance))`.
    Negated,
    /// `(post(self.balance) >= pre(self.balance)) and (post(self.balance) >= pre(self.balance))`:
    /// an operator outside the six integer comparisons.
    Conjunction,
    /// A confirmed integer division nested in a Boolean comparison.
    Division,
    /// An integer modulo nested in a Boolean comparison.
    Modulo,
    /// Text equality whose literals lie outside the clause reader's scalar input grammar.
    TextEquality,
}

impl Shape {
    const HEALTHY: Self = Self {
        variant: 0,
        clause: "postcondition",
        modifies: &model::GRANTED,
        frame_effect: FrameEffect::None,
        condition: Condition::PostGePre,
        balance_bound: Some(model::FIELDS[0].1),
        audit_bound: model::FIELDS[1].1,
        result: false,
        condition_field: "balance",
        member: Member::Declared,
        audit_unbounded: false,
        scope: 0,
        reaches_function: false,
    };

    fn code(&self, base: u32) -> u32 {
        50_000 + 1_000 * self.variant + base
    }

    /// The code of a node the shape shares with its scope: the object, its frame, anchor and
    /// parameters, and the dereference of `self`.
    fn scoped(&self, base: u32) -> u32 {
        if self.scope == 0 {
            base
        } else {
            80_000 + 1_000 * self.scope + base
        }
    }
}

fn node_ref(digest: &str) -> Value {
    serde_json::to_value(package::id(digest)).expect("fixture node id")
}

/// `project(<deref>, field)` over `object`'s `field`, typed by `bound`.
fn field_read_through(
    builder: &mut PackageBuilder,
    code: u32,
    deref: &str,
    (object, field, bound): (&str, &str, &str),
) -> String {
    let member = json!({"kind": "field", "declaration": node_ref(object), "name": field, "read_form": "bare"});
    builder.application_code_with(
        code,
        "expression",
        "query",
        bound,
        application(
            "query",
            op_full("filament.op.record.project", vec![], None, Some(member)),
            bound,
            vec![reference(deref)],
        ),
        &[deref.to_owned(), object.to_owned()],
    );
    key(code)
}

fn pre_read(builder: &mut PackageBuilder, code: u32, read: &str, bound: &str) -> String {
    builder.application_bounded(
        code,
        "expression",
        "pre_read",
        bound,
        application(
            "pre",
            op("filament.op.state.pre"),
            bound,
            vec![reference(read)],
        ),
        &[],
    );
    key(code)
}

fn boolean_literal(value: bool) -> serde_json::Value {
    let mut term = literal("boolean", "");
    term["value"] = json!(value);
    term
}

fn state_frame_base_package() -> PackageBuilder {
    let mut builder = PackageBuilder::default();
    builder.set_empty_type_invariants();
    for (code, form) in [
        (T_BOOLEAN, "boolean"),
        (T_INTEGER, "integer"),
        (T_TEXT, "text"),
    ] {
        let ty = key(code);
        builder.code(
            code,
            "scalar_type",
            form,
            &ty,
            json!({"term": "aggregate", "members": []}),
        );
    }
    let relation = key(package::RELATION);
    builder.code(
        package::RELATION,
        "relation",
        "relationship",
        &relation,
        json!({"term": "aggregate", "members": []}),
    );
    let boolean = key(T_BOOLEAN);
    builder.application_code(
        FUNCTION,
        "function",
        "pure_function",
        &boolean,
        application(
            "unary",
            op("filament.op.boolean.not"),
            &boolean,
            vec![boolean_literal(true)],
        ),
    );
    builder
}

fn package_for(shape: &Shape) -> PackageBuilder {
    let mut builder = state_frame_base_package();
    add_shape(&mut builder, shape);
    builder
}

/// A package holding every shape, each over its own object, frame, anchor and clause.
fn package_of(shapes: &[&Shape]) -> PackageBuilder {
    let mut builder = state_frame_base_package();
    for shape in shapes {
        add_shape(&mut builder, shape);
    }
    builder
}

/// Adds the shape's nodes to `builder`. Every node code is the shape's own, so two shapes with
/// different variants share a package.
fn add_shape(builder: &mut PackageBuilder, shape: &Shape) {
    let balance_key = match (shape.member, shape.balance_bound) {
        (Member::RationalBound, _) => builder.bound(&Bound::Rational(1, 2, 1, 2)),
        (Member::WideRange, _) => builder.bound(&Bound::Raw {
            form: "integer_range",
            bounded: "integer",
            body: json!({"term": "aggregate", "members": [
                member("min", literal("integer", "0")),
                member("max", literal("integer", "9223372036854775808")),
            ]}),
            foreign: vec![],
        }),
        (Member::Literal, _) => key(T_INTEGER),
        (Member::Declared, Some((minimum, maximum))) => {
            builder.bound(&Bound::Integer(minimum, maximum))
        }
        (Member::Declared, None) => key(T_INTEGER),
    };
    let balance_value = match shape.member {
        Member::Literal => literal("integer", "0"),
        Member::Declared | Member::RationalBound | Member::WideRange => reference(&balance_key),
    };
    // A second integer range keeps a bound reachable when `balance` names none, unless the shape
    // asks for none to be.
    let audit_key = if shape.audit_unbounded {
        key(T_INTEGER)
    } else {
        builder.bound(&Bound::Integer(shape.audit_bound.0, shape.audit_bound.1))
    };
    let object = key(shape.scoped(OBJECT));
    let mut object_dependencies = vec![balance_key.clone(), audit_key.clone()];
    if shape.reaches_function {
        object_dependencies.push(key(FUNCTION));
    }
    builder.node_with(
        &object,
        "model",
        "object_type",
        &key(T_BOOLEAN),
        json!({"term": "aggregate", "members": [
            member(shape.condition_field, balance_value),
            member("audit", reference(&audit_key)),
        ]}),
        &object_dependencies,
    );
    let other_object = key(shape.scoped(OTHER_OBJECT));
    builder.node_with(
        &other_object,
        "model",
        "object_type",
        &key(T_BOOLEAN),
        json!({"term": "aggregate", "members": []}),
        &[],
    );
    // Every shape selects the same declared relationship. Reuse its admitted
    // node, owner and source occurrence instead of minting a second key for that declaration.
    let relationship = key(package::RELATION);
    let reference_type = key(shape.scoped(REFERENCE));
    builder.node_with(
        &reference_type,
        "composite_type",
        "reference",
        &reference_type,
        json!({"term": "aggregate", "members": [reference(&object)]}),
        std::slice::from_ref(&object),
    );
    builder.code(
        shape.scoped(SELF),
        "value",
        "parameter",
        &reference_type,
        parameter_body("self", 0),
    );
    builder.code(
        shape.scoped(OTHER),
        "value",
        "parameter",
        &reference_type,
        parameter_body("other", 1),
    );
    if shape.result {
        builder.code(
            shape.scoped(RESULT),
            "value",
            "parameter",
            &key(T_BOOLEAN),
            parameter_body("result", 1),
        );
    }
    let field_entry = |declaration: &str, scope: &str, name: &str| json!({"kind": "field", "declaration": node_ref(declaration), "name": name, "scope": scope});
    let mut modifies = shape
        .modifies
        .iter()
        .map(|name| field_entry(&object, "receiver", name))
        .collect::<Vec<_>>();
    let mut frame_dependencies = vec![object.clone()];
    let (mut creates, mut deletes) = (vec![], vec![]);
    let mut deletes_scoped = vec![];
    match shape.frame_effect {
        FrameEffect::None => {}
        FrameEffect::Creates => creates.push(node_ref(&object)),
        FrameEffect::Deletes => deletes.push(node_ref(&object)),
        FrameEffect::DeletesSelf => deletes_scoped.push(json!({"kind": "receiver"})),
        FrameEffect::DeletesParameter => {
            deletes_scoped.push(json!({"kind": "parameter", "name": "other"}));
        }
        FrameEffect::GrantsRelationship => {
            modifies.push(json!({"kind": "relationship", "declaration": node_ref(&relationship)}));
            frame_dependencies.push(relationship.clone());
        }
        FrameEffect::GrantsForeignField => {
            modifies.push(field_entry(&other_object, "every-object", "balance"));
            frame_dependencies.push(other_object.clone());
        }
    }
    let frame = key(shape.scoped(FRAME));
    let anchor = key(shape.scoped(ANCHOR));
    builder.node_with(
        &frame,
        "state",
        "frame",
        &object,
        json!({"term": "frame", "modifies": modifies, "creates": creates, "deletes": deletes, "deletes_scoped": deletes_scoped}),
        &frame_dependencies,
    );
    builder.node_with(
        &anchor,
        "state",
        "operation_anchor",
        &object,
        json!({"term": "aggregate", "members": [
            member("context", reference(&object)),
            member("operation", literal("text", "deposit")),
            member("frame", reference(&frame)),
        ]}),
        &[object.clone(), frame],
    );
    builder.application_bounded(
        shape.scoped(DEREF),
        "expression",
        "deref",
        &object,
        application(
            "deref",
            op("filament.op.model.deref"),
            &object,
            vec![reference(&key(shape.scoped(SELF)))],
        ),
        &[],
    );
    let deref = key(shape.scoped(DEREF));
    builder.application_bounded(
        shape.code(420),
        "expression",
        "deref",
        &object,
        application(
            "deref",
            op("filament.op.model.deref"),
            &object,
            vec![reference(&key(shape.scoped(OTHER)))],
        ),
        &[],
    );
    // The clause's reads are typed by an integer range even where the member gives none, so the
    // comparison is well typed and the refusal is the engine's, not IR's.
    let read_key = if shape.member == Member::Declared {
        balance_key.clone()
    } else {
        audit_key.clone()
    };
    let post_balance = field_read_through(
        builder,
        shape.code(410),
        &deref,
        (&object, shape.condition_field, &read_key),
    );
    let pre_balance = pre_read(builder, shape.code(411), &post_balance, &read_key);
    let post_audit = field_read_through(
        builder,
        shape.code(400),
        &deref,
        (&object, "audit", &audit_key),
    );
    let pre_audit = pre_read(builder, shape.code(401), &post_audit, &audit_key);
    let other = key(shape.code(420));
    let post_other = field_read_through(
        builder,
        shape.code(421),
        &other,
        (&object, shape.condition_field, &read_key),
    );
    let pre_other = pre_read(builder, shape.code(422), &post_other, &read_key);
    let zero = literal("integer", "0");
    let (left, right) = match shape.condition {
        Condition::InlineTrue
        | Condition::PostGePre
        | Condition::Negated
        | Condition::Conjunction => (reference(&post_balance), reference(&pre_balance)),
        Condition::PostGePost => (reference(&post_balance), reference(&post_balance)),
        Condition::BalanceAgainstAudit => (reference(&post_balance), reference(&pre_audit)),
        Condition::BalanceAgainstOther => (reference(&post_balance), reference(&pre_other)),
        Condition::BalanceAgainstLiteral => (reference(&post_balance), zero),
        Condition::Division | Condition::Modulo => {
            let (operator, identity, arguments, laws) = match shape.condition {
                Condition::Division => {
                    let definition =
                        integer_division_definition(filament_exact::DivisionProfile::Truncating);
                    builder.select_definition(definition.clone());
                    (
                        "binary",
                        "filament.op.integer.div",
                        vec![literal("integer", "4"), literal("integer", "2")],
                        vec![law("integer_division", definition)],
                    )
                }
                Condition::Modulo => (
                    "binary",
                    "filament.op.integer.mod",
                    vec![literal("integer", "4"), literal("integer", "2")],
                    Vec::new(),
                ),
                _ => unreachable!("the outer match selects an unsupported integer operator"),
            };
            builder.application_bounded(
                shape.code(205),
                "expression",
                operator,
                &key(T_INTEGER),
                application(
                    operator,
                    op_full(identity, laws, None, None),
                    &key(T_INTEGER),
                    arguments,
                ),
                &[],
            );
            (reference(&key(shape.code(205))), zero)
        }
        Condition::TextEquality => (reference(&post_balance), reference(&pre_balance)),
    };
    builder.application_bounded(
        shape.code(200),
        "expression",
        "binary",
        &key(T_BOOLEAN),
        application(
            "binary",
            op("filament.op.integer.ge"),
            &key(T_BOOLEAN),
            vec![left, right],
        ),
        &[],
    );
    let mut condition = key(shape.code(200));
    if matches!(shape.condition, Condition::Negated) {
        builder.application_bounded(
            shape.code(210),
            "expression",
            "unary",
            &key(T_BOOLEAN),
            application(
                "unary",
                op("filament.op.boolean.not"),
                &key(T_BOOLEAN),
                vec![reference(&condition)],
            ),
            &[],
        );
        condition = key(shape.code(210));
    }
    if matches!(shape.condition, Condition::Conjunction) {
        builder.application_bounded(
            shape.code(210),
            "expression",
            "binary",
            &key(T_BOOLEAN),
            application(
                "binary",
                op("filament.op.boolean.and"),
                &key(T_BOOLEAN),
                vec![reference(&condition), reference(&condition)],
            ),
            &[],
        );
        condition = key(shape.code(210));
    }
    if matches!(shape.condition, Condition::TextEquality) {
        let definition = text_profile_definition();
        builder.select_definition(definition.clone());
        builder.application_bounded(
            shape.code(210),
            "expression",
            "binary",
            &key(T_BOOLEAN),
            application(
                "binary",
                op_full(
                    "filament.op.text.eq",
                    vec![law("text_profile", definition)],
                    Some(mode_kv("text_profile", "nfc")),
                    None,
                ),
                &key(T_BOOLEAN),
                vec![literal("text", "a"), literal("text", "b")],
            ),
            &[],
        );
        condition = key(shape.code(210));
    }
    // FR-341 binder order: `self`, then `result` when present, then the operation's parameters.
    let mut parameters = vec![reference(&key(shape.scoped(SELF)))];
    if shape.result {
        parameters.push(reference(&key(shape.scoped(RESULT))));
    }
    if matches!(shape.condition, Condition::BalanceAgainstOther) {
        parameters.push(reference(&key(shape.scoped(OTHER))));
    }
    builder.application_bounded(
        shape.code(300),
        "state",
        "state_clause",
        &key(T_BOOLEAN),
        application(
            "state_clause",
            op_full(
                "filament.op.state.clause",
                vec![],
                None,
                Some(json!({"kind": "state_clause", "clause": shape.clause})),
            ),
            &key(T_BOOLEAN),
            vec![
                json!({"term": "aggregate", "members": parameters}),
                reference(&anchor),
                if matches!(shape.condition, Condition::InlineTrue) {
                    boolean_literal(true)
                } else {
                    reference(&condition)
                },
            ],
        ),
        &[],
    );
}

pub(crate) struct Fixture {
    pub(crate) package: CheckedPackageV2,
    pub(crate) clause: CheckedNodeId,
    object: CheckedNodeId,
    anchor: CheckedNodeId,
    frame: CheckedNodeId,
}

/// The node ids a shape's nodes have in whatever package holds it.
struct Ids {
    clause: CheckedNodeId,
    object: CheckedNodeId,
    anchor: CheckedNodeId,
    frame: CheckedNodeId,
}

impl Ids {
    fn resolved(self, fixture_ids: &package::FixtureIds) -> Self {
        Self {
            clause: fixture_ids.resolve(&self.clause),
            object: fixture_ids.resolve(&self.object),
            anchor: fixture_ids.resolve(&self.anchor),
            frame: fixture_ids.resolve(&self.frame),
        }
    }
}

fn ids(shape: &Shape) -> Ids {
    let id = |digest: String| -> CheckedNodeId {
        serde_json::from_value(node_ref(&digest)).expect("node id")
    };
    Ids {
        clause: code_id(shape.code(300)),
        object: id(key(shape.scoped(OBJECT))),
        anchor: id(key(shape.scoped(ANCHOR))),
        frame: id(key(shape.scoped(FRAME))),
    }
}

fn fixture_with_resolver(shape: &Shape) -> (Fixture, package::FixtureIds) {
    let (package, fixture_ids) = package_for(shape).admit_resolved();
    let Ids {
        clause,
        object,
        anchor,
        frame,
    } = ids(shape).resolved(&fixture_ids);
    let fixture = Fixture {
        package,
        clause,
        object,
        anchor,
        frame,
    };
    (fixture, fixture_ids)
}

fn fixture(shape: &Shape) -> Fixture {
    fixture_with_resolver(shape).0
}

/// Source-backed fixtures for IR-295's exact planned state-frame refusal selectors.
pub(crate) fn ir295_selector_fixture(negated: bool, grants_every_field: bool) -> Fixture {
    let modifies: &'static [&'static str] = if grants_every_field {
        &["audit", "balance"]
    } else {
        &model::GRANTED
    };
    let shape = Shape {
        variant: if negated {
            10
        } else if grants_every_field {
            1902
        } else {
            0
        },
        modifies,
        condition: if negated {
            Condition::Negated
        } else {
            Condition::PostGePre
        },
        ..Shape::HEALTHY
    };
    fixture(&shape)
}

pub(crate) fn ir295_healthy_fixture() -> Fixture {
    emitted_fixture(&Twin::new(), "BalanceNeverDrops")
}

/// The selected model fixture, with graph identities taken from FSL's emitted package.
pub(crate) fn emitted_fixture(twin: &Twin, clause_name: &str) -> Fixture {
    let (package, clause) = twin.emitted_package(clause_name);
    let node = |form: &str| {
        package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.semantic_form.as_ref() == form)
            .unwrap_or_else(|| panic!("emitted package has no {form} node"))
            .node_id
            .clone()
    };
    let (object, anchor, frame) = (node("object_type"), node("operation_anchor"), node("frame"));
    Fixture {
        package,
        clause,
        object,
        anchor,
        frame,
    }
}

fn request<'a>(fixture: &'a Fixture, _fields: &[&str]) -> StateFrameRequest<'a> {
    StateFrameRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
        package: &fixture.package,
        clause: &fixture.clause,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &fixture.package,
            &fixture.clause,
            "deposit",
        )
        .as_link(),
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    }
}

fn generate(fixture: &Fixture) -> StateFrameObligations {
    generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &request(fixture, &STATE_FIELDS),
        crate::common::state_frame_identities::roles(),
    )
    .unwrap_or_else(|refusal| panic!("the fixture must generate: {refusal}"))
}

#[trace("FR-028-AC-1")]
#[test]
fn both_state_obligation_identities_change_with_either_required_ceiling() {
    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let mut requested = StateFrameRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
        package: &package,
        clause: &clause,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &package, &clause, "deposit",
        )
        .as_link(),
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    let baseline = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &requested,
        crate::common::state_frame_identities::roles(),
    )
    .unwrap();
    for memory in [true, false] {
        requested.ceilings = baseline.frame.identity.ceilings;
        if memory {
            requested.ceilings.memory_bytes = std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap();
        } else {
            requested.ceilings.wall_clock /= 2;
        }
        let changed = generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &requested,
            crate::common::state_frame_identities::roles(),
        )
        .unwrap();
        for (original, changed) in [
            (&baseline.frame, &changed.frame),
            (&baseline.postcondition, &changed.postcondition),
        ] {
            assert_ne!(original.identity, changed.identity);
            assert_ne!(original.record.contents, changed.record.contents);
            assert_eq!(changed.identity.ceilings, requested.ceilings);
        }
    }
}

/// The check text of the frame harness's assertion over `audit`, as Kani prints it.
const FORBIDDEN_CHECK: &str =
    "operation `deposit` changed `audit`, which its frame does not modify";

/// Generate both roles directly from the checked package FSL emits for the twin's clause.
fn generated_from_twin(
    twin: &Twin,
    clause_name: &str,
    fields: &[&str],
    subject_path: &str,
) -> StateFrameObligations {
    generated_from_twin_with_ceilings(
        twin,
        clause_name,
        fields,
        subject_path,
        crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
    )
}

fn generated_from_twin_with_ceilings(
    twin: &Twin,
    clause_name: &str,
    _fields: &[&str],
    subject_path: &str,
    ceilings: filament_contract_codegen::ProofCeilings,
) -> StateFrameObligations {
    let (package, clause) = twin.emitted_package(clause_name);
    generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings,
            package: &package,
            clause: &clause,
            link: capture_recipe::frame_link(
                twin,
                clause_name,
                "deposit",
                subject_path.rsplit("::").next().unwrap(),
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities(clause_name),
    )
    .expect("the emitted clause generates both roles")
}

/// The healthy twin's frame identity from FSL's emitted checked package.
pub(crate) fn frame_harness(twin: &Twin) -> StateFrameIdentity {
    generated_from_twin(twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH)
        .frame
        .identity
}

/// The run of `harness` whose playback binds `values`, in the harness's draw order.
pub(crate) fn run_of(harness: &StateFrameIdentity, values: [i64; 2]) -> Run {
    Run {
        playback: playback_text(harness, FORBIDDEN_CHECK, &values),
        harness: harness.clone(),
        decode_limits: native_twin::frame_decode_limits(),
    }
}

#[trace("TC-026", "FR-016-AC-6")]
#[test]
fn tc_026_frame_replay_refuses_poisoned_suffixes_at_both_decode_bounds() {
    let twin = Twin::new();
    let harness = frame_harness(&twin);
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let run = run_of(&harness, [5, 0]);
    let limits = filament_contract_codegen::WitnessDecodeLimits {
        bytes: run.playback.len(),
        values: 2,
    };
    twin.try_frame_replay_with_limits("deposit", &invocation, "account", "audit", &run, limits)
        .expect("at both bounds");
    for (poisoned, limits, code) in [
        (
            format!("{}{}", run.playback, run.playback),
            limits,
            "cg_witness_decode_bytes_limit",
        ),
        (
            run.playback
                .replace("    ];", "        // 0\n        vec![not_a_byte],\n    ];"),
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: usize::MAX,
                values: 2,
            },
            "cg_witness_decode_values_limit",
        ),
    ] {
        let mut candidate = run.clone();
        candidate.playback = poisoned.clone();
        let error = match twin.try_frame_replay_with_limits(
            "deposit",
            &invocation,
            "account",
            "audit",
            &candidate,
            limits,
        ) {
            Ok(_) => panic!("over-bound playback must refuse"),
            Err(error) => error,
        };
        assert!(matches!(error, FrameReplayError::Decode(cause) if cause.code == code));
        candidate.playback = poisoned;
        let control = twin.try_frame_replay_with_limits(
            "deposit",
            &invocation,
            "account",
            "audit",
            &candidate,
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: candidate.playback.len(),
                values: 3,
            },
        );
        let error = match control {
            Ok(_) => panic!("poisoned suffix must refuse when read"),
            Err(error) => error,
        };
        let poisoned_code = if code == "cg_witness_decode_bytes_limit" {
            "kani_witness_multiple_assertions_refused"
        } else {
            "kani_witness_byte_invalid"
        };
        assert!(matches!(error, FrameReplayError::Decode(cause) if cause.code == poisoned_code));
    }
}

#[trace("TC-035", "FR-024-AC-30")]
#[test]
fn tc_035_frame_replay_rechecks_parsed_playback_bounds() {
    let twin = Twin::new();
    let harness = frame_harness(&twin);
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let run = run_of(&harness, [5, 0]);
    let admitted = filament_contract_codegen::WitnessDecodeLimits {
        bytes: run.playback.len(),
        values: 2,
    };
    twin.try_frame_replay_with_parse_limits(
        "deposit",
        &invocation,
        "account",
        "audit",
        &run,
        admitted,
        admitted,
    )
    .expect("complete parsed playback is admitted at both limits");
    for (requested, code) in [
        (
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: admitted.bytes - 1,
                values: admitted.values,
            },
            "cg_witness_decode_bytes_limit",
        ),
        (
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: admitted.bytes,
                values: admitted.values - 1,
            },
            "cg_witness_decode_values_limit",
        ),
    ] {
        let error = match twin.try_frame_replay_with_parse_limits(
            "deposit",
            &invocation,
            "account",
            "audit",
            &run,
            requested,
            admitted,
        ) {
            Ok(_) => panic!("replay must refuse a playback parsed under wider limits"),
            Err(error) => error,
        };
        assert!(matches!(error, FrameReplayError::Decode(cause) if cause.code == code));
    }
    for (run_limits, code) in [
        (
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: admitted.bytes - 1,
                values: admitted.values,
            },
            "cg_witness_decode_bytes_limit",
        ),
        (
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: admitted.bytes,
                values: admitted.values - 1,
            },
            "cg_witness_decode_values_limit",
        ),
    ] {
        let mut narrow_run = run.clone();
        narrow_run.decode_limits = run_limits;
        let error = match twin.try_frame_replay_with_parse_limits(
            "deposit",
            &invocation,
            "account",
            "audit",
            &narrow_run,
            admitted,
            admitted,
        ) {
            Ok(_) => panic!("replay must refuse a playback parsed above the proving-run limit"),
            Err(error) => error,
        };
        assert!(matches!(error, FrameReplayError::Decode(cause) if cause.code == code));
    }
}

/// The forbidden-write run at the pre state `(balance, audit) = (5, 0)`.
fn forbidden_run(twin: &Twin) -> Run {
    run_of(&frame_harness(twin), [5, 0])
}

/// The producer identity the replay of `operation` over `run` carries in the request, with
/// the invocation at `(5, 0)` named for every operation.
fn carried_frame_identity(twin: &Twin, operation: &str, run: &Run) -> ObligationIdentity {
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    twin.try_frame_replay(operation, &invocation, "account", "audit", run)
        .unwrap_or_else(|error| panic!("the replay of `{operation}` builds: {error}"))
        .wire
        .obligation_identity
}

/// The identity issued with FSL's selected operation-frame claim.
fn producer_frame_identity(site: &OperationSite) -> ObligationIdentity {
    assert_eq!(site.frame_occurrence.node(), &site.frame);
    site.obligation_identity().clone()
}

/// The state-clause and frame-effect harness sources, for the cover-last guard (FR-015-AC-58).
pub(crate) fn guard_sources() -> Vec<(&'static str, String)> {
    let generated = generate(&emitted_fixture(&Twin::new(), "BalanceNeverDrops"));
    let precondition =
        v2_precondition_fixture_harness(Twin::with_bounded_other_precondition(), "OtherBelowLimit");
    vec![
        ("v2 precondition", precondition.rust.contents),
        ("state clause", generated.postcondition.rust.contents),
        ("frame effect", generated.frame.rust.contents),
    ]
}

fn refusal(shape: &Shape, fields: &[&str]) -> StateFrameRefusal {
    let fixture = fixture(shape);
    generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &request(&fixture, fields),
        crate::common::state_frame_identities::roles(),
    )
    .expect_err("the request must be refused")
}

/// The reader-admitted frame retains the producer-assigned object and integer-bound
/// references, even when the clause uses a second parameter.
#[test]
fn state_frame_producer_ids_connect_object_and_bound() {
    let shape = Shape {
        variant: 12,
        condition: Condition::BalanceAgainstOther,
        ..Shape::HEALTHY
    };
    let package = package_for(&shape).admit();
    let object = package::id(&key(shape.scoped(OBJECT)));
    let frame = package::id(&key(shape.scoped(FRAME)));
    let (lower, upper) = model::FIELDS[0].1;
    let bound = package::id(&Bound::Integer(lower, upper).key());
    let graph = &package.resolved_graph().nodes;
    let admitted_frame = graph
        .iter()
        .find(|node| node.node_id == frame)
        .expect("frame admitted");
    let admitted_object = graph
        .iter()
        .find(|node| node.node_id == object)
        .expect("object admitted");
    assert!(admitted_frame.dependencies.contains(&object));
    assert!(admitted_object.dependencies.contains(&bound));
}

/// Rekeying preserves both grants in each frame even when
/// their final declaration keys sort in a different order from the authored keys.
#[trace("FR-015-AC-29", "TC-025")]
#[test]
fn tc_025_frame_grants_rekey_to_admitted_order_without_dropping_effects() {
    for (variant, effect, kind) in [
        (8, FrameEffect::GrantsRelationship, "relationship"),
        (9, FrameEffect::GrantsForeignField, "field"),
    ] {
        let shape = Shape {
            variant,
            frame_effect: effect,
            ..Shape::HEALTHY
        };
        let (package, ids) = package_for(&shape).admit_resolved();
        let frame = ids.resolve(&package::id(&key(shape.scoped(FRAME))));
        let node = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == frame)
            .expect("frame admitted");
        let CheckedTerm::Frame { modifies, .. } = &node.body else {
            panic!("frame grants are typed");
        };
        assert_eq!(
            modifies.len(),
            2,
            "the ordinary field and added grant remain"
        );
        let object = ids.resolve(&package::id(&key(shape.scoped(OBJECT))));
        let added = if effect == FrameEffect::GrantsRelationship {
            ids.resolve(&code_id(package::RELATION))
        } else {
            ids.resolve(&package::id(&key(shape.scoped(OTHER_OBJECT))))
        };
        assert_eq!(
            modifies
                .iter()
                .filter(|entry| matches!(entry, filament_contract_model::CheckedFrameModification::Field { declaration, .. } if declaration == &object))
                .count(),
            1,
            "the ordinary field grant remains"
        );
        assert_eq!(
            modifies
                .iter()
                .filter(|entry| match (kind, entry) {
                    (
                        "field",
                        filament_contract_model::CheckedFrameModification::Field {
                            declaration,
                            ..
                        },
                    ) => declaration == &added,
                    (
                        "relationship",
                        filament_contract_model::CheckedFrameModification::Relationship {
                            declaration,
                        },
                    ) => declaration == &added,
                    _ => false,
                })
                .count(),
            1,
            "the frame keeps its {kind} grant by declaration"
        );
    }
}

// ---- default lane ------------------------------------------------------------

/// A postcondition clause yields two separate harnesses whose identity is scoped to the
/// operation, anchor, frame and object, whose bounds and granted and forbidden fields are read
/// from the IR, and each carries exactly one non-vacuity cover.
#[trace(
    "FR-015-AC-7",
    "FR-015-AC-26",
    "FR-015-AC-27",
    "FR-015-AC-28",
    "TC-025",
    "TC-001",
    "NFR-002-AC-1",
    "NFR-002-AC-2"
)]
#[test]
fn tc_025_a_postcondition_yields_a_contract_harness_and_a_scoped_frame_harness() {
    let fixture = emitted_fixture(&Twin::new(), "BalanceNeverDrops");
    let generated = generate(&fixture);
    for harness in [&generated.postcondition, &generated.frame] {
        crate::generated_headers::assert_header(
            &harness.rust.path,
            &harness.rust.contents,
            &["deposit", &format!("{:?}", fixture.clause)],
        );
        for node in [
            &harness.identity.scope.object,
            &harness.identity.scope.anchor,
            &harness.identity.scope.frame,
        ] {
            crate::generated_headers::assert_header(
                &harness.rust.path,
                &harness.rust.contents,
                &[&format!("{node:?}")],
            );
        }
    }
    let scope = &generated.postcondition.identity.scope;
    assert_eq!(scope.operation, "deposit");
    assert_eq!(scope.object, fixture.object);
    assert_eq!(scope.anchor, fixture.anchor);
    assert_eq!(scope.frame, fixture.frame);
    assert_eq!(&generated.frame.identity.scope, scope);
    assert_eq!(generated.postcondition.identity.clause, fixture.clause);

    assert_eq!(
        generated.postcondition.identity.property,
        StateFrameProperty::Postcondition {
            field: "balance".to_owned(),
            comparison: StateComparison::Ge,
            left_is_pre: false,
        }
    );
    // Every field the object's IR bounds is assumed in range, so a counterexample is a state
    // the model admits.
    let domain = |field: &str| StateFieldDomain {
        field: field.to_owned(),
        minimum: 0,
        maximum: 1000,
    };
    for harness in [&generated.postcondition, &generated.frame] {
        assert_eq!(
            harness.identity.domains,
            vec![domain("balance"), domain("audit")]
        );
        let source = &harness.rust.contents;
        assert!(source.contains("kani::assume(pre.balance >= 0_i64 && pre.balance <= 1000_i64);"));
        assert!(source.contains("kani::assume(pre.audit >= 0_i64 && pre.audit <= 1000_i64);"));
    }
    assert_eq!(
        generated.frame.identity.property,
        StateFrameProperty::Frame {
            granted: vec!["balance".to_owned()],
            checked: vec!["audit".to_owned()],
        }
    );

    let post = &generated.postcondition.rust.contents;
    assert!(post.contains(
        "let mut post = ::filament_user_crate::Account { balance: pre.balance, audit: pre.audit };"
    ));
    assert!(post.contains("::filament_user_crate::Account::deposit(&mut post);"));
    assert!(post.contains("i128::from(post.balance) >= i128::from(pre.balance)"));
    let frame = &generated.frame.rust.contents;
    assert!(frame.contains("assert!((i128::from(post.audit) == i128::from(pre.audit)),"));
    assert!(!frame.contains("i128::from(post.balance) == i128::from(pre.balance)"));
    for source in [post, frame] {
        assert_eq!(source.matches("#[kani::proof]").count(), 1);
        assert_eq!(source.matches("kani::cover!(").count(), 1);
        // The cover ends the harness, after every assertion: an assertion that fails does not
        // return, so the cover cannot share a failing valuation (IR-451).
        let (assertion, cover) = (source.rfind("assert!("), source.find("kani::cover!("));
        assert!(
            assertion.zip(cover).is_some_and(|(a, c)| a < c),
            "the cover must follow the last assertion:\n{source}"
        );
    }
    assert_eq!(post.matches("assert!(").count(), 1);
    assert_eq!(frame.matches("assert!(").count(), 1);

    // The persisted record carries the same scoped identity.
    let record: Value = serde_json::from_str(&generated.frame.record.contents).expect("record");
    assert_eq!(record["identity"]["scope"]["operation"], "deposit");
    assert_eq!(record["identity"]["property"]["kind"], "frame");
    assert_eq!(record["identity"]["scope"]["frame"], json!(fixture.frame));

    // Equal inputs regenerate byte-identically, and the unwind bound is part of the identity.
    assert_eq!(generate(&fixture), generated);
    let unwound = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(5),
            ..request(&fixture, &STATE_FIELDS)
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("generates");
    assert_ne!(
        unwound.frame.identity.options,
        generated.frame.identity.options
    );
}

fn out_of_line_user_crate() -> super::scratch_crate::TemporaryDirectory {
    let user = super::scratch_crate::TemporaryDirectory::new("ir1666-staged-library");
    fs::create_dir_all(user.path.join("src")).unwrap();
    fs::write(
        user.path.join("Cargo.toml"),
        "[package]\nname = 'out-of-line-bank'\nversion = '0.0.0'\nedition = '2021'\n[lib]\nname = 'original_bank'\n",
    ).unwrap();
    fs::write(user.path.join("src/lib.rs"), "pub mod account;").unwrap();
    fs::write(user.path.join("src/account.rs"),
        "pub struct Account { pub balance: i64, pub audit: i64 }\nimpl Account { pub fn deposit(&mut self) { if self.balance < 1_000 { self.balance += 1; } } }",
    ).unwrap();
    user
}

fn out_of_line_link(
    twin: &Twin,
    directory: &std::path::Path,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let balance_view = twin.integer_field_view("balance");
    let audit_view = twin.integer_field_view("audit");
    let relation = format!(
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {{
    type Bank::Account to "account::Account" {{ balance to "balance"{balance_view}; audit to "audit"{audit_view}; }};
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "account::Account::deposit" receiver "self" ();
}}
"#
    );
    capture_recipe::bound_link::link_for(
        twin,
        "BalanceNeverDrops",
        &relation,
        directory,
    )
}

fn out_of_line_link_with_auxiliary_fields(
    twin: &Twin,
    directory: &std::path::Path,
    count: usize,
) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let balance_view = twin.integer_field_view("balance");
    let audit_view = twin.integer_field_view("audit");
    let mappings = (0..count)
        .map(|index| {
            let name = format!("aux_{index:02}");
            format!(r#"{name} to "{name}"{balance_view};"#)
        })
        .collect::<String>();
    let source = format!(
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {{
    type Bank::Account to "account::Account" {{ balance to "balance"{balance_view}; audit to "audit"{audit_view}; {mappings} }};
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "account::Account::deposit" receiver "self" ();
}}
"#
    );
    capture_recipe::bound_link::link_for(twin, "BalanceNeverDrops", &source, directory)
}

#[trace("FR-015-AC-174", "FR-017-AC-74")]
#[test]
#[ignore = "kani lane: run through ix-build with installed Kani"]
fn linked_out_of_line_state_frame_runs_in_the_staged_user_crate() {
    let user = out_of_line_user_crate();
    let twin = Twin::new();
    let link = out_of_line_link(&twin, &user.path);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: link.as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .expect("the out-of-line method generates both state-frame roles");
    assert!(generated
        .frame
        .rust
        .contents
        .contains("::filament_user_crate::account::Account::deposit"));
    let evidence = execute_kani_user_proof(&KaniUserProofRequest {
        manifest_path: &user.path.join("Cargo.toml"),
        harness: filament_contract_codegen::KaniExecutableHarness::StateFrame(&generated.frame),
        installation: &KaniInstallation::discover().expect("installed Kani"),
        cancel: &filament_exact::Cancel::new(),
        home_directory: None,
    })
    .expect("the staged proof runs");
    assert!(
        matches!(evidence.execution.outcome, KaniRunOutcome::Verified),
        "{evidence:?}"
    );
}

#[trace("FR-015-AC-174")]
#[test]
fn linked_nested_declarations_refuse_by_name_before_harness_emission() {
    let user = out_of_line_user_crate();
    let source_path = user.path.join("src/account.rs");
    let original = fs::read_to_string(&source_path).unwrap();
    let twin = Twin::new();
    let link = out_of_line_link(&twin, &user.path);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    for (needle, replacement, reason, element) in [
        ("pub audit", "audit", "inaccessible", "audit"),
        (
            "pub fn deposit",
            "fn deposit",
            "inaccessible",
            "account::Account::deposit",
        ),
        (
            "pub struct Account",
            "#[cfg(test)] pub struct Account",
            "conditional_declaration",
            "account::Account",
        ),
        (
            "impl Account",
            "#[cfg(test)] impl Account",
            "conditional_declaration",
            "account::Account::deposit",
        ),
        (
            "pub fn deposit",
            "#[cfg_attr(test, inline)] pub fn deposit",
            "conditional_declaration",
            "account::Account::deposit",
        ),
        (
            "pub fn deposit",
            "pub fn other",
            "method_outside_type_file",
            "account::Account::deposit",
        ),
    ] {
        fs::write(&source_path, original.replace(needle, replacement)).unwrap();
        if reason == "method_outside_type_file" {
            fs::write(
                user.path.join("src/lib.rs"),
                "pub mod account; mod operation;",
            )
            .unwrap();
            fs::write(
                user.path.join("src/operation.rs"),
                "impl crate::account::Account { pub fn deposit(&mut self) {} }",
            )
            .unwrap();
        }
        let outcome = generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &StateFrameRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                package: &package,
                clause: &clause,
                link: link.as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
            twin.minted_role_identities("BalanceNeverDrops"),
        )
        .unwrap_err();
        let StateFrameRefusal::RuleFunction { source } = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(serde_json::to_value(source.code).unwrap(), reason);
        assert_eq!(source.element, element);
    }
}

/// A frame that grants nothing checks every field, so a different frame is a different proof.
#[trace("FR-015-AC-28", "TC-025")]
#[test]
fn tc_025_the_frame_harness_follows_the_frame_node_not_the_caller() {
    let generated = generate(&emitted_fixture(
        &Twin::build(&[], &CLAUSES, 0),
        "BalanceNeverDrops",
    ));
    assert_eq!(
        generated.frame.identity.property,
        StateFrameProperty::Frame {
            granted: vec![],
            checked: vec!["balance".to_owned(), "audit".to_owned()],
        }
    );
    let frame = &generated.frame.rust.contents;
    assert!(frame.contains("assert!((i128::from(post.balance) == i128::from(pre.balance)),"));
    assert!(frame.contains("assert!((i128::from(post.audit) == i128::from(pre.audit)),"));
}

/// Every shape outside one integer comparison of pre and post reads of one field through
/// `self`, and every frame effect with no finite encoding, is refused by name, with no harness.
/// Each row fails if the refusal it names is removed: the shape would otherwise generate.
#[trace("FR-015-AC-29", "TC-025")]
#[test]
fn tc_025_shapes_without_a_finite_encoding_are_refused_by_name() {
    let refused = |shape: Shape| refusal(&shape, &STATE_FIELDS);
    let with = |variant, edit: fn(Shape) -> Shape| {
        refused(edit(Shape {
            variant,
            ..Shape::HEALTHY
        }))
    };
    let condition_not_supported = |refusal: StateFrameRefusal| {
        matches!(refusal, StateFrameRefusal::ConditionNotSupported { .. })
    };
    let unsupported_effect = |refusal: StateFrameRefusal, expected: UnsupportedFrameEffect| {
        matches!(
            refusal,
            StateFrameRefusal::FrameEffectUnsupported { effect, .. } if effect == expected
        )
    };

    // Not a postcondition.
    assert!(matches!(
        with(2, |shape| Shape { clause: "precondition", ..shape }),
        StateFrameRefusal::NotAPostcondition { clause } if clause == "precondition"
    ));
    // The condition.
    assert_eq!(
        with(3, |shape| Shape {
            condition: Condition::PostGePost,
            ..shape
        }),
        StateFrameRefusal::ObservationsSameSide
    );
    assert_eq!(
        with(4, |shape| Shape {
            condition: Condition::BalanceAgainstAudit,
            ..shape
        }),
        StateFrameRefusal::ObservationsDiffer {
            left: "balance".to_owned(),
            right: "audit".to_owned()
        }
    );
    assert!(condition_not_supported(with(10, |shape| Shape {
        condition: Condition::Negated,
        ..shape
    })));
    assert!(condition_not_supported(with(11, |shape| Shape {
        condition: Condition::BalanceAgainstLiteral,
        ..shape
    })));
    // A read through a second parameter of the object type is not a read of `self`.
    assert!(condition_not_supported(with(12, |shape| Shape {
        condition: Condition::BalanceAgainstOther,
        ..shape
    })));
    // The frame.
    // This synthetic object's model accessor refuses it; `Creates` must remain the first
    // diagnostic instead of an eager model-field lookup pre-empting the frame effect.
    assert!(unsupported_effect(
        with(5, |shape| Shape {
            frame_effect: FrameEffect::Creates,
            ..shape
        }),
        UnsupportedFrameEffect::Creates
    ));
    assert!(unsupported_effect(
        with(7, |shape| Shape {
            frame_effect: FrameEffect::Deletes,
            ..shape
        }),
        UnsupportedFrameEffect::Deletes
    ));
    // A scoped delete is a delete: of the receiver, or of a reference parameter.
    assert!(unsupported_effect(
        with(13, |shape| Shape {
            frame_effect: FrameEffect::DeletesSelf,
            ..shape
        }),
        UnsupportedFrameEffect::Deletes
    ));
    assert!(unsupported_effect(
        with(14, |shape| Shape {
            frame_effect: FrameEffect::DeletesParameter,
            ..shape
        }),
        UnsupportedFrameEffect::Deletes
    ));
    assert!(unsupported_effect(
        with(8, |shape| Shape {
            frame_effect: FrameEffect::GrantsRelationship,
            ..shape
        }),
        UnsupportedFrameEffect::Relationship
    ));
    assert!(unsupported_effect(
        with(9, |shape| Shape {
            frame_effect: FrameEffect::GrantsForeignField,
            ..shape
        }),
        UnsupportedFrameEffect::ForeignField
    ));
}

/// Each field is assumed in the range its own member declares, so two fields with different
/// ranges each keep theirs, and the clause field never takes another field's.
#[trace("FR-015-AC-27", "TC-025")]
#[test]
fn tc_025_each_field_is_assumed_in_its_own_declared_range() {
    let generated = generate(&emitted_fixture(
        &Twin::with_field_ranges((5, 900), (0, 50)),
        "BalanceNeverDrops",
    ));
    let domain = |field: &str, minimum, maximum| StateFieldDomain {
        field: field.to_owned(),
        minimum,
        maximum,
    };
    let expected = vec![domain("balance", 5, 900), domain("audit", 0, 50)];
    assert_eq!(generated.postcondition.identity.domains, expected);
    assert_eq!(generated.frame.identity.domains, expected);
    let post = &generated.postcondition.rust.contents;
    assert!(post.contains("kani::assume(pre.balance >= 5_i64 && pre.balance <= 900_i64);"));
    assert!(post.contains("kani::assume(pre.audit >= 0_i64 && pre.audit <= 50_i64);"));
}

/// Two clauses of one operation share an anchor and frame, yet each harness lands at its own
/// module and record path.
#[trace("FR-015-AC-26", "TC-025")]
#[test]
fn tc_025_two_clauses_of_one_operation_never_share_a_frame_record_path() {
    let twin = Twin::new();
    let first = generate(&emitted_fixture(&twin, "BalanceNeverDrops"));
    let second = generate(&emitted_fixture(&twin, "AuditNeverDrops"));
    assert_eq!(first.frame.identity.scope, second.frame.identity.scope);
    assert_ne!(first.frame.identity.clause, second.frame.identity.clause);
    assert_ne!(first.frame.record.path, second.frame.record.path);
    assert_ne!(first.frame.rust.path, second.frame.rust.path);
}

/// A request that is not well formed, and a node that is not a clause, are refused before any
/// harness is generated.
#[trace("FR-015-AC-29", "TC-025")]
#[test]
fn tc_025_malformed_requests_and_non_clause_nodes_are_refused() {
    let fixture = fixture(&Shape::HEALTHY);
    let refused = |request: StateFrameRequest<'_>| {
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &request,
            crate::common::state_frame_identities::roles(),
        )
        .expect_err("refused")
    };
    assert_eq!(
        refused(StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(0),
            ..request(&fixture, &STATE_FIELDS)
        }),
        StateFrameRefusal::UnwindOutOfRange { unwind: 0 }
    );
    let mut wrong =
        capture_recipe::synthetic_frame_link(&fixture.package, &fixture.clause, "deposit").clone();
    wrong.user_crate = wrong.user_crate.join("missing");
    assert!(matches!(
        refused(StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            link: wrong.as_link(),
            ..request(&fixture, &STATE_FIELDS)
        }),
        StateFrameRefusal::RuleFunction { source } if source.element.ends_with("/missing")
    ));
    let frame_node = refused(StateFrameRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
        clause: &fixture.frame,
        ..request(&fixture, &STATE_FIELDS)
    });
    assert!(matches!(
        frame_node,
        StateFrameRefusal::NotAStateClause { ref semantic_form, .. } if semantic_form == "frame"
    ));
    let absent = package::id(&key(9999));
    assert!(matches!(
        refused(StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            clause: &absent,
            ..request(&fixture, &STATE_FIELDS)
        }),
        StateFrameRefusal::NotLowered { refusal }
            if matches!(*refusal, StateFrameLoweringRefusal::InvalidInput { .. })
    ));
}

/// A field name read from the graph that is not a Rust identifier is a malformed clause at the
/// node: not `InvalidField` and not `ConditionNotSupported`. IR admits a name that is an ASCII
/// identifier but a Rust keyword, so a keyword reaches the engine in a clause's read and in a
/// frame's grant, and each is refused there. A field name the caller supplies that is not an identifier is still
/// `InvalidField`, naming it. Each assertion fails if the refusal moves to the other code.
#[trace("FR-015-AC-67", "TC-025")]
#[test]
fn tc_025_a_non_identifier_graph_field_name_is_a_malformed_clause() {
    let read = Shape {
        variant: 15,
        condition_field: "not-an-identifier",
        ..Shape::HEALTHY
    };
    let (read_fixture, read_ids) = fixture_with_resolver(&read);
    assert_eq!(
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &request(&read_fixture, &STATE_FIELDS),
            crate::common::state_frame_identities::roles()
        )
        .expect_err("the graph field name must be refused"),
        StateFrameRefusal::MalformedClause {
            at: read_ids.resolve(&code_id(read.code(410)))
        }
    );
    // A Rust keyword is not an identifier to `syn` yet is one to IR's own check of a frame's
    // granted name, so IR admits it and the engine alone refuses it: in a read at the read's
    // node, and in a frame's grant at the frame node.
    let keyword_read = Shape {
        variant: 16,
        condition_field: "type",
        ..Shape::HEALTHY
    };
    let (keyword_fixture, keyword_ids) = fixture_with_resolver(&keyword_read);
    assert_eq!(
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &request(&keyword_fixture, &STATE_FIELDS),
            crate::common::state_frame_identities::roles()
        )
        .expect_err("the keyword field name must be refused"),
        StateFrameRefusal::MalformedClause {
            at: keyword_ids.resolve(&code_id(keyword_read.code(410)))
        }
    );
    let keyword_grant = Shape {
        variant: 17,
        condition_field: "type",
        modifies: &["type"],
        ..Shape::HEALTHY
    };
    assert_eq!(
        refusal(&keyword_grant, &STATE_FIELDS),
        StateFrameRefusal::MalformedClause {
            at: fixture(&keyword_grant).frame
        }
    );
}

/// A hand-built model/object_type body cannot supply a range after the model accessor refuses
/// that object. Its apparent bounded members are irrelevant to the typed refusal.
#[trace("FR-015-AC-66", "FR-015-AC-78", "TC-025")]
#[test]
fn tc_025_an_unselected_model_body_never_supplies_a_range() {
    let fixture = fixture(&Shape::HEALTHY);
    assert_eq!(
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &request(&fixture, &STATE_FIELDS),
            crate::common::state_frame_identities::roles()
        )
        .expect_err("the model accessor refuses the body"),
        StateFrameRefusal::BoundNotResolved {
            field: "balance".to_owned(),
            cause: BoundNotResolvedCause::ModelFieldsUnavailable {
                object: fixture.object,
                error: filament_contract_model::CheckedModelFieldsError::NotModelObjectType,
            },
        }
    );
}

// ---- the StateFrame arm of negotiation (IR-461) -----------------------------

/// Every shape the arm's tests negotiate, in one admitted package, each over nodes of its own.
/// The index of a shape in this list is its `const` below.
const PRE: usize = 0;
const OK: usize = 1;
const TWO_FIELDS: usize = 3;
const RELATIONSHIP_FRAME: usize = 4;
const GRANTS_ALL: usize = 5;
const REACHES_FUNCTION: usize = 8;
const NEGATION: usize = 9;
const LITERAL_OPERAND: usize = 10;
const CONJUNCTION: usize = 11;
const OTHER_PARAMETER: usize = 12;
const SAME_SIDE: usize = 13;
const CREATES: usize = 14;
const DELETES: usize = 15;
const FOREIGN_FIELD: usize = 16;
const KEYWORD_READ: usize = 19;
const NEGATION_GRANTS_ALL: usize = 23;
const DELETES_SELF: usize = 24;
const DELETES_PARAMETER: usize = 25;

fn arm_shapes() -> Vec<Shape> {
    let edits: Vec<fn(Shape) -> Shape> = vec![
        |shape| Shape {
            clause: "precondition",
            ..shape
        },
        |shape| shape,
        |shape| Shape {
            member: Member::Literal,
            ..shape
        },
        |shape| Shape {
            condition: Condition::BalanceAgainstAudit,
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::GrantsRelationship,
            ..shape
        },
        |shape| Shape {
            modifies: &["audit", "balance"],
            ..shape
        },
        |shape| Shape {
            balance_bound: None,
            ..shape
        },
        |shape| Shape {
            balance_bound: None,
            audit_unbounded: true,
            ..shape
        },
        |shape| Shape {
            reaches_function: true,
            ..shape
        },
        |shape| Shape {
            condition: Condition::Negated,
            ..shape
        },
        |shape| Shape {
            condition: Condition::BalanceAgainstLiteral,
            ..shape
        },
        |shape| Shape {
            condition: Condition::Conjunction,
            ..shape
        },
        |shape| Shape {
            condition: Condition::BalanceAgainstOther,
            ..shape
        },
        |shape| Shape {
            condition: Condition::PostGePost,
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::Creates,
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::Deletes,
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::GrantsForeignField,
            ..shape
        },
        |shape| Shape {
            member: Member::RationalBound,
            balance_bound: None,
            ..shape
        },
        |shape| Shape {
            member: Member::WideRange,
            balance_bound: None,
            ..shape
        },
        |shape| Shape {
            condition_field: "type",
            ..shape
        },
        |shape| shape,
        |shape| shape,
        |shape| shape,
        |shape| Shape {
            condition: Condition::Negated,
            modifies: &["audit", "balance"],
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::DeletesSelf,
            ..shape
        },
        |shape| Shape {
            frame_effect: FrameEffect::DeletesParameter,
            ..shape
        },
    ];
    edits
        .into_iter()
        .enumerate()
        .map(|(index, edit)| {
            let scope = u32::try_from(index + 1).expect("a small index");
            edit(Shape {
                variant: 40 + scope,
                scope,
                ..Shape::HEALTHY
            })
        })
        .collect()
}

/// A package of the selected shapes, with their original arm-table indices.
struct World {
    package: CheckedPackageV2,
    ids: BTreeMap<usize, Ids>,
    function: CheckedNodeId,
}

fn world_for(indices: &[usize]) -> World {
    let shapes = arm_shapes();
    let selected = indices
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|index| (index, &shapes[index]))
        .collect::<Vec<_>>();
    // The selected shape group can exceed the default byte ceiling. Each test selects only the
    // shapes whose clauses it uses.
    let limits = CheckedPackageReadLimits {
        bytes: 8 << 20,
        ..CheckedPackageReadLimits::bounded()
    };
    let (package, fixture_ids) =
        package_of(&selected.iter().map(|(_, shape)| *shape).collect::<Vec<_>>())
            .admit_with_resolved(limits);
    World {
        package,
        function: fixture_ids.resolve(&code_id(FUNCTION)),
        ids: selected
            .iter()
            .map(|(index, shape)| (*index, ids(shape).resolved(&fixture_ids)))
            .collect(),
    }
}

impl World {
    fn ids(&self, shape: usize) -> &Ids {
        &self.ids[&shape]
    }
}

/// The fields of a `StateFrame` item, so a test can change one and keep the rest.
#[derive(Clone, Copy)]
struct Spec<'a> {
    package: &'a CheckedPackageV2,
    clause: &'a CheckedNodeId,
    role: StateFrameRole,
    link: filament_contract_codegen::RuleFunctionLink<'a>,
}

impl<'a> Spec<'a> {
    fn item(self) -> ObligationItem<'a> {
        ObligationItem::StateFrame {
            package: self.package,
            clause: self.clause,
            role: self.role,
            obligation: crate::common::state_frame_identities::for_role(self.role),
            link: self.link,
        }
    }
}

fn selected_spec<'a>(
    package: &'a CheckedPackageV2,
    clause: &'a CheckedNodeId,
    role: StateFrameRole,
    _state_fields: &[&str],
) -> Spec<'a> {
    Spec {
        package,
        clause,
        role,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            package, clause, "deposit",
        )
        .as_link(),
    }
}

fn spec(world: &World, shape: usize, role: StateFrameRole) -> Spec<'_> {
    Spec {
        package: &world.package,
        clause: &world.ids(shape).clause,
        role,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &world.package,
            &world.ids(shape).clause,
            "deposit",
        )
        .as_link(),
    }
}

fn item(world: &World, shape: usize, role: StateFrameRole) -> ObligationItem<'_> {
    spec(world, shape, role).item()
}

fn negotiate(items: &[ObligationItem<'_>]) -> KaniObligationOutcome {
    negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("a well-formed request")
}

/// The record `item` has in a request holding it alone, placed at `request_index`.
fn alone(item: ObligationItem<'_>, request_index: usize) -> ObligationRecord {
    let record = negotiate(&[item]).records()[0].clone();
    ObligationRecord {
        request_index,
        ..record
    }
}

fn refusal_of(record: &ObligationRecord) -> &StateFrameRefusal {
    match &record.disposition {
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::StateFrameRefused { refusal },
        } => refusal,
        other => panic!("expected unsupported state_frame_refused, got {other:?}"),
    }
}

fn is_supported(record: &ObligationRecord) -> bool {
    matches!(record.disposition, ObligationDisposition::Supported { .. })
}

fn emitted_state_frame(
    outcome: KaniObligationOutcome,
) -> (Vec<ObligationRecord>, Vec<StateFrameHarness>) {
    match outcome {
        KaniObligationOutcome::Emitted {
            records,
            state_frame_harnesses,
            ..
        } => (records, state_frame_harnesses),
        KaniObligationOutcome::Rejected { records } => panic!("unexpected rejection: {records:#?}"),
    }
}

/// One record per item in request order, `postcondition` for the contract role and `frame` for
/// the frame role, whatever an earlier item's refusal: a request of three refused items has three
/// records, and each later item's record is the record it has alone. An implementation that
/// returns at the first refusal reads one record, and fails the counts here.
#[trace("FR-015-AC-59", "TC-025")]
#[test]
fn tc_025_every_state_frame_item_has_a_record_whatever_an_earlier_item_refused() {
    use StateFrameRole::{Contract, Frame};
    let twin = Twin::with_unbounded_audit_clause();
    let (package, balance) = twin.emitted_package("BalanceNeverDrops");
    let (audit_package, audit) = twin.emitted_package("AuditNeverDrops");
    let (also_package, also) = twin.emitted_package("BalanceAlso");
    assert_eq!(package.name(), audit_package.name());
    assert_eq!(package.lock(), audit_package.lock());
    assert_eq!(package.name(), also_package.name());
    assert_eq!(package.lock(), also_package.lock());
    let items = [
        selected_spec(&package, &audit, Contract, &STATE_FIELDS).item(),
        selected_spec(&package, &balance, Contract, &STATE_FIELDS).item(),
        selected_spec(&package, &balance, Frame, &STATE_FIELDS).item(),
        selected_spec(&package, &also, Frame, &["balance"]).item(),
        selected_spec(&package, &audit, Frame, &STATE_FIELDS).item(),
    ];
    let (records, harnesses) = emitted_state_frame(negotiate(&items));
    assert_eq!(records.len(), items.len(), "one record per item");
    assert_eq!(
        records
            .iter()
            .map(|record| record.request_index)
            .collect::<Vec<_>>(),
        (0..items.len()).collect::<Vec<_>>()
    );
    let kinds = records.iter().map(|record| record.kind).collect::<Vec<_>>();
    let (post, frame) = (
        Some(ObligationKind::Postcondition),
        Some(ObligationKind::Frame),
    );
    assert_eq!(kinds, [post, post, frame, frame, frame]);
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::RequiresBound { .. }
    ));
    let supported = records.iter().map(is_supported).collect::<Vec<_>>();
    assert_eq!(supported, [false, true, true, false, false]);
    assert!(matches!(
        refusal_of(&records[3]),
        StateFrameRefusal::NothingForbidden { .. }
    ));
    assert!(matches!(
        records[4].disposition,
        ObligationDisposition::RequiresBound { .. }
    ));
    assert_eq!(harnesses.len(), 2, "one harness per supported record");
    // Each later item's record is the record it has alone.
    for (index, item) in items.iter().enumerate().skip(1) {
        assert_eq!(records[index], alone(*item, index), "item {index}");
    }

    // Three refused items are three records.
    let refused = [items[0], items[3], items[4]];
    let outcome = negotiate(&refused);
    assert_eq!(outcome.records().len(), 3);
    assert!(outcome.records().iter().all(|record| !is_supported(record)));

    // A later invalid item is a record too, and the request is rejected with every record.
    let bad_path = Spec {
        package: &package,
        clause: &also,
        role: Contract,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &package, &also, "deposit",
        )
        .as_link(),
    }
    .item();
    let outcome = negotiate(&[items[0], bad_path]);
    let KaniObligationOutcome::Rejected { records } = outcome else {
        panic!("an invalid item rejects the request");
    };
    assert_eq!(records.len(), 2);
    assert_eq!(records[1], alone(bad_path, 1));
}

/// A supported item's harness leaves in `state_frame_harnesses`, in request order and
/// byte-identical to the harness `generate_state_frame_obligations` returns for its clause and
/// role; the record carries its symbol. The harness calls the item's own subject path, and the
/// request's `subject_path` is not read.
///
/// This integration test is traced only to TC-025: it compares with the public two-role entry,
/// while the crate-internal role-parity test backs FR-015-AC-60 by comparing both direct roles
/// with their negotiated items over a FSL-emitted fixture.
#[trace("TC-025")]
#[test]
fn tc_025_a_supported_state_frame_item_returns_the_harness_the_engine_generates() {
    use StateFrameRole::{Contract, Frame};
    let fixture = emitted_fixture(&Twin::new(), "BalanceNeverDrops");
    let selected = |role| ObligationItem::StateFrame {
        package: &fixture.package,
        clause: &fixture.clause,
        role,
        obligation: crate::common::state_frame_identities::for_role(role),
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &fixture.package,
            &fixture.clause,
            "deposit",
        )
        .as_link(),
    };
    let items = [selected(Frame), selected(Contract)];
    let (records, harnesses) = emitted_state_frame(negotiate(&items));
    let engine = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &fixture.package,
            clause: &fixture.clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &fixture.package,
                &fixture.clause,
                "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("the selected clause generates");
    // Request order: the frame item came first.
    assert_eq!(
        harnesses,
        vec![engine.frame.clone(), engine.postcondition.clone()]
    );
    for (record, harness) in records.iter().zip(&harnesses) {
        assert_eq!(
            record.disposition,
            ObligationDisposition::Supported {
                harness_symbol: harness.identity.harness_symbol.clone()
            }
        );
    }
    // The harness calls the item's own subject, never the request's.
    let own_subject = Spec {
        package: &fixture.package,
        clause: &fixture.clause,
        role: Contract,
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &fixture.package,
            &fixture.clause,
            "withdraw",
        )
        .as_link(),
    }
    .item();
    let (_, harnesses) = emitted_state_frame(negotiate(&[own_subject]));
    let source = &harnesses[0].rust.contents;
    assert!(source.contains("::filament_user_crate::Account::withdraw(&mut post)"));
    assert!(!source.contains(REQUEST_SUBJECT));
    assert_eq!(
        harnesses[0].identity.subject_path,
        "::filament_user_crate::Account::withdraw"
    );
}

/// An unbounded integer read gives IR's lowering `RequiresBound` record. Both roles carry its
/// exact type identity, while a bounded sibling clause in the same selected package still emits.
#[trace("FR-015-AC-61", "TC-025")]
#[test]
fn tc_025_a_state_frame_item_with_no_bound_is_requires_bound() {
    use StateFrameRole::{Contract, Frame};
    let twin = Twin::with_unbounded_audit_clause();
    let (package, audit) = twin.emitted_package("AuditNeverDrops");
    let balance = twin.emitted_package("BalanceNeverDrops").1;
    let expected = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &audit,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &audit, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect_err("the unbounded audit read does not lower");
    let unbounded_type = match expected {
        StateFrameRefusal::NotLowered { refusal } => match *refusal {
            StateFrameLoweringRefusal::RequiresBound { unbounded_type, .. } => unbounded_type,
            other => panic!("expected RequiresBound, got {other:?}"),
        },
        other => panic!("expected a lowering refusal, got {other:?}"),
    };
    let items = [
        selected_spec(&package, &audit, Contract, &STATE_FIELDS).item(),
        selected_spec(&package, &audit, Frame, &STATE_FIELDS).item(),
        selected_spec(&package, &balance, Frame, &STATE_FIELDS).item(),
    ];
    let (records, harnesses) = emitted_state_frame(negotiate(&items));
    let requires_bound = |record: &ObligationRecord| match &record.disposition {
        ObligationDisposition::RequiresBound { unbounded_type } => unbounded_type.clone(),
        other => panic!("expected requires_bound, got {other:?}"),
    };
    assert_eq!(requires_bound(&records[0]), unbounded_type);
    assert_eq!(requires_bound(&records[1]), unbounded_type);
    assert!(is_supported(&records[2]));
    assert_eq!(harnesses.len(), 1);
    assert_eq!(harnesses[0].identity.clause, balance);
}

/// A lowering record for an unsupported family is `unsupported` `NoFiniteEncoding` naming the
/// record's node and family, and a node that is not a `state_clause` is `UnknownNodeKind`; neither
/// has a harness.
#[trace("FR-015-AC-62", "TC-025")]
#[test]
fn tc_025_a_state_frame_item_outside_the_encoding_has_a_named_reason() {
    use StateFrameRole::{Contract, Frame};
    let world = world_for(&[OK, REACHES_FUNCTION]);
    let frame_node = Spec {
        clause: &world.ids(OK).frame,
        ..spec(&world, OK, Contract)
    }
    .item();
    let items = [
        item(&world, REACHES_FUNCTION, Contract),
        item(&world, REACHES_FUNCTION, Frame),
        frame_node,
    ];
    let (records, harnesses) = emitted_state_frame(negotiate(&items));
    let no_finite_encoding = ObligationDisposition::Unsupported {
        reason: UnsupportedObligation::NoFiniteEncoding {
            node_id: world.function.clone(),
            node_tag: "function",
        },
    };
    assert_eq!(records[0].disposition, no_finite_encoding);
    assert_eq!(records[1].disposition, no_finite_encoding);
    assert_eq!(
        records[2].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::UnknownNodeKind {
                node_id: world.ids(OK).frame.clone(),
                node_tag: "state".to_owned(),
                semantic_form: "frame".to_owned(),
            }
        }
    );
    assert!(harnesses.is_empty());
}

/// Every shape the arm does not render is `unsupported` `StateFrameRefused` carrying the
/// engine's refusal, never `NoFiniteEncoding`, and has no harness. Each row names the role whose
/// harness the ground refuses; the rows that ground both roles are asked of both. A row fails if
/// its refusal moves to another reason or to another variant.
#[trace("FR-015-AC-63", "TC-025")]
#[test]
fn tc_025_a_state_frame_item_the_arm_does_not_render_carries_the_engines_refusal() {
    use StateFrameRole::{Contract, Frame};
    type Check = fn(&StateFrameRefusal) -> bool;
    let rows: Vec<(&str, usize, StateFrameRole, Check)> = vec![
        ("negation", NEGATION, Contract, |refusal| {
            matches!(refusal, StateFrameRefusal::ConditionNotSupported { .. })
        }),
        ("literal operand", LITERAL_OPERAND, Contract, |refusal| {
            matches!(refusal, StateFrameRefusal::ConditionNotSupported { .. })
        }),
        (
            "operator outside the six",
            CONJUNCTION,
            Contract,
            |refusal| matches!(refusal, StateFrameRefusal::ConditionNotSupported { .. }),
        ),
        ("another parameter", OTHER_PARAMETER, Contract, |refusal| {
            matches!(refusal, StateFrameRefusal::ConditionNotSupported { .. })
        }),
        ("two fields", TWO_FIELDS, Contract, |refusal| {
            matches!(
                refusal,
                StateFrameRefusal::ObservationsDiffer { left, right }
                    if left == "balance" && right == "audit"
            )
        }),
        ("one side twice", SAME_SIDE, Contract, |refusal| {
            matches!(refusal, StateFrameRefusal::ObservationsSameSide)
        }),
        ("frame creates", CREATES, Frame, |refusal| {
            matches!(
                refusal,
                StateFrameRefusal::FrameEffectUnsupported {
                    effect: UnsupportedFrameEffect::Creates,
                    ..
                }
            )
        }),
        ("frame deletes", DELETES, Frame, |refusal| {
            matches!(
                refusal,
                StateFrameRefusal::FrameEffectUnsupported {
                    effect: UnsupportedFrameEffect::Deletes,
                    ..
                }
            )
        }),
        ("frame deletes self", DELETES_SELF, Frame, |refusal| {
            matches!(
                refusal,
                StateFrameRefusal::FrameEffectUnsupported {
                    effect: UnsupportedFrameEffect::Deletes,
                    ..
                }
            )
        }),
        (
            "frame deletes a parameter",
            DELETES_PARAMETER,
            Frame,
            |refusal| {
                matches!(
                    refusal,
                    StateFrameRefusal::FrameEffectUnsupported {
                        effect: UnsupportedFrameEffect::Deletes,
                        ..
                    }
                )
            },
        ),
        (
            "frame grants a relationship",
            RELATIONSHIP_FRAME,
            Frame,
            |refusal| {
                matches!(
                    refusal,
                    StateFrameRefusal::FrameEffectUnsupported {
                        effect: UnsupportedFrameEffect::Relationship,
                        ..
                    }
                )
            },
        ),
        (
            "frame grants a foreign field",
            FOREIGN_FIELD,
            Frame,
            |refusal| {
                matches!(
                    refusal,
                    StateFrameRefusal::FrameEffectUnsupported {
                        effect: UnsupportedFrameEffect::ForeignField,
                        ..
                    }
                )
            },
        ),
        ("frame grants every field", GRANTS_ALL, Frame, |refusal| {
            matches!(refusal, StateFrameRefusal::NothingForbidden { .. })
        }),
        // Grounds of the clause itself refuse both roles.
        ("a precondition, contract", PRE, Contract, |refusal| {
            matches!(refusal, StateFrameRefusal::NotAPostcondition { .. })
        }),
        ("a precondition, frame", PRE, Frame, |refusal| {
            matches!(refusal, StateFrameRefusal::NotAPostcondition { .. })
        }),
        (
            "a malformed read, contract",
            KEYWORD_READ,
            Contract,
            |refusal| matches!(refusal, StateFrameRefusal::MalformedClause { .. }),
        ),
        ("a malformed read, frame", KEYWORD_READ, Frame, |refusal| {
            matches!(refusal, StateFrameRefusal::MalformedClause { .. })
        }),
    ];
    // Each group is one request over one package. Small packages keep the reader-oracle fixture
    // comfortably below its cumulative work cap without changing any row's refusal assertion.
    let mut checked_creates = false;
    for group in rows.chunks(4) {
        let world = world_for(
            &group
                .iter()
                .map(|(_, shape, _, _)| *shape)
                .collect::<Vec<_>>(),
        );
        let items = group
            .iter()
            .map(|(_, shape, role, _)| item(&world, *shape, *role))
            .collect::<Vec<_>>();
        let (records, harnesses) = emitted_state_frame(negotiate(&items));
        assert_eq!(records.len(), group.len());
        assert!(harnesses.is_empty(), "no refused item has a harness");
        for ((label, shape, _, check), record) in group.iter().zip(&records) {
            assert!(
                check(refusal_of(record)),
                "{label}: got {:?}",
                record.disposition
            );
            if *shape == CREATES {
                // The effect a frame refusal names is the frame's own node.
                let StateFrameRefusal::FrameEffectUnsupported { frame, .. } = refusal_of(record)
                else {
                    panic!("a frame effect");
                };
                assert_eq!(frame, &world.ids(CREATES).frame);
                checked_creates = true;
            }
        }
    }
    assert!(checked_creates, "the frame-creates row was checked");
}

/// An invalid item is a record of its own with its own code, the request is `Rejected` with every
/// item's record, and a supported item of the request is accounted but its bytes are withheld.
#[trace("FR-015-AC-64", "TC-025")]
#[test]
fn tc_025_an_invalid_state_frame_item_rejects_the_request_with_every_record() {
    use StateFrameRole::{Contract, Frame};
    let twin = Twin::with_distinct_balance_clauses();
    let fixture = emitted_fixture(&twin, "BalanceNeverDrops");
    let other = emitted_fixture(
        &Twin::build(&[], &CLAUSES, 0).with_source_identity("test:state-frame-other"),
        "BalanceNeverDrops",
    );
    let absent = package::id(&key(9999));
    let items = [
        selected_spec(&fixture.package, &fixture.clause, Contract, &STATE_FIELDS).item(),
        Spec {
            clause: &absent,
            ..selected_spec(&fixture.package, &fixture.clause, Frame, &STATE_FIELDS)
        }
        .item(),
        selected_spec(&fixture.package, &fixture.clause, Contract, &STATE_FIELDS).item(),
        Spec {
            package: &other.package,
            clause: &other.clause,
            ..selected_spec(&fixture.package, &fixture.clause, Frame, &STATE_FIELDS)
        }
        .item(),
    ];
    let KaniObligationOutcome::Rejected { records } = negotiate(&items) else {
        panic!("an invalid item rejects the request, and a rejection carries no harness");
    };
    assert_eq!(records.len(), items.len());
    let invalid = |record: &ObligationRecord| match &record.disposition {
        ObligationDisposition::InvalidRequest { reason } => reason.clone(),
        other => panic!("expected invalid_request, got {other:?}"),
    };
    assert!(is_supported(&records[0]), "accounted though withheld");
    assert_eq!(invalid(&records[1]), InvalidObligationItem::UnknownNode);
    assert_eq!(
        invalid(&records[2]),
        InvalidObligationItem::DuplicateItem { first_index: 0 }
    );
    assert_eq!(
        invalid(&records[3]),
        InvalidObligationItem::MixedStatePackages
    );
}

/// A request holding `StateFrame` items is refused whole, with the existing error and no record,
/// for no items, too many items and an unwind bound outside the range.
#[trace("FR-015-AC-65", "TC-025")]
#[test]
fn tc_025_a_state_frame_request_is_refused_whole_for_the_requests_own_faults() {
    let world = world_for(&[OK]);
    let one = [item(&world, OK, StateFrameRole::Contract)];
    let refuse = |items: &[ObligationItem<'_>], unwind: u32| {
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
            },
        )
        .expect_err("the request is refused")
    };
    assert_eq!(refuse(&[], 4), KaniObligationError::EmptyRequest);
    let too_many = vec![one[0]; MAX_OBLIGATION_ITEMS + 1];
    assert_eq!(
        refuse(&too_many, 4),
        KaniObligationError::TooManyItems {
            count: MAX_OBLIGATION_ITEMS + 1
        }
    );
    assert_eq!(
        refuse(&one, 0),
        KaniObligationError::InvalidUnwind { unwind: 0 }
    );
    assert_eq!(
        refuse(&one, MAX_OBLIGATION_UNWIND + 1),
        KaniObligationError::InvalidUnwind {
            unwind: MAX_OBLIGATION_UNWIND + 1
        }
    );
}

/// The single-clause entry names the refusal it always named first for a clause both roles
/// refuse: the condition's shape before a frame granting every model field. The first assertion
/// fails if the roles are simply run frame-first; the second pins the no-forbidden-field refusal.
#[trace("FR-015-AC-29", "TC-025")]
#[test]
fn tc_025_the_single_clause_entry_keeps_its_first_refusal_when_both_roles_refuse() {
    let world = world_for(&[NEGATION_GRANTS_ALL, GRANTS_ALL]);
    let refuse = |shape: usize, _fields: &[&str]| {
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &StateFrameRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                package: &world.package,
                clause: &world.ids(shape).clause,
                link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                    &world.package,
                    &world.ids(shape).clause,
                    "deposit",
                )
                .as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
            crate::common::state_frame_identities::roles(),
        )
        .expect_err("both roles refuse")
    };
    // A negation (contract) on a frame granting every field (frame).
    assert!(matches!(
        refuse(NEGATION_GRANTS_ALL, &STATE_FIELDS),
        StateFrameRefusal::ConditionNotSupported { .. }
    ));
    // A frame that grants every model field has no forbidden field regardless of the caller list.
    let all_fields = emitted_fixture(
        &Twin::build(&["audit", "balance"], &[CLAUSES[0]], 0),
        "BalanceNeverDrops",
    );
    let all_fields_refusal = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &request(&all_fields, &[]),
        crate::common::state_frame_identities::roles(),
    )
    .expect_err("a frame granting every model field has no forbidden field");
    assert!(
        matches!(
            all_fields_refusal,
            StateFrameRefusal::NothingForbidden { .. }
        ),
        "{all_fields_refusal:?}"
    );
}

/// The two roles of a clause settle independently: a frame granting every field leaves the
/// contract item `supported`, a negation leaves the frame item `supported`, and a refused
/// lowering refuses both alike. `generate_state_frame_obligations` returns the refusal of the
/// failing role, and a supported harness is the role's own.
///
/// This integration test is traced only to TC-025: it checks harness role and clause, while the
/// crate-internal role-parity test backs FR-015-AC-68 with direct `generate_state_frame_role`
/// comparisons over the same FSL-emitted fixture.
#[trace("TC-025")]
#[test]
fn tc_025_the_two_roles_of_a_state_clause_settle_independently() {
    use StateFrameRole::{Contract, Frame};
    let engine = |fixture: &Fixture| {
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &StateFrameRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                package: &fixture.package,
                clause: &fixture.clause,
                link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                    &fixture.package,
                    &fixture.clause,
                    "deposit",
                )
                .as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
            crate::common::state_frame_identities::roles(),
        )
        .expect_err("the clause has a role the engine refuses")
    };
    let roles = |fixture: &Fixture| {
        let items = [
            selected_spec(&fixture.package, &fixture.clause, Contract, &STATE_FIELDS).item(),
            selected_spec(&fixture.package, &fixture.clause, Frame, &STATE_FIELDS).item(),
        ];
        emitted_state_frame(negotiate(&items))
    };
    let all = emitted_fixture(
        &Twin::build(&["balance", "audit"], &[CLAUSES[0]], 0),
        "BalanceNeverDrops",
    );
    let (records, harnesses) = roles(&all);
    assert_eq!(
        records.iter().map(is_supported).collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(harnesses.len(), 1);
    assert!(matches!(
        harnesses[0].identity.property,
        StateFrameProperty::Postcondition { .. }
    ));
    assert_eq!(harnesses[0].identity.clause, all.clause);
    assert_eq!(&engine(&all), refusal_of(&records[1]));

    let negated = emitted_fixture(&Twin::with_negated_balance_clause(), "BalanceNeverDrops");
    let (records, harnesses) = roles(&negated);
    assert_eq!(
        records.iter().map(is_supported).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(harnesses.len(), 1);
    assert!(matches!(
        harnesses[0].identity.property,
        StateFrameProperty::Frame { .. }
    ));
    assert_eq!(harnesses[0].identity.clause, negated.clause);
    assert_eq!(&engine(&negated), refusal_of(&records[0]));

    let unbounded = emitted_fixture(&Twin::with_unbounded_audit_clause(), "AuditNeverDrops");
    let (records, harnesses) = roles(&unbounded);
    assert_eq!(
        records.iter().map(is_supported).collect::<Vec<_>>(),
        [false, false]
    );
    assert!(harnesses.is_empty());
    // A refused lowering refuses both items alike.
    assert_eq!(records[0].disposition, records[1].disposition);
    assert!(matches!(
        engine(&unbounded),
        StateFrameRefusal::NotLowered { .. }
    ));
}

/// `replay_frame` refuses an envelope whose `clause_node` or `occurrence_key` is not its
/// payload's, naming both; the same run with an agreeing envelope replays, so each refusal is the
/// difference and not the run.
#[trace("TC-025")]
#[test]
fn tc_025_replay_frame_refuses_an_envelope_that_disagrees_with_its_payload() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let invocation = twin.invocation("account", (5, 0), (6, 0));
    assert!(twin
        .replay_tampered(&invocation, "account", "audit", &run, Tamper::Nothing)
        .is_ok());

    let clause = twin.replay_tampered(&invocation, "account", "audit", &run, Tamper::ClauseNode);
    assert!(matches!(
        clause,
        Err(ReplayRefusal::FrameIdentity(mismatch))
            if matches!(*mismatch, FrameIdentityMismatch::EnvelopeFrame { .. })
    ));
    let occurrence =
        twin.replay_tampered(&invocation, "account", "audit", &run, Tamper::Occurrence);
    assert!(matches!(
        occurrence,
        Err(ReplayRefusal::FrameIdentity(mismatch))
            if matches!(*mismatch, FrameIdentityMismatch::EnvelopeOccurrence { .. })
    ));
}

/// The frame-replay payload's identities are FSL's answer for the operation, and the envelope
/// names the payload's own frame node and frame occurrence.
#[trace("FR-015-AC-33", "FR-015-AC-34", "TC-025")]
#[test]
fn tc_025_the_frame_replay_envelope_names_the_payloads_frame_and_occurrence() {
    let twin = Twin::new();
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let replay = twin.frame_replay(&invocation, "account", "audit", &forbidden_run(&twin));
    let payload = replay.packet.family_payload.as_ref().expect("a payload");
    assert_ne!(payload.anchor, payload.frame);
    assert_eq!(payload.occurrence.node(), &payload.frame);
    assert_eq!(replay.packet.clause_node.as_ref(), Some(&payload.frame));
    assert_eq!(
        replay.packet.occurrence_key.as_ref(),
        Some(&payload.occurrence)
    );
}

/// The non-Kani frame path prepares an E9 request with FSL's call-site identities; the caller
/// dispatches it to `fsl_replay::replay_frame` and settles the successful result.
#[trace("TC-035", "FR-015-AC-33", "FR-024-AC-6", "FR-024-AC-41")]
#[test]
fn ir492_tc_035_public_frame_request_settles_as_reproduced() {
    let twin = Twin::new();
    let site = twin.operation_site("deposit").expect("operation site");
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let replay = twin.frame_replay(&invocation, "account", "audit", &forbidden_run(&twin));
    let payload = replay
        .packet
        .family_payload
        .as_ref()
        .expect("frame payload");
    assert_eq!(payload.frame, site.frame);
    assert_eq!(payload.anchor, site.anchor);
    assert_eq!(payload.occurrence, site.frame_occurrence);
    assert_eq!(replay.packet.clause_node, Some(site.frame));
    assert_eq!(
        replay.packet.replay_target.frame_operation.as_ref(),
        Some(&site.frame_operation)
    );
    assert!(replay.packet.replay_target.function.is_none());
    assert!(replay.packet.replay_target.state_clause.is_none());
    assert_eq!(
        replay.wire.replay_target.members,
        replay.packet.replay_target
    );
    assert!(!replay.wire.replay_target.arguments);
    assert!(replay.wire.replay_target.occurrence_key.is_none());
    assert_eq!(
        replay.packet.occurrence_key.as_ref(),
        Some(&site.frame_occurrence)
    );
    let (wire, model_packages, envelope, limits, _unranged) = replay
        .prepare_e9()
        .expect("Codegen prepares the public frame request")
        .into_parts();
    let result = fsl_replay::replay_frame(wire, &model_packages, &envelope, limits)
        .expect("Driver's FSL call admits the frame envelope");
    let outcome = Ok(ReplayE9Result::Frame(Box::new(result)));
    let settlement = filament_contract_codegen::replay_settlement(&outcome);
    assert!(matches!(settlement, ReplaySettlement::Reproduced));
}

/// The driver-supplied typed target, including its declaring owner, is the value sent to FSL.
#[trace("FR-024-AC-54", "TC-035")]
#[test]
fn tc_035_selected_frame_target_reaches_packet_and_request() {
    let twin = Twin::new();
    let site = twin.operation_site("deposit").expect("FSL operation site");
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let replay = twin.frame_replay(&invocation, "account", "audit", &forbidden_run(&twin));
    assert_eq!(
        replay.packet.replay_target.frame_operation,
        Some(site.frame_operation.clone())
    );
    assert_eq!(
        replay.wire.replay_target.members.frame_operation,
        Some(site.frame_operation)
    );
    assert_eq!(replay.packet.occurrence_key, Some(site.frame_occurrence));
}

/// Selecting a subtype preserves the operation's declaring owner in the supplied FSL target.
#[trace("FR-024-AC-54", "TC-035")]
#[test]
fn tc_035_inherited_frame_target_retains_declaring_owner() {
    let twin = Twin::with_inherited_account();
    let declared = twin.operation_site("deposit").expect("declared operation");
    let inherited = twin
        .operation_site_for_object("ChildAccount", "deposit")
        .expect("inherited operation");
    assert_eq!(inherited.frame_operation, declared.frame_operation);
    assert_ne!(
        inherited.frame_operation.object.segments()[1].as_str(),
        "ChildAccount"
    );
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let run = forbidden_run(&twin);
    let replay = twin
        .try_frame_replay_with_target_edit(
            ("ChildAccount", "deposit"),
            &invocation,
            "account",
            "audit",
            &run,
            (
                native_twin::frame_decode_limits(),
                native_twin::frame_decode_limits(),
            ),
            |_, _, _| {},
        )
        .expect("the inherited frame target binds");
    assert_eq!(
        replay.packet.replay_target.frame_operation,
        Some(declared.frame_operation.clone())
    );
    assert_eq!(
        replay.wire.replay_target.members.frame_operation,
        Some(declared.frame_operation)
    );
    assert_eq!(
        replay.packet.occurrence_key,
        Some(inherited.frame_occurrence)
    );
}

/// Inherited state is read from the selected FSL receiver view: `audit` retains its base owner
/// while the redefined `balance` uses the narrowed effective range on the middle type.
#[trace("FR-015-AC-39", "FR-015-AC-77", "FR-015-AC-79", "TC-025")]
#[test]
fn selected_two_level_inherited_frame_uses_effective_fields_and_explicit_rust_names() {
    let twin = Twin::new().with_two_level_inherited_fields();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let selected_object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            format!("{:?}", node.node_id).contains("Name(\"ix://test/bank/Account\")")
                && package.model_object_fields(&node.node_id).is_ok()
        })
        .expect("selected account object node")
        .node_id
        .clone();
    let graph_node = |name: &str| {
        package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "model"
                    && node.semantic_form.as_ref() == "object_type"
                    && format!("{:?}", node.node_id)
                        .contains(&format!("Name(\"ix://test/bank/{name}\")"))
            })
            .unwrap_or_else(|| panic!("{name} graph node"))
            .node_id
            .clone()
    };
    let base_owner = graph_node("BaseAccount");
    let middle_owner = graph_node("MiddleAccount");
    assert_ne!(selected_object, base_owner);
    assert_ne!(selected_object, middle_owner);
    let fields = package
        .model_object_fields(&selected_object)
        .expect("effective selected-object fields");
    let balance = fields.field("balance").expect("narrowed balance");
    let audit = fields.field("audit").expect("two-level inherited audit");
    assert!(matches!(
        balance.member_type(),
        Some(CheckedMemberType::IntRange {
            lower: 0,
            upper: 500
        })
    ));
    assert_eq!(balance.declaring_node_id(), &middle_owner);
    assert_eq!(audit.declaring_node_id(), &base_owner);

    let relation = r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
}
"#;
    let link = capture_recipe::bound_link::link_for(
        &twin,
        "BalanceNeverDrops",
        relation,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    );
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: SMALL_FRAME_CEILINGS,
            package: &package,
            clause: &clause,
            link: link.as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .expect("the emitted inherited frame generates");
    assert_eq!(generated.frame.identity.scope.object, selected_object);
    assert_eq!(
        generated.postcondition.identity.scope.object,
        selected_object
    );
    assert_eq!(
        generated.postcondition.identity.state_fields,
        generated.frame.identity.state_fields
    );
    assert_eq!(
        generated.postcondition.identity.domains,
        generated.frame.identity.domains
    );
    let audit_domain = generated
        .frame
        .identity
        .domains
        .iter()
        .find(|domain| domain.field == "audit")
        .expect("inherited audit domain");
    assert_eq!((audit_domain.minimum, audit_domain.maximum), (0, 1000));
    let balance_domain = generated
        .frame
        .identity
        .domains
        .iter()
        .find(|domain| domain.field == "balance")
        .expect("narrowed balance domain");
    assert_eq!((balance_domain.minimum, balance_domain.maximum), (0, 500));
    assert_eq!(generated.frame.identity.state_fields, ["balance", "audit"]);
    assert_eq!(
        generated.postcondition.identity.state_fields,
        ["balance", "audit"]
    );
    let site = twin.operation_site("deposit").expect("located operation");
    let call_site_node = |view| {
        package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                package
                    .structural_key(&node.node_id)
                    .is_some_and(|key| native_twin::node_matches_site(key, view))
            })
            .expect("call_site node")
            .node_id
            .clone()
    };
    let expected_anchor = call_site_node(site.anchor.view());
    let expected_frame = call_site_node(site.frame.view());
    for scope in [
        &generated.frame.identity.scope,
        &generated.postcondition.identity.scope,
    ] {
        assert_eq!(scope.anchor, expected_anchor);
        assert_eq!(scope.frame, expected_frame);
    }
    assert!(generated.frame.rust.contents.contains("audit"));
    assert!(generated.frame.rust.contents.contains("balance"));

    let linked = generated_from_twin(
        &twin,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        "crate::subject::Account::deposit_narrow_range",
    );
    assert!(linked
        .postcondition
        .rust
        .contents
        .contains("Account::deposit_narrow_range"));

    let missing_audit_mapping = r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
}
"#;
    let wrong_link = capture_recipe::bound_link::link_for(
        &twin,
        "BalanceNeverDrops",
        missing_audit_mapping,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    );
    let refusal = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: SMALL_FRAME_CEILINGS,
            package: &package,
            clause: &clause,
            link: wrong_link.as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .expect_err("an inherited field without an explicit Rust binding refuses");
    assert!(matches!(
        refusal,
        StateFrameRefusal::RuleFunction { source }
            if format!("{:?}", source.code) == "InvalidField"
                && source.element == "audit"
    ));
}

/// FSL's emitted precondition, postcondition and invariant all retain the inherited field owner
/// and the selected Account view when lowering reads through the model accessor.
#[trace("FR-015-AC-39", "FR-015-AC-77", "FR-015-AC-79", "TC-025")]
#[test]
fn fsl_emitted_rule_kinds_keep_two_level_inherited_field_provenance() {
    let twin = Twin::new().with_two_level_inherited_fields();
    let (identity_package, _) = twin.emitted_package("BalanceNeverDrops");
    let graph_node = |name: &str| {
        identity_package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "model"
                    && node.semantic_form.as_ref() == "object_type"
                    && format!("{:?}", node.node_id)
                        .contains(&format!("Name(\"ix://test/bank/{name}\")"))
            })
            .unwrap_or_else(|| panic!("{name} graph node"))
            .node_id
            .clone()
    };
    let selected_account = graph_node("Account");
    let base_owner = graph_node("BaseAccount");
    let middle_owner = graph_node("MiddleAccount");
    assert_ne!(selected_account, base_owner);
    assert_ne!(selected_account, middle_owner);
    let selected_fields = identity_package
        .model_object_fields(&selected_account)
        .expect("selected Account fields");
    let audit_field = selected_fields.field("audit").expect("audit field");
    let balance_field = selected_fields.field("balance").expect("balance field");
    assert_eq!(audit_field.declaring_node_id(), &base_owner);
    assert_eq!(balance_field.declaring_node_id(), &middle_owner);
    assert!(matches!(
        audit_field.member_type(),
        Some(CheckedMemberType::IntRange {
            lower: 0,
            upper: 1000
        })
    ));
    assert!(matches!(
        balance_field.member_type(),
        Some(CheckedMemberType::IntRange {
            lower: 0,
            upper: 500
        })
    ));
    for name in [
        "InheritedAuditFloor",
        "AuditNeverDrops",
        "InheritedAuditInvariant",
    ] {
        let (package, clause) = twin.emitted_package(name);
        let oracle = generate_v2_clause_oracle(&package, &clause)
            .expect("the FSL-emitted rule clause lowers");
        let audit_inputs = oracle
            .descriptor
            .inputs
            .iter()
            .filter(|input| input.name.ends_with("_audit"))
            .collect::<Vec<_>>();
        assert!(!audit_inputs.is_empty(), "{name} reads audit");
        for input in audit_inputs {
            let source = input.state_field.as_ref().expect("model field provenance");
            assert_eq!(source.declaring_node_id, base_owner);
            assert_ne!(source.declaring_node_id, selected_account);
            assert_eq!(source.field_name, "audit");
            assert_eq!((input.lower, input.upper), (0, 1000));
        }
    }
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("balance oracle");
    let balance_inputs = oracle
        .descriptor
        .inputs
        .iter()
        .filter(|input| input.name.ends_with("_balance"))
        .collect::<Vec<_>>();
    assert!(!balance_inputs.is_empty(), "balance clause reads balance");
    for input in balance_inputs {
        let source = input.state_field.as_ref().expect("model field provenance");
        assert_eq!(source.declaring_node_id, middle_owner);
        assert_ne!(source.declaring_node_id, selected_account);
        assert_eq!(source.field_name, "balance");
        assert_eq!((input.lower, input.upper), (0, 500));
    }
}

/// Two admitted frame items remain distinct by request index.
#[trace("FR-024-AC-56", "TC-035")]
#[test]
fn tc_035_other_admitted_frame_request_and_foreign_item_refuse() {
    let twin = Twin::with_distinct_balance_clauses();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let (_, other_clause) = twin.emitted_package("SpareA");
    let item = ObligationItem::StateFrame {
        package: &package,
        clause: &clause,
        role: StateFrameRole::Frame,
        obligation: crate::common::state_frame_identities::for_role(StateFrameRole::Frame),
        link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
            &package, &clause, "deposit",
        )
        .as_link(),
    };
    let items = [
        item,
        ObligationItem::StateFrame {
            package: &package,
            clause: &other_clause,
            role: StateFrameRole::Frame,
            obligation: crate::common::state_frame_identities::for_role(StateFrameRole::Frame),
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package,
                &other_clause,
                "deposit",
            )
            .as_link(),
        },
    ];
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("two admitted frame requests");
    let records = outcome.records();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].request_index, 0);
    assert_eq!(records[1].request_index, 1);
    assert!(
        records
            .iter()
            .all(|record| matches!(record.disposition, ObligationDisposition::Supported { .. })),
        "{records:?}"
    );

    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let run = forbidden_run(&twin);
    let limits = (
        native_twin::frame_decode_limits(),
        native_twin::frame_decode_limits(),
    );
    let other_index = twin.try_frame_replay_with_target_edit(
        ("Account", "deposit"),
        &invocation,
        "account",
        "audit",
        &run,
        limits,
        |target, _, _| target.as_mut().expect("target").request_index = records[1].request_index,
    );
    assert!(matches!(
        other_index,
        Err(FrameReplayError::SelectedTarget(
            SelectedTargetMember::RequestIndex
        ))
    ));

    let foreign = Twin::new()
        .with_source_identity("test:foreign-selected-frame")
        .emitted_package("BalanceNeverDrops")
        .0;
    let foreign_id = filament_contract_model::ContractSourceV1 {
        name: foreign.name().into(),
        lock: foreign.lock().clone(),
    };
    let foreign_item = twin.try_frame_replay_with_target_edit(
        ("Account", "deposit"),
        &invocation,
        "account",
        "audit",
        &run,
        limits,
        move |target, _, package| {
            *package = foreign;
            target.as_mut().expect("target").package_id = foreign_id;
        },
    );
    assert!(matches!(
        foreign_item,
        Err(FrameReplayError::SelectedTarget(
            SelectedTargetMember::Package
        ))
    ));
}

/// Every target-member refusal occurs while constructing the replay, before a packet exists.
#[trace("FR-024-AC-55", "FR-024-AC-56", "TC-035")]
#[test]
fn tc_035_selected_frame_target_refuses_missing_and_mismatched_members() {
    let twin = Twin::new();
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let run = forbidden_run(&twin);
    let check = |edit: fn(
        &mut Option<filament_contract_codegen::SelectedFrameTarget>,
        &mut OccurrenceKey,
        &mut CheckedPackageV2,
    ),
                 member| {
        let result = twin.try_frame_replay_with_target_edit(
            ("Account", "deposit"),
            &invocation,
            "account",
            "audit",
            &run,
            (
                native_twin::frame_decode_limits(),
                native_twin::frame_decode_limits(),
            ),
            edit,
        );
        assert!(matches!(result, Err(FrameReplayError::SelectedTarget(found)) if found == member));
    };
    check(|target, _, _| *target = None, SelectedTargetMember::Missing);
    check(
        |target, _, _| {
            target.as_mut().expect("target").operation.object = QualifiedName::new(vec![
                Identifier::new("Bank").expect("identifier"),
                Identifier::new("Other").expect("identifier"),
            ])
            .expect("qualified name");
        },
        SelectedTargetMember::DeclaringOwner,
    );
    check(
        |target, _, _| {
            target.as_mut().expect("target").operation.operation =
                Identifier::new("withdraw").expect("identifier");
        },
        SelectedTargetMember::Operation,
    );
    check(
        |target, _, _| {
            target.as_mut().expect("target").package_id.name = "unknown".into();
        },
        SelectedTargetMember::Package,
    );
    check(
        |target, _, _| {
            target.as_mut().expect("target").request_index = 1;
        },
        SelectedTargetMember::RequestIndex,
    );
    check(
        |target, _, _| {
            let target = target.as_mut().expect("target");
            target.occurrence = OccurrenceKey::new(
                target.occurrence.node().clone(),
                Origin::new(Role::new("generated"), 1),
            );
        },
        SelectedTargetMember::TargetOccurrence,
    );
    check(
        |_, occurrence, _| {
            *occurrence = OccurrenceKey::new(
                occurrence.node().clone(),
                Origin::new(Role::new("generated"), 1),
            );
        },
        SelectedTargetMember::ItemOccurrence,
    );
    let foreign = Twin::new()
        .with_source_identity("test:foreign-state-frame")
        .emitted_package("BalanceNeverDrops")
        .0;
    let foreign_id = filament_contract_model::ContractSourceV1 {
        name: foreign.name().into(),
        lock: foreign.lock().clone(),
    };
    let foreign_result = twin.try_frame_replay_with_target_edit(
        ("Account", "deposit"),
        &invocation,
        "account",
        "audit",
        &run,
        (
            native_twin::frame_decode_limits(),
            native_twin::frame_decode_limits(),
        ),
        |target, _, _| target.as_mut().expect("target").package_id = foreign_id,
    );
    assert!(matches!(
        foreign_result,
        Err(FrameReplayError::SelectedTarget(
            SelectedTargetMember::Package
        ))
    ));
}

/// `FrameReplay::replay` returns FSL's result without Kani: a forbidden write settles a reproduced
/// violation that names the written field, and a write the frame grants is a respected frame.
#[trace("FR-015-AC-36", "TC-025")]
#[test]
fn tc_025_frame_replay_settles_a_forbidden_and_a_granted_write() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let forbidden = twin.invocation("account", (5, 0), (6, 1));
    let result = twin
        .frame_replay(&forbidden, "account", "audit", &run)
        .replay()
        .expect("the replay settles");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("a witness-sourced replay settles on the witness arm");
    };
    assert_eq!(
        arm.settlement(),
        WitnessSettlement::ReproducedWithEvaluatedWitness
    );
    assert_eq!(arm.category(), Category::Violation);
    let Some(FrameChange::FieldWrite { object, field, .. }) =
        result.found().map(|found| &found.change)
    else {
        panic!("the replay found a field write: {:?}", result.found());
    };
    assert_eq!((object.as_str(), field.as_str()), ("account", "audit"));

    let granted = twin.invocation("account", (5, 0), (6, 0));
    let result = twin
        .frame_replay(&granted, "account", "balance", &run)
        .replay()
        .expect("the replay settles");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("a witness-sourced replay settles on the witness arm");
    };
    assert_eq!(arm.settlement(), WitnessSettlement::Inconclusive);
    assert!(matches!(
        arm.disagreement(),
        Some(DisagreementCause::Verdicts { proved, replayed })
            if *proved == Verdict::from_category(Category::Violation)
                && *replayed == Verdict::from_category(Category::Success)
    ));
    assert!(result.found().is_none());
}

/// An operation the unit names no frame for is refused by the call site before any request is
/// built, whether the domain package declares it (`transfer`, which no clause names) or not
/// (`withdraw`).
#[trace("FR-015-AC-35", "TC-025")]
#[test]
fn tc_025_an_operation_with_no_frame_is_refused_when_the_request_is_built() {
    let twin = Twin::new();
    let invocation = twin.invocation("account", (5, 0), (6, 0));
    for operation in ["transfer", "withdraw"] {
        let mut harness = frame_harness(&twin);
        harness.scope.operation = operation.to_owned();
        let run = run_of(&harness, [5, 0]);
        let refusal = twin
            .try_frame_replay(operation, &invocation, "account", "audit", &run)
            .err()
            .unwrap_or_else(|| panic!("the unit names no frame for `{operation}`"));
        assert!(
            matches!(
                &refusal,
                FrameReplayError::CallSite(cause)
                    if matches!(
                        &**cause,
                        CallSiteRefusal::UnknownOperation { selection, .. }
                            if selection.operation.as_str() == operation
                    )
            ),
            "{operation}: {refusal}"
        );
    }
}

// ---- frame obligation identity, witness and ties (FR-024, IR-459) -------------

/// The refusal of a replay that must be refused.
fn refused(result: Result<FrameReplay, FrameReplayError>) -> FrameReplayError {
    match result {
        Ok(_) => panic!("the replay must be refused"),
        Err(error) => error,
    }
}

/// The frame replay of `operation` over `run` at the pre state `(5, 0)`.
pub(crate) fn replay_of(
    twin: &Twin,
    operation: &str,
    run: &Run,
) -> Result<FrameReplay, FrameReplayError> {
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    twin.try_frame_replay(operation, &invocation, "account", "audit", run)
}

/// The request's and the envelope's obligation identity equal the structural identity of the
/// site `fsl_replay::call_site` returns for the operation, and the envelope's
/// `clause_node` and `occurrence_key` are the same `function` and `declaration` members.
#[trace("FR-024-AC-47", "FR-024-AC-48", "FR-024-AC-50", "TC-035")]
#[test]
fn tc_035_the_request_and_envelope_carry_the_producer_frame_claim() {
    let twin = Twin::new();
    let site = twin
        .operation_site("deposit")
        .expect("the operation is located");
    let replay = replay_of(&twin, "deposit", &forbidden_run(&twin)).expect("builds");
    let expected = producer_frame_identity(&site);
    assert_eq!(replay.wire.obligation_identity, expected);
    assert_eq!(replay.packet.obligation_identity, Some(expected.clone()));
    assert_eq!(expected.model(), site.obligation_identity().model());
    assert_eq!(expected.ordinal(), site.obligation_identity().ordinal());
    assert_eq!(replay.packet.clause_node, Some(site.frame.clone()));
    assert_eq!(
        replay.packet.occurrence_key.as_ref(),
        Some(&site.frame_occurrence)
    );
    assert_eq!(
        expected.node(),
        &site.frame,
        "no stand-in node reaches the request"
    );
    assert!(
        !replay.wire.replay_target.arguments,
        "a frame has no arguments"
    );
    assert!(replay.wire.replay_target.occurrence_key.is_none());
    let payload = replay
        .packet
        .family_payload
        .as_ref()
        .expect("frame payload");
    assert_eq!(payload.frame, site.frame);
    assert_eq!(payload.occurrence, site.frame_occurrence);
    replay.replay().expect("equal producer claim replays");
}

/// A packet cannot replace the selected frame claim's FSL identity while the request keeps it.
/// This checks the actual replay entry, after the unmodified pair has settled successfully.
#[trace("FR-024-AC-47", "TC-035")]
#[test]
fn tc_035_a_changed_envelope_identity_refuses_before_frame_replay() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let baseline = replay_of(&twin, "deposit", &run).expect("frame replay builds");
    baseline.replay().expect("the matching claim settles");

    let mut changed = replay_of(&twin, "deposit", &run).expect("frame replay builds");
    let original = changed.wire.obligation_identity.clone();
    changed.packet.obligation_identity = Some(ObligationIdentity::new(
        original.node().clone(),
        original.model().cloned(),
        original.ordinal() + 1,
    ));
    assert_ne!(changed.packet.obligation_identity, Some(original));
    assert!(
        matches!(
            changed.replay(),
            Err(FrameReplayError::ClaimMismatch(
                filament_contract_codegen::FrameClaimMember::EnvelopeIdentity
            ))
        ),
        "a changed envelope identity must refuse before frame execution"
    );

    let mut changed = replay_of(&twin, "deposit", &run).expect("frame replay builds");
    let original = changed.wire.obligation_identity.clone();
    changed.wire.obligation_identity = ObligationIdentity::new(
        original.node().clone(),
        original.model().cloned(),
        original.ordinal() + 1,
    );
    assert!(matches!(
        changed.replay(),
        Err(FrameReplayError::ClaimMismatch(
            filament_contract_codegen::FrameClaimMember::RequestIdentity
        ))
    ));

    let mut changed = replay_of(&twin, "deposit", &run).expect("frame replay builds");
    let original = changed
        .packet
        .occurrence_key
        .as_ref()
        .expect("frame occurrence");
    changed.packet.occurrence_key = Some(fsl_replay::OccurrenceKey::new(
        original.node().clone(),
        filament_exact::Origin::new(
            original.origin().role().clone(),
            original.origin().ordinal() + 1,
        ),
    ));
    assert!(matches!(
        changed.replay(),
        Err(FrameReplayError::ClaimMismatch(
            filament_contract_codegen::FrameClaimMember::EnvelopeOccurrence
        ))
    ));
}

/// The identity is measured through `fsl_replay::call_site`: distinct frame occurrences differ,
/// while blank lines and unrelated clauses leave the selected claim unchanged.
#[trace("FR-024-AC-47", "TC-035")]
#[test]
fn tc_035_the_frame_identity_follows_what_call_site_names() {
    let identity = |twin: &Twin, operation: &str| {
        producer_frame_identity(&twin.operation_site(operation).expect("operation site"))
    };
    let twin = Twin::new();
    let base = identity(&twin, "deposit");

    // Two operations of one object whose frames are equal text.
    let two_operations = Twin::build(
        &model::GRANTED,
        &[CLAUSES[0], ("TransferKeepsBalance", "transfer", "balance")],
        0,
    );
    let deposit = identity(&two_operations, "deposit");
    let transfer = identity(&two_operations, "transfer");
    assert_eq!(deposit.node(), transfer.node(), "equal frame body");
    assert_eq!(deposit.model(), transfer.model(), "one owning model");
    assert_ne!(
        deposit.ordinal(),
        transfer.ordinal(),
        "distinct frame claims"
    );

    // The same operation in a unit shifted by blank lines.
    let shifted = Twin::build(&model::GRANTED, &CLAUSES, 3);
    assert_eq!(base, identity(&shifted, "deposit"), "blank lines");

    // Two postcondition clauses of one operation: one frame, whatever the harness's clause.
    let first = twin.clause_site("BalanceNeverDrops").expect("a clause");
    let second = twin.clause_site("AuditNeverDrops").expect("a clause");
    assert_ne!(first.node, second.node, "the clauses are two nodes");
    let mut harness = frame_harness(&twin);
    harness.clause = harness.scope.object.clone();
    assert_eq!(
        base,
        carried_frame_identity(&twin, "deposit", &run_of(&harness, [5, 0]))
    );

    // A unit with one postcondition clause on `deposit` and the unit with two mint one identity.
    let one_clause = Twin::build(&model::GRANTED, &[CLAUSES[0]], 0);
    assert_eq!(
        base,
        identity(&one_clause, "deposit"),
        "one clause against two on one operation"
    );
}

/// The edge the spec states and does not hide: occurrence ordinals run over the operations the
/// unit's clauses name, so a clause added on an operation that sorts earlier moves this
/// operation's frame occurrence. The identity of `transfer` is read before and after a clause on
/// `deposit` is added, and it differs.
#[trace("FR-024-AC-47", "TC-035")]
#[test]
fn tc_035_a_clause_on_an_earlier_sorting_operation_moves_the_frame_occurrence() {
    let transfer = ("TransferKeepsBalance", "transfer", "balance");
    let alone = Twin::build(&model::GRANTED, &[transfer], 0);
    let after = Twin::build(&model::GRANTED, &[CLAUSES[0], transfer], 0);
    let before = producer_frame_identity(&alone.operation_site("transfer").expect("frame site"));
    let shifted = producer_frame_identity(&after.operation_site("transfer").expect("frame site"));
    assert_eq!(before.node(), shifted.node(), "same selected frame body");
    assert_eq!(before.model(), shifted.model(), "same owning model");
    assert_ne!(
        before.ordinal(),
        shifted.ordinal(),
        "producer occurrence moved"
    );
}

/// The identity does not change when any one of the harness's own members changes: its clause
/// node, module symbol, harness symbol, state path, subject path, unwind bound, options, the
/// ranges of its fields or the order of its state fields. The solver is not edited: `KaniSolver`
/// has one variant (`Cadical`), so no other solver can be built, and the identity function takes
/// no solver.
#[trace("FR-024-AC-47", "TC-035")]
#[test]
fn tc_035_the_frame_identity_names_none_of_the_harness_members() {
    let twin = Twin::new();
    let harness = frame_harness(&twin);
    let base = carried_frame_identity(&twin, "deposit", &run_of(&harness, [5, 0]));
    type Edit = Box<dyn Fn(&mut StateFrameIdentity)>;
    let edits: Vec<(&str, Edit)> = vec![
        (
            "clause node",
            Box::new(|h| h.clause = h.scope.object.clone()),
        ),
        (
            "module symbol",
            Box::new(|h| h.module_symbol = ModuleSymbol::try_from("renamed_module").unwrap()),
        ),
        (
            "harness symbol",
            Box::new(|h| h.harness_symbol = HarnessSymbol::try_from("renamed_check").unwrap()),
        ),
        (
            "state path",
            Box::new(|h| h.state_path = "crate::other::State".to_owned()),
        ),
        (
            "subject path",
            Box::new(|h| h.subject_path = "crate::other::operate".to_owned()),
        ),
        (
            "unwind",
            Box::new(|h| {
                h.unwind = match h.unwind {
                    filament_contract_codegen::kani::abi::KaniUnwind::Explicit(bound) => {
                        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(bound + 3)
                    }
                    filament_contract_codegen::kani::abi::KaniUnwind::ToolchainDefault => {
                        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3)
                    }
                };
            }),
        ),
        (
            "options",
            Box::new(|h| h.options.push("--extra".to_owned())),
        ),
        (
            "witness options",
            Box::new(|h| h.witness_options.push("--extra".to_owned())),
        ),
        (
            "ranges",
            Box::new(|h| {
                for domain in &mut h.domains {
                    domain.minimum -= 10;
                    domain.maximum += 10;
                }
            }),
        ),
    ];
    for (name, edit) in edits {
        let mut edited = harness.clone();
        edit(&mut edited);
        assert_ne!(edited, harness, "{name} is an edit");
        assert_eq!(
            base,
            carried_frame_identity(&twin, "deposit", &run_of(&edited, [5, 0])),
            "{name}"
        );
    }
    let mut reordered = harness.clone();
    reordered.state_fields.reverse();
    assert_eq!(
        base,
        carried_frame_identity(&twin, "deposit", &run_of(&reordered, [0, 5])),
        "state field order"
    );
}

/// A harness whose property is a postcondition is `NotAFrame`, and a frame whose granted and
/// checked fields are not exactly the state fields is `FieldSetMismatch`, whether a field is
/// neither granted nor checked, granted and checked, or no state field at all. Each is refused
/// before the call site: the operation the unit does not name would otherwise be a
/// `CallSite` refusal, as it is for the harness that passes the checks.
#[trace("FR-024-AC-50", "TC-035")]
#[test]
fn tc_035_a_non_frame_and_a_mismatched_field_set_are_refused_before_the_call_site() {
    let twin = Twin::new();
    let mut base = frame_harness(&twin);
    base.scope.operation = "withdraw".to_owned();
    let refusal = |harness: &StateFrameIdentity| {
        refused(replay_of(&twin, "withdraw", &run_of(harness, [5, 0])))
    };
    assert!(
        matches!(refusal(&base), FrameReplayError::CallSite(_)),
        "the control reaches the call site"
    );

    let mut postcondition = base.clone();
    postcondition.property =
        generated_from_twin(&twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH)
            .postcondition
            .identity
            .property;
    assert!(matches!(
        refusal(&postcondition),
        FrameReplayError::NotAFrame
    ));

    let frame = |granted: &[&str], checked: &[&str]| {
        let mut harness = base.clone();
        harness.property = StateFrameProperty::Frame {
            granted: granted.iter().map(|field| (*field).to_owned()).collect(),
            checked: checked.iter().map(|field| (*field).to_owned()).collect(),
        };
        harness
    };
    for (granted, checked) in [
        (&["balance"][..], &[][..]),
        (&["balance"], &["audit", "balance"]),
        (&["balance"], &["audit", "other"]),
        (&["balance", "audit"], &["audit"]),
    ] {
        let error = refusal(&frame(granted, checked));
        let FrameReplayError::FieldSetMismatch {
            state_fields,
            granted: held,
            checked: also,
        } = error
        else {
            panic!("{granted:?} / {checked:?}: {error}");
        };
        assert_eq!(state_fields, ["balance", "audit"]);
        assert_eq!(held, granted);
        assert_eq!(also, checked);
    }
    assert!(
        matches!(
            refusal(&frame(&["audit"], &["balance"])),
            FrameReplayError::CallSite(_)
        ),
        "the same fields in the other split are a frame over the state"
    );
}

/// The harness records the complete model state field set in model order.
#[trace("FR-024-AC-23", "TC-035")]
#[test]
fn tc_035_the_record_carries_every_bound_model_field() {
    let fixture = emitted_fixture(&Twin::new(), "BalanceNeverDrops");
    let generated = generate(&fixture);
    let record: Value = serde_json::from_str(&generated.frame.record.contents).expect("record");
    assert_eq!(
        record["identity"]["state_fields"],
        json!(["balance", "audit"])
    );
    assert_eq!(generate(&fixture).frame.record, generated.frame.record);
    assert_eq!(
        StateFrameIdentity::from_record(&generated.frame.record.contents).expect("a frame record"),
        generated.frame.identity
    );

    assert_eq!(
        generated.frame.identity.property,
        StateFrameProperty::Frame {
            granted: vec!["balance".to_owned()],
            checked: vec!["audit".to_owned()],
        }
    );
    assert!(generated
        .frame
        .rust
        .contents
        .contains("assert!((i128::from(post.audit) == i128::from(pre.audit)"));

    let mut without = record.clone();
    without["identity"]
        .as_object_mut()
        .expect("an identity object")
        .remove("state_fields");
    assert!(StateFrameIdentity::from_record(&without.to_string()).is_err());
    let mut extra = record;
    extra["identity"]["unknown"] = json!(1);
    assert!(StateFrameIdentity::from_record(&extra.to_string()).is_err());
    assert!(StateFrameIdentity::from_record("{}").is_err());
}

/// A persisted unranged field records its type reason, and duplicate names cannot be decoded.
#[trace("FR-015-AC-81")]
#[test]
fn tc_025_unranged_fields_have_a_reason_and_no_duplicate_record_names() {
    let twin = Twin::without_audit_range();
    let generated = generated_from_twin(&twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH);
    assert_eq!(generated.frame.identity.unranged.len(), 1);
    assert_eq!(generated.frame.identity.unranged[0].field, "audit");
    assert_eq!(
        generated.frame.identity.unranged[0].reason,
        filament_contract_codegen::StateUnrangedReason::TypeNotRange
    );
    let mut record: Value = serde_json::from_str(&generated.frame.record.contents).expect("record");
    let first = record["identity"]["unranged"][0].clone();
    record["identity"]["unranged"]
        .as_array_mut()
        .expect("unranged list")
        .push(first);
    assert!(matches!(
        StateFrameIdentity::from_record(&record.to_string()),
        Err(StateFrameRecordError::RepeatedField { field }) if field == "audit"
    ));
}

/// A present text field has no checked member type; a bounded integer field wider than `i64`
/// retains its exact `i128` endpoint. Neither becomes an `i64` assumption or disappears from the
/// persisted draw list.
#[trace("FR-015-AC-78", "FR-015-AC-81")]
#[test]
fn tc_025_model_member_types_without_i64_ranges_remain_unranged() {
    let cases = [
        (
            Twin::build(&["balance"], &[CLAUSES[0]], 0)
                .emitted_package_with_unread_string_audit("BalanceNeverDrops"),
            None,
        ),
        (
            Twin::build(&["balance"], &[CLAUSES[0]], 0)
                .emitted_package_with_wide_audit_range("BalanceNeverDrops"),
            Some((0_i128, 9_223_372_036_854_775_808_i128)),
        ),
    ];
    for ((package, clause), check) in cases {
        let object = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &*node.semantic_form == "object_type")
            .expect("object declaration");
        let fields = package
            .model_object_fields(&object.node_id)
            .expect("model table");
        let member_type = fields.field("audit").expect("present audit").member_type();
        match check {
            None => assert_eq!(
                member_type,
                Some(&CheckedMemberType::TextBounds {
                    lower: 0,
                    upper: 8,
                    profile: "nfc".into(),
                })
            ),
            Some((lower, upper)) => assert_eq!(
                member_type,
                Some(&CheckedMemberType::IntRange { lower, upper })
            ),
        }
        let generated = generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &StateFrameRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                package: &package,
                clause: &clause,
                link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                    &package, &clause, "deposit",
                )
                .as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
            crate::common::state_frame_identities::roles(),
        )
        .expect("balance clause still generates");
        assert_eq!(generated.frame.identity.domains.len(), 1);
        assert_eq!(generated.frame.identity.domains[0].field, "balance");
        assert_eq!(generated.frame.identity.unranged.len(), 1);
        assert_eq!(generated.frame.identity.unranged[0].field, "audit");
        assert_eq!(
            generated.frame.identity.unranged[0].reason,
            filament_contract_codegen::StateUnrangedReason::TypeNotRange
        );
        assert_eq!(
            StateFrameIdentity::from_record(&generated.frame.record.contents)
                .expect("record decodes"),
            generated.frame.identity
        );
    }
}

/// An unread clock reference retains its typed non-range disposition while the balance
/// control generates. No clock-reference value is evaluated by the integer frame generator.
#[trace("FR-015-AC-78", "FR-015-AC-81")]
#[test]
fn selected_model_clock_reference_field_is_unranged_in_generated_frame_identity() {
    let (package, clause) = Twin::build(&["balance"], &[CLAUSES[0]], 0)
        .emitted_package_with_unread_clock_reference_audit("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("object declaration");
    let fields = package
        .model_object_fields(&object.node_id)
        .expect("selected model fields");
    assert!(matches!(
        fields.field("audit").expect("present audit").member_type(),
        Some(CheckedMemberType::ClockReference)
    ));
    assert_eq!(
        fields
            .field("balance")
            .expect("present balance")
            .member_type(),
        Some(&CheckedMemberType::IntRange {
            lower: 0,
            upper: 1000,
        })
    );
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("the balance clause still generates");
    assert_eq!(
        generated.frame.identity.domains,
        vec![StateFieldDomain {
            field: "balance".to_owned(),
            minimum: 0,
            maximum: 1000,
        }]
    );
    assert_eq!(generated.frame.identity.unranged.len(), 1);
    assert_eq!(generated.frame.identity.unranged[0].field, "audit");
    assert_eq!(
        generated.frame.identity.unranged[0].reason,
        filament_contract_codegen::StateUnrangedReason::TypeNotRange
    );
    assert_eq!(
        StateFrameIdentity::from_record(&generated.frame.record.contents)
            .expect("the frame record decodes"),
        generated.frame.identity
    );
}

/// An unread selected-model variant has a typed member but no integer range. The bounded
/// balance control still generates, while the variant stays unranged in the persisted identity.
#[trace("FR-015-AC-78", "FR-015-AC-81")]
#[test]
fn selected_model_variant_field_is_unranged_in_generated_frame_identity() {
    let (package, clause) = Twin::build(&["balance"], &[CLAUSES[0]], 0)
        .emitted_package_with_unread_variant_audit("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("object declaration");
    let fields = package
        .model_object_fields(&object.node_id)
        .expect("selected model fields");
    assert!(matches!(
        fields.field("audit").expect("present audit").member_type(),
        Some(CheckedMemberType::Variant(_))
    ));
    assert_eq!(
        fields
            .field("balance")
            .expect("present balance")
            .member_type(),
        Some(&CheckedMemberType::IntRange {
            lower: 0,
            upper: 1000,
        })
    );
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("the balance clause still generates");
    assert_eq!(
        generated.frame.identity.domains,
        vec![StateFieldDomain {
            field: "balance".to_owned(),
            minimum: 0,
            maximum: 1000,
        }]
    );
    assert_eq!(generated.frame.identity.unranged.len(), 1);
    assert_eq!(generated.frame.identity.unranged[0].field, "audit");
    assert_eq!(
        generated.frame.identity.unranged[0].reason,
        filament_contract_codegen::StateUnrangedReason::TypeNotRange
    );
    assert_eq!(
        StateFrameIdentity::from_record(&generated.frame.record.contents)
            .expect("the frame record decodes"),
        generated.frame.identity
    );
}

#[trace("FR-015-AC-189", "FR-025-AC-20", "TC-036")]
#[test]
fn linked_frame_retains_and_observes_one_rank_for_an_enum_field() {
    use filament_contract_codegen::{
        CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, SelectedCheckedRule,
        TypedValueViewRefusal,
    };

    let user = out_of_line_user_crate();
    fs::write(
        user.path.join("src/lib.rs"),
        "pub mod account; pub enum Audit { Tripped = 22, Empty = 3 }",
    )
    .unwrap();
    fs::write(user.path.join("src/account.rs"),
        "pub struct Account { pub balance: i64, pub audit: super::Audit }\nimpl Account { pub fn deposit(&mut self) { self.balance += 1; } }",
    ).unwrap();
    let twin = Twin::build(&["balance"], &[CLAUSES[0]], 0);
    let link = out_of_line_link(&twin, &user.path);
    let (package, clause) = twin.emitted_package_with_unread_variant_audit("BalanceNeverDrops");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let site = twin.operation_site("deposit").expect("linked frame site");
    let views = [variant_audit_view(&package, &claim.record.occurrence)];
    let generate = |typed_values| {
        let item = SelectedCheckedRule {
            package: &package,
            occurrence: &claim.record.occurrence,
            name: "BalanceNeverDrops",
            kind: CheckedRuleKind::Frame,
            typed_values,
        }
        .with_inputs(CheckedRuleInputs::Frame {
            obligation: site.obligation_identity(),
            link: link.as_link(),
        });
        negotiate_kani_native_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &[item],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
        )
        .expect("frame settlement")
    };
    let attempt = generate(&views);
    let Some(CheckedRuleHarness::Frame(frame)) = attempt.checked_rule_harness(0) else {
        panic!("expected the linked enum field: {:?}", attempt.records());
    };
    let source = &frame.rust.contents;
    assert_eq!(source.matches("kani::any()").count(), 2, "{source}");
    assert!(
        source.contains("0 => :: filament_user_crate :: Audit :: Empty"),
        "{source}"
    );
    assert!(
        source.contains(":: filament_user_crate :: Audit :: Tripped => 1"),
        "{source}"
    );
    assert!(source.contains("compare_admitted_enum_ranks"), "{source}");
    assert!(!source.contains("compare_native_enum"), "{source}");
    assert!(!source.contains("Meter :: new"), "{source}");
    assert_eq!(frame.identity.typed_values.len(), 1);
    assert!(frame
        .identity
        .domains
        .iter()
        .any(|domain| domain.field == "audit" && (domain.minimum, domain.maximum) == (0, 1)));
    assert_eq!(
        StateFrameIdentity::from_record(&frame.record.contents).unwrap(),
        frame.identity
    );
    let missing = generate(&[]);
    assert!(
        matches!(
            &missing.records()[0].disposition,
            filament_contract_codegen::ObligationDisposition::Unsupported {
                reason: filament_contract_codegen::UnsupportedObligation::TypedValueView {
                    reason: TypedValueViewRefusal::MissingView,
                    ..
                }
            }
        ),
        "{:?}",
        missing.records()
    );
}

#[trace("FR-015-AC-189", "FR-049-AC-12")]
#[test]
fn linked_record_compares_pre_and_observed_enum_field() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
        SelectedCheckedRule, TypedValueSlot, V2ClauseRead,
    };

    let twin = Twin::with_balance_condition("self.audit = pre(self.audit)")
        .with_variant_audit()
        .with_auxiliary_fields(48);
    let user = out_of_line_user_crate();
    fs::write(
        user.path.join("src/lib.rs"),
        "pub mod account; pub enum Audit { Tripped = 22, Empty = 3 }",
    )
    .unwrap();
    let auxiliary_fields = (0..48)
        .map(|index| format!(", pub aux_{index:02}: i64"))
        .collect::<String>();
    fs::write(
        user.path.join("src/account.rs"),
        format!(
            "pub struct Account {{ pub balance: i64, pub audit: super::Audit{auxiliary_fields} }}\nimpl Account {{ pub fn deposit(&mut self) {{ self.balance += 1; }} }}"
        ),
    )
    .unwrap();
    let name = "BalanceNeverDrops";
    let (package, clause) = twin.emitted_package(name);
    let link = out_of_line_link_with_auxiliary_fields(&twin, &user.path, 48);
    let mut claim = crate::common::v2_claim::claim_for(&package, &clause);
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.semantic_form.as_ref() == "object_type")
        .expect("selected object declaration");
    assert!(
        package
            .model_object_fields(&object.node_id)
            .unwrap()
            .fields()
            .len()
            >= 50
    );
    let views = [variant_audit_view(&package, &claim.record.occurrence)];
    let TypedValueSlot::Field {
        declaration,
        name: field,
    } = &views[0].selection.slot
    else {
        panic!("the fixture selects the model audit field");
    };
    claim.record.state_reads = vec![V2ClauseRead {
        declaring_node_id: declaration.clone(),
        field_name: field.clone(),
        minimum: 0,
        maximum: 1,
        element: None,
    }];
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name,
        kind: CheckedRuleKind::Record,
        typed_values: &views,
    }
    .with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let request = KaniObligationRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings(),
        items: &[item],
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &request,
    )
    .expect("checked linked record");
    let Some(CheckedRuleHarness::Record(harness)) = outcome.checked_rule_harness(0) else {
        panic!("expected linked enum field: {:?}", outcome.records());
    };
    assert_eq!(harness.identity.typed_values.len(), 1);
    let source = &harness.rust.contents;
    assert_eq!(source.matches("kani::any()").count(), 50, "{source}");
    assert_eq!(source.matches("Account::deposit").count(), 1, "{source}");
    assert!(source.contains("compare_admitted_enum_ranks"), "{source}");
    assert!(!source.contains("compare_native_enum"), "{source}");
    assert!(!source.contains("Meter :: new"), "{source}");
    assert!(source.contains("Audit :: Empty => 0"), "{source}");
    assert!(
        source.contains("0 => :: filament_user_crate :: Audit :: Empty"),
        "{source}"
    );
    {
        use filament_contract_codegen::GenerationContext;
        use filament_contract_model::{CheckedTraversalBudgetError, NativeJoinBudget};
        use filament_exact::Cancel;

        let cancel = Cancel::new();
        let mut sufficient = NativeJoinBudget::new(64_000_000, 64_000_000);
        negotiate_kani_native_obligations(
            &mut GenerationContext::new(&mut sufficient, &cancel),
            &request,
        )
        .expect("the caller allowance funds the wide typed-field lookup");
        let exact = sufficient.consumed().work;
        assert!(exact > 1);
        let mut one_short = NativeJoinBudget::new(exact - 1, 64_000_000);
        let stopped = negotiate_kani_native_obligations(
            &mut GenerationContext::new(&mut one_short, &cancel),
            &request,
        )
        .expect_err("one less work unit preserves the caller's first denial");
        assert!(matches!(
            stopped,
            KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted { .. })
        ));
    }
    let missing = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name,
        kind: CheckedRuleKind::Record,
        typed_values: &[],
    }
    .with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let missing = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[missing],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("missing receiver enum view settles as a typed refusal");
    assert!(
        matches!(
            &missing.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::TypedValueView {
                    reason: filament_contract_codegen::TypedValueViewRefusal::MissingView,
                    ..
                }
            }
        ),
        "missing required receiver enum view: {:?}",
        missing.records()
    );
}

#[trace("FR-015-AC-189", "FR-025-AC-20", "FR-049-AC-12")]
#[test]
fn linked_postcondition_admits_enum_view_from_same_anchor_precondition() {
    use filament_contract_codegen::{
        decode_v2_clause_falsification_with_typed_values, parse_assertion_playback,
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
        SelectedCheckedRule, TypedValueSlot, WitnessDecodeLimits,
    };

    let twin = Twin::with_balance_condition("self.balance = pre(self.balance)")
        .with_variant_audit()
        .with_variant_audit_precondition();
    let user = out_of_line_user_crate();
    fs::write(
        user.path.join("src/lib.rs"),
        "pub mod account; pub enum Audit { Tripped = 22, Empty = 3 }",
    )
    .unwrap();
    fs::write(
        user.path.join("src/account.rs"),
        "pub struct Account { pub balance: i64, pub audit: super::Audit }\nimpl Account { pub fn deposit(&mut self) { self.balance += 1; } }",
    )
    .unwrap();
    let (package, post) = twin.emitted_package("BalanceNeverDrops");
    let pre = package
        .source_map()
        .iter()
        .find(|entry| {
            matches!(
                package.term(&entry.node_id),
                Some(filament_contract_model::CheckedTerm::Application { operation, .. })
                    if operation.state_clause_kind().ok().flatten()
                        == Some(filament_contract_model::StateClauseKind::Precondition)
            )
        })
        .expect("same-anchor enum-reading precondition")
        .node_id
        .clone();
    let link = out_of_line_link(&twin, &user.path);
    let mut post_claim = crate::common::v2_claim::claim_for(&package, &post);
    let mut pre_claim = crate::common::v2_claim::claim_for(&package, &pre);
    let post_view = [variant_audit_view(&package, &post_claim.record.occurrence)];
    let pre_view = [variant_audit_view(&package, &pre_claim.record.occurrence)];
    let TypedValueSlot::Field { declaration: pre_declaration, name } = &pre_view[0].selection.slot else {
        panic!("the precondition selects the enum receiver field");
    };
    let TypedValueSlot::Field { declaration: post_declaration, .. } = &post_view[0].selection.slot else {
        panic!("the postcondition carries the sibling enum view");
    };

    // Keep the enum read only in the sibling precondition's claim. The postcondition's claim
    // contains only its own source-level balance read.
    post_claim.record.state_reads = vec![filament_contract_codegen::V2ClauseRead {
        declaring_node_id: post_declaration.clone(),
        field_name: "balance".to_owned(),
        minimum: 0,
        maximum: 1000,
        element: None,
    }];
    pre_claim.record.state_reads = vec![filament_contract_codegen::V2ClauseRead {
        declaring_node_id: pre_declaration.clone(),
        field_name: name.clone(),
        minimum: 0,
        maximum: 1,
        element: None,
    }];
    assert_eq!(pre_claim.record.state_reads.len(), 1);
    assert_eq!(pre_claim.record.state_reads[0].field_name.as_str(), name);
    assert_eq!(post_claim.record.state_reads.len(), 1);
    assert!(post_claim.record.state_reads.iter().any(|read| read.field_name == "balance"));
    assert!(!post_claim.record.state_reads.iter().any(|read| read.field_name == "audit"));
    let pre_item = SelectedCheckedRule {
        package: &package,
        occurrence: &pre_claim.record.occurrence,
        name: "AuditGuard",
        kind: CheckedRuleKind::Condition,
        typed_values: &pre_view,
    }
    .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
        claim: &pre_claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let probe_post = SelectedCheckedRule {
        package: &package,
        occurrence: &post_claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Record,
        typed_values: &post_view,
    }
    .with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &post_claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let selected = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[probe_post, pre_item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("the sibling precondition supplies checked postcondition readback");
    let ObligationDisposition::Unsupported {
        reason:
            UnsupportedObligation::V2ClauseClaimMismatch {
                field: filament_contract_codegen::V2ClauseClaimField::StateReads,
                selected: Some(readback),
                ..
            },
    } = &selected.records()[0].disposition
    else {
        panic!("the post row must expose its selected reads: {:?}", selected.records());
    };
    assert_eq!(post_claim.record.state_reads.len(), 1);
    assert!(!post_claim.record.state_reads.iter().any(|read| read.field_name == "audit"));
    assert!(readback.state_reads.iter().any(|read| read.field_name == "audit"));
    assert!(readback.state_reads.iter().any(|read| read.field_name == "balance"));
    post_claim.record.parameters = readback.parameters.clone();
    post_claim.record.state_reads = readback.state_reads.clone();

    let post_item = SelectedCheckedRule {
        package: &package,
        occurrence: &post_claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Record,
        typed_values: &post_view,
    }
    .with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &post_claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let request = KaniObligationRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings(),
        items: &[post_item, pre_item],
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &request,
    )
    .expect("same-anchor enum views are admitted");
    assert!(
        matches!(
            outcome.checked_rule_harness(0),
            Some(CheckedRuleHarness::Record(_))
        ),
        "postcondition is lowered with the enum view admitted from its sibling: {:?}",
        outcome.records()
    );
    assert!(
        matches!(
            outcome.checked_rule_harness(1),
            Some(CheckedRuleHarness::Condition(_))
        ),
        "enum-reading precondition is lowered too: {:?}",
        outcome.records()
    );

    // The selected postcondition's source expression reads balance; audit enters its claim
    // through the same-anchor precondition. The authenticated combined context retains one
    // typed identity and one physical draw for replay.
    let Some(CheckedRuleHarness::Record(harness)) = outcome.checked_rule_harness(0) else {
        panic!("the postcondition harness retains one enum draw: {:?}", outcome.records());
    };
    assert_eq!(
        harness.identity.typed_values.len(),
        1,
        "the same checked enum slot contributes one draw identity"
    );
    assert_eq!(
        harness
            .identity
            .argument_groups
            .iter()
            .filter(|group| matches!(
                group,
                filament_contract_codegen::V2ClauseArgumentGroup::Enum { slot, .. }
                    if slot == &post_view[0].selection.slot
            ))
            .count(),
        1,
        "typed playback receives one physical enum draw for the slot"
    );
    let draw_count = harness.identity.state_fields.len() + harness.identity.arguments.len();
    let limits = WitnessDecodeLimits {
        bytes: 4096,
        values: draw_count,
    };
    let module = harness.identity.module_symbol.as_str();
    let symbol = harness.identity.harness_symbol.as_str();
    let transcript = native_twin::playback_text_for_path(
        &format!("{module}::{symbol}"),
        "selected postcondition",
        &vec![0; draw_count],
    );
    let playback = parse_assertion_playback(
        &transcript,
        symbol,
        module,
        limits.bytes,
        limits.values,
    )
    .expect("the linked harness playback has exactly its retained argument draws");
    let owner_view = variant_audit_view(&package, &post_claim.record.occurrence);
    let filament_contract_codegen::TypedValueKind::Enum(enum_view) = &owner_view.kind else {
        panic!("the independently selected owner view is an enum");
    };
    let owner_domain = enum_view.admit(&package).expect("the owner view matches the checked declaration");
    let owner_identity = filament_contract_codegen::TypedValueIdentity {
        selection: filament_contract_codegen::TypedValueSelectionIdentity {
            package: owner_view.selection.package.clone(),
            occurrence_node: owner_view.selection.occurrence.node_id.clone(),
            occurrence_role: owner_view.selection.occurrence.role.as_wire().to_owned(),
            occurrence_ordinal: owner_view.selection.occurrence.ordinal,
            slot: owner_view.selection.slot.clone(),
        },
        kind: filament_contract_codegen::TypedValueKindIdentity::Enum(owner_domain.identity()),
    };
    let decoded = decode_v2_clause_falsification_with_typed_values(
        harness,
        &playback,
        limits,
        &package,
        std::slice::from_ref(&owner_identity),
    )
    .expect("typed playback decodes the deduplicated sibling enum draw once");
    let enum_values = decoded
        .iter()
        .filter_map(|(_, value)| match value {
            fsl_replay::WitnessValue::Enum { declaration, member } => Some((declaration, member)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(declaration, member)] = enum_values.as_slice() else {
        panic!("typed playback contains one selected enum value: {decoded:?}");
    };
    let filament_contract_codegen::TypedValueKindIdentity::Enum(domain_identity) =
        &owner_identity.kind
    else {
        panic!("the independently admitted owner identity is an enum");
    };
    assert_eq!(
        *declaration,
        &crate::common::v2_claim::resolved_key(&package, &domain_identity.declaration)
    );
    assert_eq!(member.as_str(), "Clear");
    assert!(domain_identity.member_map.iter().any(|mapping| {
        mapping.member_key == "Clear" && mapping.rust_variant == "Empty"
    }));

    let mut wrong_post_view = post_view.clone();
    wrong_post_view[0].selection.slot = TypedValueSlot::Field {
        declaration: post_declaration.clone(),
        name: "balance".to_owned(),
    };
    let wrong_post = SelectedCheckedRule {
        package: &package,
        occurrence: &post_claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Record,
        typed_values: &wrong_post_view,
    }
    .with_inputs(CheckedRuleInputs::Record(CheckedClauseInputs {
        claim: &post_claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let wrong = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[wrong_post, pre_item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("wrong selected sibling view is a typed refusal");
    assert!(
        matches!(
            &wrong.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::TypedValueView { .. }
            }
        ),
        "wrong selected enum receiver view: {:?}",
        wrong.records()
    );
}

fn variant_audit_view(
    package: &CheckedPackageV2,
    occurrence: &filament_contract_codegen::RequirementOccurrence,
) -> filament_contract_codegen::TypedValueView {
    use filament_contract_codegen::{
        EnumValueView, EnumVariantMapping, TypedValueKind, TypedValueSelection, TypedValueSlot,
        TypedValueView,
    };
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.semantic_form.as_ref() == "object_type")
        .expect("object declaration");
    let fields = package.model_object_fields(&object.node_id).unwrap();
    let field = fields.field("audit").unwrap();
    let Some(CheckedMemberType::Variant(declaration)) = field.member_type() else {
        panic!("the fixture must expose its selected enum type");
    };
    let owner = crate::common::v2_claim::resolved_key(package, declaration);
    let members = ["Clear", "Flagged"]
        .map(|name| filament_exact::VariantId::new(owner.clone(), name).unwrap());
    TypedValueView {
        selection: TypedValueSelection {
            package: filament_contract_model::ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: occurrence.clone(),
            slot: TypedValueSlot::Field {
                declaration: field.declaring_node_id().clone(),
                name: field.name().to_owned(),
            },
        },
        kind: TypedValueKind::Enum(EnumValueView {
            declaration: declaration.clone(),
            ordered: false,
            members: members.to_vec(),
            mappings: vec![
                EnumVariantMapping {
                    member: members[1].clone(),
                    rust_variant: "Tripped".to_owned(),
                },
                EnumVariantMapping {
                    member: members[0].clone(),
                    rust_variant: "Empty".to_owned(),
                },
            ],
        }),
    }
}

#[trace("FR-015-AC-189", "FR-025-AC-20")]
#[test]
fn linked_frame_constructs_one_direct_enum_parameter_from_its_rank() {
    use filament_contract_codegen::kani::generate::frame::ClauseShape;
    use filament_contract_codegen::{
        CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, EnumValueView, EnumVariantMapping,
        SelectedCheckedRule, TypedValueKind, TypedValueSelection, TypedValueSlot, TypedValueView,
    };

    let user = out_of_line_user_crate();
    fs::write(
        user.path.join("src/lib.rs"),
        r#"
pub enum Priority { Pale = 3, Warm = 29, Deep = 7 }
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account {
    pub fn deposit_by_amount(&mut self, amount: Priority) {
        if matches!(amount, Priority::Warm) && self.balance < 1_000 {
            self.balance += 1;
        }
    }
}
"#,
    )
    .unwrap();
    let twin =
        Twin::with_bounded_amount_condition("self.balance >= pre(self.balance)").with_enum_amount();
    let mut link = amount_link(&twin, "deposit_by_amount");
    let site = twin.operation_site("deposit").expect("linked frame site");
    link.user_crate = user.path.clone();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let graph = filament_contract_codegen::core::ir::clause::ClauseGraphView::new(&package);
    let scope = ClauseShape::read(&graph, &clause).unwrap().scope;
    let operations = package.model_operations(&scope.object, 16_384).unwrap();
    let operation = operations
        .operations()
        .iter()
        .find(|operation| operation.name() == "deposit")
        .unwrap();
    let Some(CheckedMemberType::Variant(declaration)) = operation.parameters()[0].member_type()
    else {
        panic!("the fixture must select an enum parameter");
    };
    let owner = crate::common::v2_claim::resolved_key(&package, declaration);
    let members =
        ["A", "B", "C"].map(|name| filament_exact::VariantId::new(owner.clone(), name).unwrap());
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let slot = TypedValueSlot::Parameter {
        operation: scope.frame,
        position: 0,
        name: "amount".to_owned(),
    };
    let views = [TypedValueView {
        selection: TypedValueSelection {
            package: filament_contract_model::ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: claim.record.occurrence.clone(),
            slot: slot.clone(),
        },
        kind: TypedValueKind::Enum(EnumValueView {
            declaration: declaration.clone(),
            ordered: false,
            members: members.to_vec(),
            mappings: [(2, "Pale"), (0, "Warm"), (1, "Deep")]
                .into_iter()
                .map(|(index, variant)| EnumVariantMapping {
                    member: members[index].clone(),
                    rust_variant: variant.to_owned(),
                })
                .collect(),
        }),
    }];
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Frame,
        typed_values: &views,
    }
    .with_inputs(CheckedRuleInputs::Frame {
        obligation: site.obligation_identity(),
        link: link.as_link(),
    });
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("frame settlement");
    let Some(CheckedRuleHarness::Frame(frame)) = outcome.checked_rule_harness(0) else {
        panic!(
            "expected the linked enum parameter: {:?}",
            outcome.records()
        );
    };
    let source = &frame.rust.contents;
    assert_eq!(source.matches("kani::any()").count(), 3, "{source}");
    assert!(
        source.contains("let frame_argument_0: i64 = kani::any()"),
        "{source}"
    );
    assert!(
        source.contains("frame_argument_0 >= 0 && frame_argument_0 <= 2"),
        "{source}"
    );
    assert!(
        source.contains("0 => :: filament_user_crate :: Priority :: Warm"),
        "{source}"
    );
    assert!(
        source.contains(
            "::filament_user_crate::Account::deposit_by_amount(&mut post, match frame_argument_0"
        ),
        "{source}"
    );
    assert_eq!(frame.identity.typed_values[0].selection.slot, slot);
    assert_eq!(
        StateFrameIdentity::from_record(&frame.record.contents).unwrap(),
        frame.identity
    );
    let Some(filament_contract_model::CheckedNodeOwner::Model {
        node: model_type, ..
    }) = graph.node(declaration).and_then(|node| node.owner.as_ref())
    else {
        panic!("the selected enum has an exact model declaration identity");
    };
    let invocation = twin.invocation("account", (5, 0), (6, 1)).edited(
        native_twin::INVOCATION_DOCUMENT,
        |document| {
            document["parameters"]["amount"] =
                serde_json::json!({"variant": {"type": model_type, "case": "A"}});
        },
    );
    let run = Run {
        playback: playback_text(&frame.identity, FORBIDDEN_CHECK, &[5, 0, 0]),
        harness: frame.identity.clone(),
        decode_limits: native_twin::frame_decode_limits(),
    };
    let selected = views
        .iter()
        .map(|view| {
            filament_codegen_core::core::typed_value::admit_typed_value(
                &views,
                &package,
                &claim.record.occurrence,
                &view.selection.slot,
                &CheckedMemberType::Variant(declaration.clone()),
            )
            .expect("the fixture independently selects the declared enum")
            .identity()
        })
        .collect::<Vec<_>>();
    let prepared = twin
        .try_typed_frame_replay(&invocation, &run, &selected)
        .expect("the exact replay view and invocation enum member agree");
    assert!(
        matches!(&prepared.wire.source, ReplaySource::Witness(witness) if witness.transcript().contains("amount="))
    );
    let wrong_type = invocation.edited(native_twin::INVOCATION_DOCUMENT, |document| {
        document["parameters"]["amount"]["variant"]["type"] = serde_json::json!("ix://wrong/Kind");
    });
    assert!(matches!(
        twin.try_typed_frame_replay(&wrong_type, &run, &selected),
        Err(FrameReplayError::TypedObservationMismatch { name, parameter: true }) if name == "amount"
    ));
    let mut wrong_view = selected.clone();
    let filament_contract_codegen::TypedValueKindIdentity::Enum(domain) = &mut wrong_view[0].kind
    else {
        panic!("the replay fixture has an enum view");
    };
    let wrong_variant = domain.member_map[1].rust_variant.clone();
    domain.member_map[1].rust_variant = domain.member_map[0].rust_variant.clone();
    domain.member_map[0].rust_variant = wrong_variant;
    assert!(matches!(
        twin.try_typed_frame_replay(&invocation, &run, &wrong_view),
        Err(FrameReplayError::TypedValueIdentityMismatch)
    ));
}

#[trace("FR-015-AC-189", "FR-025-AC-20", "FR-049-AC-12")]
#[test]
fn linked_condition_compares_enum_parameter_and_observed_result() {
    use filament_contract_codegen::kani::generate::frame::ClauseShape;
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, EnumValueView,
        EnumVariantMapping, SelectedCheckedRule, TypedValueKind, TypedValueSelection,
        TypedValueSlot, TypedValueView, V2ClauseParameter,
    };

    let twin = Twin::with_enum_amount_result();
    let user = out_of_line_user_crate();
    fs::write(
        user.path.join("src/lib.rs"),
        r#"
pub enum Priority { Pale = 3, Warm = 29, Deep = 7 }
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account {
    pub fn deposit_by_amount_result(&mut self, amount: Priority) -> Priority { amount }
}

"#,
    )
    .unwrap();
    let mut link = amount_link(&twin, "deposit_by_amount_result");
    link.user_crate = user.path.clone();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let graph = filament_contract_codegen::core::ir::clause::ClauseGraphView::new(&package);
    let scope = ClauseShape::read(&graph, &clause).unwrap().scope;
    let operations = package.model_operations(&scope.object, 16_384).unwrap();
    let operation = operations
        .operations()
        .iter()
        .find(|operation| operation.name() == "deposit")
        .unwrap();
    let Some(CheckedMemberType::Variant(declaration)) = operation.parameters()[0].member_type()
    else {
        panic!("the fixture must select an enum parameter");
    };
    let owner = crate::common::v2_claim::resolved_key(&package, declaration);
    let members =
        ["A", "B", "C"].map(|name| filament_exact::VariantId::new(owner.clone(), name).unwrap());
    let mut claim = crate::common::v2_claim::claim_for(&package, &clause);
    claim.record.parameters = vec![V2ClauseParameter {
        name: "amount".to_owned(),
        minimum: 0,
        maximum: 2,
    }];
    let views = [
        TypedValueSlot::Parameter {
            operation: scope.frame.clone(),
            position: 0,
            name: "amount".to_owned(),
        },
        TypedValueSlot::Result {
            operation: scope.frame,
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
                .map(|(index, variant)| EnumVariantMapping {
                    member: members[index].clone(),
                    rust_variant: variant.to_owned(),
                })
                .collect(),
        }),
    });
    let generate = |typed_values| {
        let item = SelectedCheckedRule {
            package: &package,
            occurrence: &claim.record.occurrence,
            name: "BalanceNeverDrops",
            kind: CheckedRuleKind::Condition,
            typed_values,
        }
        .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
            claim: &claim,
            link: Some(link.as_link()),
            dependencies: None,
        }));
        negotiate_kani_native_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &[item],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            },
        )
        .expect("checked linked condition")
    };
    let outcome = generate(&views);
    let Some(CheckedRuleHarness::Condition(harness)) = outcome.checked_rule_harness(0) else {
        panic!(
            "expected linked enum postcondition: {:?}",
            outcome.records()
        );
    };
    assert_eq!(harness.identity.typed_values.len(), 2);
    for omitted in [&views[..1], &views[1..]] {
        let missing = generate(omitted);
        assert!(
            matches!(
                &missing.records()[0].disposition,
                ObligationDisposition::Unsupported {
                    reason: UnsupportedObligation::TypedValueView {
                        reason: filament_contract_codegen::TypedValueViewRefusal::MissingView,
                        ..
                    }
                }
            ),
            "missing required linked ABI view: {:?}",
            missing.records()
        );
    }
    let source = &harness.rust.contents;
    assert_eq!(source.matches("kani::any()").count(), 3, "{source}");
    assert_eq!(
        source.matches("deposit_by_amount_result").count(),
        1,
        "{source}"
    );
    assert!(source.contains("compare_admitted_enum_ranks"), "{source}");
    assert!(!source.contains("compare_native_enum"), "{source}");
    assert!(!source.contains("Meter :: new"), "{source}");
    assert!(source.contains("subject_result: i64"), "{source}");

    use filament_contract_codegen::{
        decode_v2_clause_falsification_with_typed_values, parse_assertion_playback,
        TypedValueKindIdentity, WitnessDecodeLimits,
    };
    let selected = views
        .iter()
        .map(|view| {
            filament_codegen_core::core::typed_value::admit_typed_value(
                &views,
                &package,
                &claim.record.occurrence,
                &view.selection.slot,
                &CheckedMemberType::Variant(declaration.clone()),
            )
            .unwrap()
            .identity()
        })
        .collect::<Vec<_>>();
    let limits = WitnessDecodeLimits {
        bytes: 4096,
        values: 3,
    };
    let module = harness.identity.module_symbol.as_str();
    let symbol = harness.identity.harness_symbol.as_str();
    let path = format!("{module}::{symbol}");
    let transcript =
        native_twin::playback_text_for_path(&path, "selected postcondition", &[5, 0, 1]);
    let playback =
        parse_assertion_playback(&transcript, symbol, module, limits.bytes, limits.values)
            .expect("the playback has two receiver draws and one enum argument draw");
    let decoded = decode_v2_clause_falsification_with_typed_values(
        harness, &playback, limits, &package, &selected,
    )
    .unwrap();
    let [_, _, (
        name,
        fsl_replay::WitnessValue::Enum {
            declaration,
            member,
        },
    )] = decoded.as_slice()
    else {
        panic!("expected one enum argument after both receiver fields: {decoded:?}");
    };
    assert_eq!(name, "amount");
    assert_eq!(declaration, &owner);
    assert_eq!(member, "B");

    let mut foreign = selected.clone();
    let TypedValueKindIdentity::Enum(domain) = &mut foreign[0].kind else {
        panic!("the first view belongs to the enum parameter");
    };
    domain.member_map.swap(0, 1);
    assert_eq!(
        decode_v2_clause_falsification_with_typed_values(
            harness, &playback, limits, &package, &foreign
        )
        .unwrap_err()
        .code,
        "cg_witness_typed_value_identity_mismatch",
    );
    assert_eq!(
        filament_contract_codegen::decode_v2_clause_falsification(harness, &playback, limits)
            .unwrap_err()
            .code,
        "cg_witness_typed_value_identity_mismatch",
    );
}

#[trace("FR-015-AC-189")]
#[test]
fn checked_mixed_boolean_and_enum_cover_refuses_without_a_harness() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleInputs, CheckedRuleKind, SelectedCheckedRule, V2ClauseRead,
    };

    let condition = "result = (self.audit = Bank::audit_range::Clear and self.enabled)";
    let twin = Twin::with_bounded_amount_implication_condition(condition)
        .with_variant_audit()
        .with_boolean_enabled_field();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.semantic_form.as_ref() == "object_type")
        .expect("selected Account object");
    let fields = package
        .model_object_fields(&object.node_id)
        .expect("selected Account fields");
    let Some(CheckedMemberType::Variant(_)) = fields.field("audit").unwrap().member_type()
    else {
        panic!("audit is the selected enum field");
    };
    let mut claim = crate::common::v2_claim::claim_for(&package, &clause);
    claim.record.state_reads = ["audit", "enabled"]
        .into_iter()
        .map(|name| V2ClauseRead {
            declaring_node_id: fields.field(name).unwrap().declaring_node_id().clone(),
            field_name: name.to_owned(),
            minimum: 0,
            maximum: 1,
            element: None,
        })
        .collect();
    let enum_view = variant_audit_view(&package, &claim.record.occurrence);
    let link = capture_recipe::bound_link::link_for(
        &twin,
        "BalanceNeverDrops",
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; enabled to "enabled"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" (amount to "amount");
}
"#,
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/state_frame_support")),
    );
    let enum_views = [enum_view];
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "BalanceNeverDrops",
        kind: CheckedRuleKind::Condition,
        typed_values: &enum_views,
    }
    .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("mixed cover is a typed, nonfatal refusal");
    assert!(outcome.checked_rule_harness(0).is_none());
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseConditionNotRendered { .. }
        }
    ), "mixed enum/Boolean cover refusal: {:?}", outcome.records());
}

#[trace("FR-015-AC-189")]
#[test]
fn mixed_enum_and_boolean_precondition_requires_its_enum_view() {
    use filament_contract_codegen::{
        CheckedClauseInputs, CheckedRuleInputs, CheckedRuleKind, EnumValueView,
        EnumVariantMapping, SelectedCheckedRule, TypedValueKind, TypedValueSelection,
        TypedValueSlot, TypedValueView,
    };

    let twin = Twin::with_bounded_amount_implication_condition("result = amount")
        .with_enum_amount()
        .with_enum_and_boolean_precondition();
    let (package, clause) = twin.emitted_package("EnumAndBoolean");
    assert_eq!(
        package
            .term(&clause)
            .and_then(|term| match term {
                filament_contract_model::CheckedTerm::Application { operation, .. } => {
                    operation.state_clause_kind().ok().flatten()
                }
                _ => None,
            }),
        Some(filament_contract_model::StateClauseKind::Precondition),
        "this control reaches the enum precondition route"
    );
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let graph = filament_contract_codegen::core::ir::clause::ClauseGraphView::new(&package);
    let Some(filament_contract_model::CheckedTerm::Application { arguments, .. }) =
        package.term(&clause)
    else {
        panic!("selected state clause application");
    };
    let [_, filament_contract_model::CheckedTerm::Reference { target: anchor }, _] =
        arguments.as_slice()
    else {
        panic!("selected state clause has its operation anchor");
    };
    let scope = graph.scope(anchor).expect("selected precondition operation scope");
    let operations = package
        .model_operations(&scope.object, 16_384)
        .expect("checked operation");
    let operation = operations
        .operations()
        .iter()
        .find(|operation| operation.name() == "deposit")
        .expect("deposit operation");
    let Some(CheckedMemberType::Variant(declaration)) = operation.parameters()[0].member_type()
    else {
        panic!("amount is the selected enum parameter");
    };
    let owner = crate::common::v2_claim::resolved_key(&package, &declaration);
    let members = ["A", "B", "C"]
        .map(|name| filament_exact::VariantId::new(owner.clone(), name).unwrap());
    let enum_view = TypedValueView {
        selection: TypedValueSelection {
            package: filament_contract_model::ContractSourceV1 {
                name: package.name().into(),
                lock: package.lock().clone(),
            },
            occurrence: claim.record.occurrence.clone(),
            slot: TypedValueSlot::Parameter {
                operation: scope.frame,
                position: 0,
                name: "amount".to_owned(),
            },
        },
        kind: TypedValueKind::Enum(EnumValueView {
            declaration: declaration.clone(),
            ordered: false,
            members: members.to_vec(),
            mappings: ["A", "B", "C"]
                .iter()
                .zip(&members)
                .map(|(rust_variant, member)| EnumVariantMapping {
                    member: member.clone(),
                    rust_variant: (*rust_variant).to_owned(),
                })
                .collect(),
        }),
    };
    let enum_views = [enum_view];
    let link = capture_recipe::bound_link::link_for(
        &twin,
        "EnumAndBoolean",
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" (amount to "amount", enabled to "enabled");
}
"#,
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/state_frame_support")),
    );
    let item = SelectedCheckedRule {
        package: &package,
        occurrence: &claim.record.occurrence,
        name: "EnumAndBoolean",
        kind: CheckedRuleKind::Condition,
        typed_values: &enum_views,
    }
    .with_inputs(CheckedRuleInputs::Condition(CheckedClauseInputs {
        claim: &claim,
        link: Some(link.as_link()),
        dependencies: None,
    }));
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("an absent enum view is a typed refusal");
    assert!(outcome.checked_rule_harness(0).is_none());
    assert!(matches!(
        &outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseConditionNotRendered { .. }
        }
    ), "mixed enum/Boolean precondition has a named refusal and no harness: {:?}", outcome.records());
}

/// The playback is decoded against the harness's draw order, not the order of its ranges or its
/// grants: a harness that draws `audit` first reads the first playback value as `audit`, and the
/// pre snapshot tie sees that.
#[trace("FR-024-AC-23", "FR-024-AC-25", "TC-035")]
#[test]
fn tc_035_the_playback_is_decoded_in_the_harnesss_draw_order() {
    let twin = Twin::new().with_reversed_account_fields();
    let harness = generated_from_twin(
        &twin,
        "BalanceNeverDrops",
        &["audit", "balance"],
        SUBJECT_PATH,
    )
    .frame
    .identity;
    // Draw order `audit`, `balance`: the playback `[0, 5]` is the pre state `balance = 5`,
    // `audit = 0` the invocation holds.
    let run = run_of(&harness, [0, 5]);
    let replay = replay_of(&twin, "deposit", &run).expect("the playback ties to the pre state");
    let ReplaySource::Witness(witness) = &replay.wire.source else {
        panic!("a frame replay is a witness replay");
    };
    assert!(
        witness.transcript().ends_with("|audit=0;balance=5>>>"),
        "{}",
        witness.transcript()
    );
    // The same values read in declaration order are the pre state `balance = 0`, `audit = 5`.
    let swapped = refused(replay_of(&twin, "deposit", &run_of(&harness, [5, 0])));
    assert!(
        matches!(
            swapped,
            FrameReplayError::PreState(PreStateFault::Differs { ref field, decoded: 5, snapshot: 0 })
                if field == "audit"
        ),
        "{swapped}"
    );
}

/// An emitted Boolean model field is drawn without an integer domain. FSL refuses an integer
/// playback against that same source model; CG retains the field and persisted reason as context.
#[trace("FR-015-AC-81", "TC-035")]
#[test]
fn tc_035_a_field_with_no_declared_range_is_decoded_and_not_checked() {
    let twin = Twin::without_audit_range();
    let harness = generated_from_twin(&twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH)
        .frame
        .identity;
    assert_eq!(harness.state_fields, ["balance", "audit"]);
    assert_eq!(harness.domains.len(), 1);
    assert_eq!(harness.domains[0].field, "balance");
    assert_eq!(harness.unranged.len(), 1);
    assert_eq!(harness.unranged[0].field, "audit");
    assert_eq!(
        harness.unranged[0].reason,
        filament_contract_codegen::StateUnrangedReason::TypeNotRange
    );
    let audit = 5_000_000_000_i64;
    let invocation = twin.invocation("account", (5, audit), (5, audit));
    let replay = twin
        .try_frame_replay(
            "deposit",
            &invocation,
            "account",
            "audit",
            &run_of(&harness, [5, audit]),
        )
        .expect("the unranged playback builds");
    let error = replay
        .replay()
        .expect_err("FSL refuses an integer for the selected Boolean field");
    let FrameReplayError::Refused { refusal, unranged } = &error else {
        panic!("expected FSL refusal: {error}")
    };
    assert_eq!(unranged, &harness.unranged);
    let terminal = filament_contract_codegen::run_terminal_value(
        &crate::terminal_map::synthetic_evidence(
            KaniRunOutcome::Falsified {
                counterexample: "model-type mismatch".to_owned(),
            },
            0,
        ),
        Some((&error).into()),
    )
    .expect("a falsified run has a settlement");
    crate::assert_terminal_value_eq!(
        terminal,
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(refusal.code()))
    );
}

/// The same FSL source model supplies CG's selected field range and FSL replay within the
/// integer range its current source representation can express. The out-of-range playback is
/// stopped by CG's declared-domain check before FSL replay.
#[trace("FR-015-AC-77", "FR-024-AC-32", "TC-035")]
#[test]
fn tc_035_a_source_model_range_within_jcs_safe_integer_replays_without_override() {
    let twin = Twin::with_field_ranges((0, 1000), (0, 1_000_000));
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("selected object declaration");
    assert_eq!(
        package
            .model_object_fields(&object.node_id)
            .expect("selected fields")
            .field("audit")
            .expect("present audit")
            .member_type(),
        Some(&CheckedMemberType::IntRange {
            lower: 0,
            upper: 1_000_000,
        })
    );
    let harness = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .expect("the source model generates")
    .frame
    .identity;
    assert_eq!(
        harness
            .domains
            .iter()
            .find(|domain| domain.field == "audit")
            .map(|domain| (domain.minimum, domain.maximum)),
        Some((0, 1_000_000))
    );
    let invocation = twin.invocation("account", (5, 999_999), (5, 999_999));
    twin.try_frame_replay(
        "deposit",
        &invocation,
        "account",
        "audit",
        &run_of(&harness, [5, 999_999]),
    )
    .expect("matching source-model replay builds")
    .replay()
    .expect("FSL admits the source-model pre state");
    let outside = 1_000_001;
    let invocation = twin.invocation("account", (5, outside), (5, outside));
    assert!(matches!(
        twin.try_frame_replay(
            "deposit",
            &invocation,
            "account",
            "audit",
            &run_of(&harness, [5, outside]),
        ),
        Err(FrameReplayError::OutOfDomain { field, value })
            if field == "audit" && value == outside
    ));
}

/// A checked package admitted against a selected wide model records `TypeNotRange` and keeps
/// that context on refusal. FSL replay recompiles the original 0..1000 source model in this
/// fixture, so this test does not establish same-model replay of the wide override.
#[trace("FR-015-AC-81", "TC-025")]
#[test]
fn tc_025_wide_model_override_preserves_unranged_context_without_a_replay_claim() {
    let twin = Twin::build(&["balance"], &[CLAUSES[0]], 0);
    let (package, clause) = twin.emitted_package_with_wide_audit_range("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("selected object declaration");
    assert_eq!(
        package
            .model_object_fields(&object.node_id)
            .expect("selected fields")
            .field("audit")
            .expect("present audit")
            .member_type(),
        Some(&CheckedMemberType::IntRange {
            lower: 0,
            upper: i128::from(i64::MAX) + 1,
        })
    );
    let harness = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        twin.minted_role_identities("BalanceNeverDrops"),
    )
    .expect("the selected clause generates")
    .frame
    .identity;
    assert_eq!(harness.state_fields, ["balance", "audit"]);
    assert_eq!(
        harness
            .domains
            .iter()
            .map(|domain| domain.field.as_str())
            .collect::<Vec<_>>(),
        ["balance"],
        "only the ranged field has a domain"
    );
    assert_eq!(harness.unranged.len(), 1);
    assert_eq!(harness.unranged[0].field, "audit");
    assert_eq!(
        harness.unranged[0].reason,
        filament_contract_codegen::StateUnrangedReason::TypeNotRange
    );
    let unranged = -1_i64;
    let invocation = twin.invocation("account", (5, unranged), (5, unranged));
    let replay = twin
        .try_frame_replay(
            "deposit",
            &invocation,
            "account",
            "audit",
            &run_of(&harness, [5, unranged]),
        )
        .unwrap_or_else(|error| panic!("an unranged value is not refused: {error}"));
    let ReplaySource::Witness(witness) = &replay.wire.source else {
        panic!("a frame replay is a witness replay");
    };
    assert!(
        witness.transcript().ends_with("|balance=5;audit=-1>>>"),
        "{}",
        witness.transcript()
    );
    let error = replay
        .replay()
        .expect_err("FSL refuses the pre state outside the original source model range");
    assert!(
        matches!(
            &error,
            FrameReplayError::Refused { unranged, .. }
                if unranged == &harness.unranged
                    && unranged.len() == 1
                    && unranged[0].field == "audit"
                    && unranged[0].reason == filament_contract_codegen::StateUnrangedReason::TypeNotRange
        ),
        "{error}"
    );
    let FrameReplayError::Refused { refusal, .. } = &error else {
        unreachable!("the FSL refusal was checked above")
    };
    let terminal = filament_contract_codegen::run_terminal_value(
        &crate::terminal_map::synthetic_evidence(
            KaniRunOutcome::Falsified {
                counterexample: "model-type mismatch".to_owned(),
            },
            0,
        ),
        Some((&error).into()),
    )
    .expect("a falsified run has a settlement");
    crate::assert_terminal_value_eq!(
        terminal,
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(refusal.code()))
    );
    let inside = 5_i64;
    let invocation = twin.invocation("account", (5, inside), (5, inside));
    let replay = twin
        .try_frame_replay(
            "deposit",
            &invocation,
            "account",
            "audit",
            &run_of(&harness, [5, inside]),
        )
        .expect("an in-range playback builds");
    replay.replay().expect("the in-range pre state is admitted");
}

/// The transcript `Witness::parse` is given is the one rendering function's, over the decoded
/// values, the harness path and the check text the decode names: it is not a fixed text, and a
/// different playback gives a different transcript.
#[trace("FR-024-AC-25", "FR-024-AC-2", "TC-035")]
#[test]
fn tc_035_the_frame_witness_is_rendered_from_the_decoded_playback() {
    let twin = Twin::new();
    let harness = frame_harness(&twin);
    for (balance, audit) in [(5, 0), (7, 3)] {
        let invocation = twin.invocation("account", (balance, audit), (balance, audit + 1));
        let replay = twin
            .try_frame_replay(
                "deposit",
                &invocation,
                "account",
                "audit",
                &run_of(&harness, [balance, audit]),
            )
            .expect("builds");
        let expected = format!(
            "<<<assertion|{}|{FORBIDDEN_CHECK}|balance={balance};audit={audit}>>>",
            harness.harness_path()
        );
        let ReplaySource::Witness(witness) = &replay.wire.source else {
            panic!("a frame replay is a witness replay");
        };
        assert_eq!(witness.transcript(), expected);
        assert_eq!(
            replay.packet.source,
            Some(fsl_replay::EnvelopeSource::Witness(witness.clone()))
        );
    }
}

/// The playback of another harness, a playback with the wrong number of values and one with a
/// wrong-width value each return a typed decode refusal carrying the decoder's cause, and the
/// call site is not reached: the operation the unit does not name would otherwise be a
/// `CallSite` refusal, as it is for the playback that decodes.
#[trace("FR-024-AC-25", "TC-035")]
#[test]
fn tc_035_a_playback_that_does_not_decode_is_refused_before_the_call_site() {
    let twin = Twin::new();
    let mut harness = frame_harness(&twin);
    harness.scope.operation = "withdraw".to_owned();
    let good = run_of(&harness, [5, 0]);
    assert!(
        matches!(
            refused(replay_of(&twin, "withdraw", &good)),
            FrameReplayError::CallSite(_)
        ),
        "the control reaches the call site"
    );

    let mut sibling = harness.clone();
    sibling.module_symbol = ModuleSymbol::try_from("sibling_module").unwrap();
    let other_harness = Run {
        playback: playback_text(&sibling, FORBIDDEN_CHECK, &[5, 0]),
        harness: harness.clone(),
        decode_limits: good.decode_limits,
    };
    let short = Run {
        playback: playback_text(&harness, FORBIDDEN_CHECK, &[5]),
        harness: harness.clone(),
        decode_limits: good.decode_limits,
    };
    let wrong_width = Run {
        playback: good
            .playback
            .replacen("vec![5, 0, 0, 0, 0, 0, 0, 0]", "vec![5, 0, 0, 0]", 1),
        harness: harness.clone(),
        decode_limits: good.decode_limits,
    };
    assert_ne!(wrong_width.playback, good.playback);
    for (run, code) in [
        (&other_harness, "cg_witness_harness_identity_mismatch"),
        (&short, "kani_witness_arity_mismatch"),
        (&wrong_width, "kani_witness_width_mismatch"),
    ] {
        let error = refused(replay_of(&twin, "withdraw", run));
        let FrameReplayError::Decode(cause) = &error else {
            panic!("{code}: {error}");
        };
        assert_eq!(cause.code, code, "{error}");
    }
}

/// A decoded value at either end of its field's declared range is admitted, and the values one
/// below and one above are refused naming the field and the value, before the call site (the
/// operation the unit does not name would otherwise be a `CallSite` refusal).
#[trace("FR-024-AC-26", "FR-024-AC-3", "TC-035")]
#[test]
fn tc_035_a_decoded_value_outside_its_declared_range_is_refused_at_the_endpoints() {
    let twin = Twin::new();
    let harness = frame_harness(&twin);
    assert_eq!(
        harness
            .domains
            .iter()
            .map(|domain| domain.field.as_str())
            .collect::<Vec<_>>(),
        harness.state_fields,
        "every field of the fixture has a range, in draw order"
    );
    let mut unlocatable = harness.clone();
    unlocatable.scope.operation = "withdraw".to_owned();
    for (position, domain) in harness.domains.iter().enumerate() {
        let at = |value: i64| {
            let mut values = [0, 0];
            values[position] = value;
            values
        };
        for admitted in [domain.minimum, domain.maximum] {
            let values = at(admitted);
            let invocation =
                twin.invocation("account", (values[0], values[1]), (values[0], values[1]));
            twin.try_frame_replay(
                "deposit",
                &invocation,
                "account",
                "audit",
                &run_of(&harness, values),
            )
            .unwrap_or_else(|error| panic!("{} = {admitted} is admitted: {error}", domain.field))
            .replay()
            .unwrap_or_else(|error| panic!("{} = {admitted} reaches FSL: {error}", domain.field));
        }
        for outside in [domain.minimum - 1, domain.maximum + 1] {
            let error = refused(replay_of(
                &twin,
                "withdraw",
                &run_of(&unlocatable, at(outside)),
            ));
            assert!(
                matches!(
                    &error,
                    FrameReplayError::OutOfDomain { field, value }
                        if *field == domain.field && *value == outside
                ),
                "{} = {outside}: {error}",
                domain.field
            );
        }
    }
}

/// The pre snapshot the invocation names must hold the decoded values. The invocation of the
/// playback's own pre state settles `reproduced-with-evaluated-witness`, `violation`, naming the
/// written field; the invocation of a different pre state, in either field, is refused naming the
/// field and both values.
#[trace("FR-024-AC-27", "TC-035")]
#[test]
fn tc_035_the_invocation_of_the_playbacks_own_pre_state_replays_and_another_is_refused() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let own = twin.invocation("account", (5, 0), (6, 1));
    let result = twin
        .frame_replay(&own, "account", "audit", &run)
        .replay()
        .expect("the replay settles");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("a witness-sourced replay settles on the witness arm");
    };
    assert_eq!(
        arm.settlement(),
        WitnessSettlement::ReproducedWithEvaluatedWitness
    );
    assert_eq!(arm.category(), Category::Violation);
    let Some(FrameChange::FieldWrite { field, .. }) = result.found().map(|found| &found.change)
    else {
        panic!("the replay found a field write: {:?}", result.found());
    };
    assert_eq!(field.as_str(), "audit");

    for (pre, field, snapshot) in [((6, 0), "balance", 6), ((5, 1), "audit", 1)] {
        let other = twin.invocation("account", pre, (6, 1));
        let error = refused(twin.try_frame_replay("deposit", &other, "account", "audit", &run));
        assert!(
            matches!(
                &error,
                FrameReplayError::PreState(PreStateFault::Differs {
                    field: named,
                    decoded,
                    snapshot: held,
                }) if named == field && *held == snapshot && *decoded == if field == "balance" { 5 } else { 0 }
            ),
            "{pre:?}: {error}"
        );
    }
}

/// An invocation or pre snapshot that is not provided, is not of the shape `state_clause`
/// writes, lacks the object, or lacks a field or holds a non-integer for it is refused naming what
/// is missing. Each edited document retains its identity, so these refusals are the tie's own.
#[trace("FR-024-AC-27", "TC-035")]
#[test]
fn tc_035_a_pre_state_that_cannot_be_read_from_the_invocation_is_refused_by_name() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let base = twin.invocation("account", (5, 0), (6, 1));
    let fault = |invocation: &Invocation| {
        let error = refused(twin.try_frame_replay("deposit", invocation, "account", "audit", &run));
        match error {
            FrameReplayError::PreState(fault) => fault,
            other => panic!("not a pre-state refusal: {other}"),
        }
    };
    assert_eq!(
        fault(&base.without(INVOCATION_DOCUMENT)),
        PreStateFault::InvocationNotProvided
    );
    // An invocation that does not name its pre snapshot or address its object is not the
    // document `state_clause` writes.
    for member in ["pre", "self"] {
        assert_eq!(
            fault(&base.edited(INVOCATION_DOCUMENT, |document| {
                document.as_object_mut().expect("object").remove(member);
            })),
            PreStateFault::InvocationUnreadable,
            "{member}"
        );
    }
    assert!(matches!(
        fault(&base.without(PRE_DOCUMENT)),
        PreStateFault::PreNotProvided { .. }
    ));
    assert_eq!(
        fault(&base.edited(PRE_DOCUMENT, |document| {
            document["populations"] = json!("none");
        })),
        PreStateFault::PreUnreadable
    );
    assert_eq!(
        fault(&base.edited(PRE_DOCUMENT, |document| {
            document["populations"][0]["objects"][0]["key"] = json!("another");
        })),
        PreStateFault::ObjectMissing {
            population: "ix://test/bank/accounts".to_owned(),
            key: "account".to_owned(),
        }
    );
    assert_eq!(
        fault(&base.edited(PRE_DOCUMENT, |document| {
            document["populations"][0]["objects"][0]["fields"]
                .as_object_mut()
                .expect("fields")
                .remove("audit");
        })),
        PreStateFault::FieldMissing {
            field: "audit".to_owned()
        }
    );
    assert_eq!(
        fault(&base.edited(PRE_DOCUMENT, |document| {
            document["populations"][0]["objects"][0]["fields"]["balance"] =
                json!({"integer": "five"});
        })),
        PreStateFault::FieldNotInteger {
            field: "balance".to_owned()
        }
    );
}

/// Replacing invocation or pre snapshot bytes leaves no document with the requested identity.
/// The pre-state tie distinguishes the missing reference without computing a digest (FR-024-AC-27).
#[trace("FR-024-AC-27", "TC-035")]
#[test]
fn tc_035_unrelated_document_bytes_leave_the_pre_state_absent() {
    let twin = Twin::new();
    let run = forbidden_run(&twin);
    let base = twin.invocation("account", (5, 0), (6, 1));
    for index in [INVOCATION_DOCUMENT, PRE_DOCUMENT] {
        let mismatched = base.replaced(index, br#"{"unrelated":true}"#);
        let error =
            refused(twin.try_frame_replay("deposit", &mismatched, "account", "audit", &run));
        let FrameReplayError::PreState(fault) = error else {
            panic!("{index}: the pre-state tie must name the missing document: {error}");
        };
        let observed = format!("{fault:?}");
        assert!(
            matches!(
                (index, fault),
                (INVOCATION_DOCUMENT, PreStateFault::InvocationNotProvided)
                    | (PRE_DOCUMENT, PreStateFault::PreNotProvided { .. })
            ),
            "{index}: the pre-state tie must distinguish the missing document: {observed}"
        );
    }
    twin.try_frame_replay("deposit", &base, "account", "audit", &run)
        .map(|_| ())
        .unwrap_or_else(|error| panic!("the matching documents build: {error}"));
}

/// A state field listed twice is refused: the decoder refuses the schema, and a record that lists
/// one is not read as a frame identity.
#[trace("FR-024-AC-23", "TC-035")]
#[test]
fn tc_035_a_repeated_state_field_is_refused_by_the_decoder_and_the_record() {
    let twin = Twin::new();
    let mut harness = frame_harness(&twin);
    harness.state_fields = vec!["balance".to_owned(), "balance".to_owned()];
    harness.property = StateFrameProperty::Frame {
        granted: vec!["balance".to_owned()],
        checked: vec!["balance".to_owned()],
    };
    let error = refused(replay_of(&twin, "deposit", &run_of(&harness, [5, 0])));
    assert!(
        matches!(
            &error,
            FrameReplayError::Decode(cause)
                if cause.code == "cg_witness_schema_duplicate_binding" && cause.context == "balance"
        ),
        "{error}"
    );

    let generated =
        generated_from_twin(&twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH).frame;
    let mut record: Value = serde_json::from_str(&generated.record.contents).expect("record");
    record["identity"]["state_fields"] = json!(["balance", "balance"]);
    let error = StateFrameIdentity::from_record(&record.to_string())
        .expect_err("a repeated field is not a draw order");
    assert!(
        matches!(&error, StateFrameRecordError::RepeatedField { field } if field == "balance"),
        "{error}"
    );
}

/// A harness scoped to another operation than the one requested is a `ScopeMismatch` naming
/// `operation`, before the call site (the requested operation the unit does not name would
/// otherwise be a `CallSite` refusal). A harness whose anchor or frame is not the one the call
/// site names is a `ScopeMismatch` naming that member after it.
#[trace("FR-024-AC-28", "TC-035")]
#[test]
fn tc_035_a_harness_scope_that_is_not_the_requested_operation_is_refused_by_member() {
    let twin = Twin::new();
    let fixture = emitted_fixture(&twin, "BalanceNeverDrops");
    let site = twin.operation_site("deposit").expect("located");
    let aligned = frame_harness(&twin);

    let error = refused(replay_of(&twin, "withdraw", &run_of(&aligned, [5, 0])));
    assert!(
        matches!(
            &error,
            FrameReplayError::ScopeMismatch { member: ScopeMember::Operation, harness, named }
                if harness == "deposit" && named == "withdraw"
        ),
        "{error}"
    );

    // An admitted object node cannot stand in for the selected anchor.
    let mut unaligned = aligned.clone();
    unaligned.scope.anchor = fixture.object.clone();
    let error = refused(replay_of(&twin, "deposit", &run_of(&unaligned, [5, 0])));
    assert!(
        matches!(
            &error,
            FrameReplayError::ScopeMismatch { member: ScopeMember::Anchor, harness, named }
                if *harness == format!("{:?}", fixture.object) && *named == site.anchor.to_string()
        ),
        "{error}"
    );

    let mut other_frame = aligned.clone();
    other_frame.scope.frame = fixture.anchor.clone();
    let error = refused(replay_of(&twin, "deposit", &run_of(&other_frame, [5, 0])));
    assert!(
        matches!(
            &error,
            FrameReplayError::ScopeMismatch { member: ScopeMember::Frame, harness, named }
                if *harness == format!("{:?}", fixture.anchor) && *named == site.frame.to_string()
        ),
        "{error}"
    );
    replay_of(&twin, "deposit", &run_of(&aligned, [5, 0])).expect("the aligned scope builds");
}

/// The anchor and frame nodes of the package FSL itself emits from the twin's unit
/// (`call_site`'s package bytes, admitted by the model reader) have, as `CheckedNodeId`s, exactly
/// the ids `call_site` names as the site's `anchor` and `frame`, and the anchor binds that frame:
/// the node ids the generator reads from a package and the wire ids the replay requires are one
/// id, with no rebase.
#[trace("FR-024-AC-28", "FR-024-AC-30", "TC-035")]
#[test]
fn tc_035_the_node_ids_of_the_package_fsl_emits_are_the_ids_call_site_names() {
    let twin = Twin::new();
    let (package, _) = twin.emitted_package("BalanceNeverDrops");
    let site = twin.operation_site("deposit").expect("located");
    let node_of = |form: &str| {
        let found = package
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| &*node.node_tag == "state" && &*node.semantic_form == form)
            .collect::<Vec<_>>();
        let [only] = found[..] else {
            panic!("one `{form}` node in the package, found {}", found.len());
        };
        only
    };
    let anchor = node_of("operation_anchor");
    let frame = node_of("frame");
    assert!(native_twin::node_matches_site(
        package
            .structural_key(&anchor.node_id)
            .expect("admitted anchor key"),
        site.anchor.view()
    ));
    assert!(native_twin::node_matches_site(
        package
            .structural_key(&frame.node_id)
            .expect("admitted frame key"),
        site.frame.view()
    ));
    let bound_frame = match &anchor.body {
        CheckedTerm::OperationAnchorBody(body) => {
            body.members.iter().find_map(|member| match member {
                CheckedTerm::Binding { name, value, .. } if name.as_ref() == "frame" => {
                    match value.as_ref() {
                        CheckedTerm::Reference { target } => Some(target),
                        _ => None,
                    }
                }
                _ => None,
            })
        }
        _ => None,
    };
    assert_eq!(bound_frame, Some(&frame.node_id));
    let fixture_scope =
        generated_from_twin(&twin, "BalanceNeverDrops", &STATE_FIELDS, SUBJECT_PATH)
            .frame
            .identity
            .scope;
    assert_eq!(fixture_scope.anchor, anchor.node_id);
    assert_eq!(fixture_scope.frame, frame.node_id);
}

/// FSL's emitted object body is empty; the admitted model's accessor supplies both ranges,
/// including the unread `audit` field.
#[trace("FR-015-AC-77", "FR-015-AC-79")]
#[test]
fn tc_025_the_generator_uses_model_fields_of_the_package_fsl_emits() {
    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let object = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &*node.semantic_form == "object_type")
        .expect("the package holds the object type");
    assert_eq!(
        match &object.body {
            CheckedTerm::Aggregate { members, .. } => Some(members.len()),
            _ => None,
        },
        Some(0),
        "FSL emits the object type with no members in its body"
    );
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("the accessor supplies both ranges");
    let expected = model::FIELDS
        .map(|(field, (minimum, maximum))| StateFieldDomain {
            field: field.to_owned(),
            minimum,
            maximum,
        })
        .to_vec();
    assert_eq!(generated.frame.identity.domains, expected);
    assert_eq!(generated.postcondition.identity.domains, expected);
    assert_eq!(generated.frame.identity.state_fields, STATE_FIELDS);
    assert_eq!(generated.postcondition.identity.state_fields, STATE_FIELDS);
    assert_eq!(generated.frame.identity.scope.object, object.node_id);
    assert!(generated.frame.identity.unranged.is_empty());
    let site = twin.operation_site("deposit").expect("located");
    let assert_scope = |package: &CheckedPackageV2, generated: &StateFrameObligations| {
        let node_for = |view| {
            package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    package
                        .structural_key(&node.node_id)
                        .is_some_and(|key| native_twin::node_matches_site(key, view))
                })
                .expect("call_site node")
                .node_id
                .clone()
        };
        let anchor = node_for(site.anchor.view());
        let frame = node_for(site.frame.view());
        for scope in [
            &generated.frame.identity.scope,
            &generated.postcondition.identity.scope,
        ] {
            assert_eq!(scope.anchor, anchor);
            assert_eq!(scope.frame, frame);
        }
    };
    assert_scope(&package, &generated);

    let balance_only = Twin::build(&model::GRANTED, &[CLAUSES[0]], 0);
    let unread = generated_from_twin(
        &balance_only,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        SUBJECT_PATH,
    );
    assert_eq!(unread.frame.identity.domains, expected);
    assert_eq!(unread.postcondition.identity.domains, expected);
    let balance_oracle =
        generate_v2_clause_oracle(&package, &clause).expect("the balance condition oracle");
    assert!(
        balance_oracle
            .descriptor
            .inputs
            .iter()
            .all(|input| !input.name.ends_with("_audit")),
        "audit is unread"
    );
    let replay = StateClauseReplay::new(twin.state_clause_inputs(
        &package,
        &clause,
        "BalanceNeverDrops",
        (5, 7),
        (4, 7),
    ))
    .expect("emitted state clause replay resolves model ranges");
    let replay_domains = replay.packet().declared_domains.as_ref().expect("domains");
    assert_eq!(replay_domains.len(), expected.len());
    for (replay_domain, expected_domain) in replay_domains.iter().zip(&expected) {
        assert_eq!(
            replay_domain.bound(),
            &FiniteBound::integer_range(
                Integer::from(expected_domain.minimum),
                Integer::from(expected_domain.maximum)
            )
            .expect("valid model range")
        );
    }

    let (audit_package, _) = twin.emitted_package("AuditNeverDrops");
    let audit = generated_from_twin(&twin, "AuditNeverDrops", &STATE_FIELDS, SUBJECT_PATH);
    assert_eq!(audit.frame.identity.domains, expected);
    assert_eq!(audit.postcondition.identity.domains, expected);
    assert_eq!(audit.frame.identity.state_fields, STATE_FIELDS);
    assert_eq!(audit.postcondition.identity.state_fields, STATE_FIELDS);
    assert_scope(&audit_package, &audit);
}

/// The accessor's model order supplies every draw, while the caller's requested names are still
/// validated against the model and an absent name is refused explicitly.
#[trace("FR-015-AC-77", "FR-015-AC-79")]
#[test]
fn tc_025_model_field_table_supplies_all_fields_in_model_order() {
    let twin = Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let generated = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            package: &package,
            clause: &clause,
            link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                &package, &clause, "deposit",
            )
            .as_link(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect("both named fields resolve");
    assert_eq!(generated.frame.identity.state_fields, STATE_FIELDS);
    assert_eq!(
        generated
            .frame
            .identity
            .domains
            .iter()
            .map(|domain| domain.field.as_str())
            .collect::<Vec<_>>(),
        STATE_FIELDS
    );

    let mut incomplete = capture_recipe::synthetic_frame_link(&package, &clause, "deposit").clone();
    for (_, binding) in &mut incomplete.bound.bindings {
        if let fsl_semantics::check::CheckedBinding::Object(object) = binding {
            object.fields.retain(|name, _| name.as_str() != "audit");
        }
    }
    let absent = generate_state_frame_obligations(
        crate::generation_context::generation_context!(),
        &StateFrameRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(KANI_TIMEOUT),
            link: incomplete.as_link(),
            ..StateFrameRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                    KANI_TIMEOUT,
                ),
                package: &package,
                clause: &clause,
                link: crate::kani_obligations_state_frame::capture_recipe::synthetic_frame_link(
                    &package, &clause, "deposit",
                )
                .as_link(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
            }
        },
        crate::common::state_frame_identities::roles(),
    )
    .expect_err("a model field without a Rust mapping refuses");
    assert!(matches!(
        absent,
        StateFrameRefusal::RuleFunction { source } if source.element == "audit"
    ));
}

/// The frame envelope declares no domain: `declared_domains` is present and empty.
#[trace("FR-024-AC-29", "TC-035")]
#[test]
fn tc_035_the_frame_envelope_declares_no_domain() {
    let twin = Twin::new();
    let replay = replay_of(&twin, "deposit", &forbidden_run(&twin)).expect("builds");
    assert_eq!(replay.packet.declared_domains, Some(Vec::new()));
}

// ---- kani lane ---------------------------------------------------------------

const KANI_TIMEOUT: Duration = Duration::from_secs(600);

const SMALL_FRAME_CEILINGS: filament_contract_codegen::ProofCeilings =
    filament_contract_codegen::ProofCeilings {
        memory_bytes: std::num::NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
        wall_clock: Duration::from_secs(120),
    };

fn scratch(name: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("state-frame-{name}-{}-{nonce}", std::process::id()));
    fs::create_dir_all(path.join("src")).expect("scratch");
    path
}

/// Runs `harness` with the real prover over the subject module every generated harness names.
pub(crate) fn prove(harness: &StateFrameHarness) -> KaniRunOutcome {
    prove_evidence(harness).outcome
}

/// Retains real run evidence for terminal projection after replay.
#[implements("FR-017-AC-70")]
pub(crate) fn prove_evidence(
    harness: &StateFrameHarness,
) -> filament_contract_codegen::KaniExecutionEvidence {
    let cancel = filament_exact::Cancel::new();
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let directory = scratch("crate");
    fs::write(
        directory.join("src/lib.rs"),
        capture_recipe::compiled_source(harness),
    )
    .expect("lib");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"generated-state-frame\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[workspace]\n",
    )
    .expect("manifest");
    fs::write(
        directory.join("build.rs"),
        "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
    )
    .expect("build script");
    let evidence = execute_kani_obligation(&KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: harness.into(),
        crate_directory: &directory,
        target_directory: &PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("state-frame-kani"),
        home_directory: None,
    })
    .unwrap_or_else(|refusal| panic!("the run must start: {refusal}"));
    let test_name = std::thread::current()
        .name()
        .unwrap_or("frame-control")
        .replace("::", "_");
    let receipts = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("state-frame-evidence")
        .join(test_name);
    fs::create_dir_all(&receipts).expect("frame receipt directory");
    let attempt = fs::read_dir(&receipts)
        .expect("frame receipt attempts")
        .map(|entry| entry.expect("read frame receipt attempt"))
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".evidence.json")
        })
        .count();
    let prefix = format!("{attempt:03}");
    fs::write(
        receipts.join(format!("{prefix}.evidence.json")),
        serde_json::to_vec_pretty(&evidence).expect("serialize real frame evidence"),
    )
    .expect("retain real frame evidence");
    fs::copy(
        directory.join("src/lib.rs"),
        receipts.join(format!("{prefix}.rs")),
    )
    .expect("retain complete compiled frame source");
    fs::write(
        receipts.join(format!("{prefix}.generated.rs")),
        &harness.rust.contents,
    )
    .expect("retain generated frame source");
    fs::write(
        receipts.join(format!("{prefix}.record.json")),
        &harness.record.contents,
    )
    .expect("retain frame identity record");
    fs::copy(
        directory.join("Cargo.toml"),
        receipts.join(format!("{prefix}.Cargo.toml")),
    )
    .expect("retain frame crate manifest");
    let _ = fs::remove_dir_all(directory);
    evidence
}

/// The counterexample of a falsified proof, which must name `reason`.
pub(crate) fn falsified(outcome: KaniRunOutcome, reason: &str) -> String {
    let KaniRunOutcome::Falsified { counterexample } = outcome else {
        panic!("expected a falsified proof for `{reason}`, got {outcome:?}");
    };
    assert!(
        counterexample.contains(reason),
        "the counterexample must name `{reason}`:\n{counterexample}"
    );
    counterexample
}

/// The `(balance, audit)` values Kani's concrete playback assigns the harness's two symbolic
/// `i64` fields, in the order the harness declares them.
pub(crate) fn playback_state(counterexample: &str) -> (i64, i64) {
    let values = counterexample
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("vec![") && !line.contains("concrete_vals"))
        .map(|line| {
            let bytes = line
                .trim_start_matches("vec![")
                .trim_end_matches("],")
                .split(',')
                .map(|byte| byte.trim().parse::<u8>().expect("a playback byte"))
                .collect::<Vec<_>>();
            i64::from_le_bytes(bytes.try_into().expect("eight bytes per i64"))
        })
        .collect::<Vec<_>>();
    let [balance, audit] = values[..] else {
        panic!("two symbolic fields in the playback, found {values:?}");
    };
    (balance, audit)
}

/// The operation contract verifies for a healthy subject and is falsified, for the postcondition
/// and no other reason, when the subject is mutated to debit.
#[trace("FR-015-AC-30", "FR-015-AC-80", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_proves_the_state_postcondition_and_a_mutated_subject_falsifies_it() {
    let twin = Twin::new();
    assert_eq!(
        prove(
            &generated_from_twin_with_ceilings(
                &twin,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                SUBJECT_PATH,
                SMALL_FRAME_CEILINGS
            )
            .postcondition
        ),
        KaniRunOutcome::Verified
    );
    falsified(
        prove(
            &generated_from_twin_with_ceilings(
                &twin,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                "crate::subject::deposit_debiting",
                SMALL_FRAME_CEILINGS,
            )
            .postcondition,
        ),
        "postcondition `post.balance >= pre.balance` failed",
    );
}

/// The FSL-emitted selected view has a two-level inherited field and a narrowed redefinition;
/// the linked Rust operation verifies both rule roles, while one seeded defect falsifies each.
#[trace(
    "FR-015-AC-30",
    "FR-015-AC-31",
    "FR-015-AC-39",
    "FR-015-AC-80",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_inherited_postcondition_and_frame_check_linked_functions() {
    let twin = Twin::new().with_two_level_inherited_fields();
    let healthy = generated_from_twin(
        &twin,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        "crate::subject::Account::deposit_narrow_range",
    );
    assert_eq!(prove(&healthy.postcondition), KaniRunOutcome::Verified);
    assert_eq!(prove(&healthy.frame), KaniRunOutcome::Verified);

    let wrong_post = generated_from_twin(
        &twin,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        "crate::subject::deposit_debiting",
    );
    falsified(
        prove(&wrong_post.postcondition),
        "postcondition `post.balance >= pre.balance` failed",
    );

    let wrong_frame = generated_from_twin(
        &twin,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        "crate::subject::deposit_touching_audit",
    );
    falsified(
        prove(&wrong_frame.frame),
        "changed `audit`, which its frame does not modify",
    );
}

/// A violation whose valuation the cover must share is still a counterexample. Both state fields
/// are bounded to the single value 0, so the one valuation the harness can draw is the failing
/// one and the non-vacuity cover takes it too, whatever model the solver picks; a harness whose
/// cover preceded its assertion would print only the cover's playback here and classify as a
/// failure with no counterexample (IR-451).
#[trace("FR-015-AC-7", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_a_violation_at_the_only_valuation_is_a_counterexample_not_the_covers_playback()
{
    let single = Twin::with_field_ranges((0, 0), (0, 0));
    let counterexample = falsified(
        prove(
            &generated_from_twin(
                &single,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                "crate::subject::deposit_debiting",
            )
            .postcondition,
        ),
        "postcondition `post.balance >= pre.balance` failed",
    );
    assert_eq!(playback_state(&counterexample), (0, 0));
    let counterexample = falsified(
        prove(
            &generated_from_twin(
                &single,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                "crate::subject::deposit_touching_audit",
            )
            .frame,
        ),
        "changed `audit`, which its frame does not modify",
    );
    assert_eq!(playback_state(&counterexample), (0, 0));
}

/// An effect the frame allows verifies, an effect it forbids is falsified naming the forbidden
/// field, and regenerating the frame from a package whose `modifies` is mutated to grant nothing
/// turns the allowed proof red.
#[trace("FR-015-AC-31", "FR-015-AC-80", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_proves_allowed_and_forbidden_frame_effects_and_a_mutated_frame_falsifies() {
    let twin = Twin::new();
    // ALLOWED: only `balance` changes, and the frame grants it.
    assert_eq!(
        prove(
            &generated_from_twin_with_ceilings(
                &twin,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                SUBJECT_PATH,
                SMALL_FRAME_CEILINGS
            )
            .frame
        ),
        KaniRunOutcome::Verified
    );
    // FORBIDDEN: `audit` changes too.
    falsified(
        prove(
            &generated_from_twin_with_ceilings(
                &twin,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                "crate::subject::deposit_touching_audit",
                SMALL_FRAME_CEILINGS,
            )
            .frame,
        ),
        "changed `audit`, which its frame does not modify",
    );
    // MUTATION CONTROL: the same allowed subject against a frame that grants nothing.
    let emptied = Twin::build(&[], &CLAUSES, 0);
    falsified(
        prove(
            &generated_from_twin_with_ceilings(
                &emptied,
                "BalanceNeverDrops",
                &STATE_FIELDS,
                SUBJECT_PATH,
                SMALL_FRAME_CEILINGS,
            )
            .frame,
        ),
        "changed `balance`, which its frame does not modify",
    );
}

/// Component recipe controls use a labelled hand-built playback; no backend evidence is claimed.
#[trace("FR-017-AC-70")]
#[test]
fn tc_035_shared_capture_recipe_preserves_bounds_native_runs_and_producer_refusals() {
    use capture_recipe::{forbidden_pair, permitted_pair, NativeFrameCaptureError as E};
    let harness = capture_recipe::forbidden_harness(SMALL_FRAME_CEILINGS).unwrap();
    let transcript = playback_text(&harness.identity, FORBIDDEN_CHECK, &[5, 0]);
    let limits = filament_contract_codegen::WitnessDecodeLimits {
        bytes: transcript.len(),
        values: 2,
    };
    let (forbidden, pre, post) = forbidden_pair(&harness.identity, &transcript, limits).unwrap();
    assert_eq!((pre, post), ((5, 0), (6, 1)));
    let (permitted, permitted_pre, permitted_post) =
        permitted_pair(&harness.identity, &transcript, limits).unwrap();
    assert_eq!((permitted_pre, permitted_post), ((5, 0), (6, 0)));
    let expected = capture_recipe::compiled_source(&harness);
    assert!(expected.contains(&harness.rust.contents));
    assert!(expected.contains(capture_recipe::subject_source()));
    assert_eq!(harness.identity.ceilings, SMALL_FRAME_CEILINGS);
    assert_eq!(
        harness.identity.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4)
    );
    assert!(
        matches!(forbidden.replay().unwrap().result(), ReplayResult::Witness(arm)
        if arm.settlement() == WitnessSettlement::ReproducedWithEvaluatedWitness)
    );
    assert!(
        matches!(permitted.replay().unwrap().result(), ReplayResult::Witness(arm)
        if matches!(arm.disagreement(), Some(DisagreementCause::Verdicts { .. })))
    );
    let too_small = filament_contract_codegen::WitnessDecodeLimits {
        bytes: transcript.len() - 1,
        ..limits
    };
    let Err(E::Playback(refusal)) = forbidden_pair(&harness.identity, &transcript, too_small)
    else {
        panic!("one-short bytes must retain the original parser refusal")
    };
    assert_eq!(refusal.source_id, harness.identity.harness_symbol.as_str());
    assert!(refusal
        .context
        .starts_with(harness.identity.module_symbol.as_str()));
    assert_eq!(
        refusal.code,
        filament_contract_codegen::PlaybackRefusalCode::BytesLimit
    );
    let too_few = filament_contract_codegen::WitnessDecodeLimits {
        values: 1,
        ..limits
    };
    assert!(matches!(
        forbidden_pair(&harness.identity, &transcript, too_few),
        Err(E::Playback(_))
    ));
    let wrong_draws = playback_text(&harness.identity, FORBIDDEN_CHECK, &[5]);
    assert!(matches!(
        capture_recipe::playback_state(
            &harness.identity,
            &wrong_draws,
            filament_contract_codegen::WitnessDecodeLimits {
                bytes: wrong_draws.len(),
                values: 2
            }
        ),
        Err(E::DrawShape)
    ));
    let mut wrong_harness = harness.identity.clone();
    wrong_harness.state_fields.reverse();
    assert!(matches!(
        forbidden_pair(&wrong_harness, &transcript, limits),
        Err(E::Producer(_))
    ));
}

/// The forbidden frame counterexample Kani finds on the ungranted `audit` field is
/// executed natively, then replayed through
/// `FrameReplay::new` and `replay` from its harness's identity and the bounded parse of its
/// complete retained playback text:
/// no obligation identity and no transcript are supplied, the decoded pre state is tied to the
/// invocation of the native run, and FSL reproduces the violation on the written field.
#[trace(
    "FR-015-AC-32",
    "FR-024-AC-30",
    "FR-024-AC-32",
    "FR-024-AC-34",
    "FR-017-AC-70",
    "TC-025",
    "TC-035"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_035_real_kani_frame_counterexample_replays_through_qsl() {
    let forbidden = capture_recipe::forbidden_harness(SMALL_FRAME_CEILINGS)
        .expect("the model-complete frame generates");
    let counterexample = falsified(
        prove(&forbidden),
        "changed `audit`, which its frame does not modify",
    );
    let (pair, pre, post) = capture_recipe::forbidden_pair(
        &forbidden.identity,
        &counterexample,
        native_twin::frame_decode_limits(),
    )
    .expect("the original playback produces the native pair");
    assert_ne!(
        post.1, pre.1,
        "the native run reproduces the forbidden write"
    );
    let result = pair.replay().expect("the replay settles");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("a witness-sourced replay settles on the witness arm");
    };
    assert_eq!(
        arm.settlement(),
        WitnessSettlement::ReproducedWithEvaluatedWitness
    );
    assert_eq!(arm.category(), Category::Violation);
    let Some(FrameChange::FieldWrite { object, field, .. }) =
        result.found().map(|found| &found.change)
    else {
        panic!("the replay found a field write: {:?}", result.found());
    };
    assert_eq!((object.as_str(), field.as_str()), ("account", "audit"));
}

/// The allowed effect proves, and its run replays as a frame the invocation respects. A verified
/// harness yields no playback, so the run carries a hand-built one at the pre state `(5, 0)`; the
/// forbidden counterexample is replayed from its real playback by
/// `tc_035_real_kani_frame_counterexample_replays_through_qsl`.
#[trace("FR-015-AC-32", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_the_allowed_frame_effect_replays_as_a_respected_frame() {
    let twin = Twin::new();
    let allowed = generated_from_twin_with_ceilings(
        &twin,
        "BalanceNeverDrops",
        &STATE_FIELDS,
        SUBJECT_PATH,
        SMALL_FRAME_CEILINGS,
    );
    assert_eq!(prove(&allowed.frame), KaniRunOutcome::Verified);
    let mut account = subject::Account {
        balance: 5,
        audit: 0,
    };
    subject::deposit(&mut account);
    let invocation = twin.invocation("account", (5, 0), (account.balance, account.audit));
    let harness = allowed.frame.identity;
    let run = run_of(&harness, [5, 0]);
    let result = twin
        .replay(&invocation, "account", "balance", &run)
        .expect("the replay settles");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("a witness-sourced replay settles on the witness arm");
    };
    assert_eq!(arm.settlement(), WitnessSettlement::Inconclusive);
    assert!(matches!(
        arm.disagreement(),
        Some(DisagreementCause::Verdicts { proved, replayed })
            if *proved == Verdict::from_category(Category::Violation)
                && *replayed == Verdict::from_category(Category::Success)
    ));
    assert!(result.found().is_none());
}

#[trace(
    "TC-025",
    "FR-015-AC-38",
    "FR-015-AC-39",
    "FR-015-AC-40",
    "FR-015-AC-46",
    "FR-015-AC-49"
)]
#[test]
fn fsl_state_invariant_is_a_separate_v2_assertion_obligation() {
    let (package, clause) = Twin::with_balance_invariant().emitted_package("BalanceNonnegative");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("FSL invariant oracle");
    assert_eq!(oracle.descriptor.inputs.len(), 1);
    assert_eq!(oracle.descriptor.inputs[0].name, "current_balance");
    assert_eq!(
        (
            oracle.descriptor.inputs[0].lower,
            oracle.descriptor.inputs[0].upper
        ),
        (0, 1000)
    );
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    let [record] = outcome.records() else {
        panic!("one selected invariant");
    };
    assert_eq!(record.kind, Some(ObligationKind::Invariant));
    assert!(
        matches!(record.disposition, ObligationDisposition::Supported { .. }),
        "{record:?}"
    );
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the invariant is admitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one invariant harness");
    };
    assert_eq!(harness.identity.kind, ObligationKind::Invariant);
    assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
    assert_eq!(harness.rust.contents.matches("assert!(").count(), 1);
    assert!(harness
        .rust
        .contents
        .contains("assert!(matches!(&outcome, Ok(rt::Outcome::Completed(true)))"));
    assert!(
        harness.rust.contents.find("assert!(").unwrap()
            < harness.rust.contents.find("kani::cover!(").unwrap()
    );
    assert!(harness.rust.contents.contains("current_balance >= 0"));
    assert!(harness.rust.contents.contains("current_balance <= 1000"));
    assert!(!harness.rust.contents.contains(REQUEST_SUBJECT));
    assert!(harness.rust.contents.contains(&oracle.source));
    assert!(harness
        .rust
        .contents
        .contains("let cover_reached: bool = invariant_domain_0;"));
    assert!(harness
        .rust
        .contents
        .contains("kani::cover!(cover_reached,"));
    let syntax = syn::parse_file(&harness.rust.contents).expect("valid generated invariant source");
    let proof = syntax
        .items
        .iter()
        .find_map(|item| match item {
            syn::Item::Mod(module) if module.ident == harness.identity.module_symbol.as_str() => {
                module
                    .content
                    .as_ref()?
                    .1
                    .iter()
                    .find_map(|item| match item {
                        syn::Item::Fn(function)
                            if function.sig.ident == harness.identity.harness_symbol.as_str() =>
                        {
                            Some(function)
                        }
                        _ => None,
                    })
            }
            _ => None,
        })
        .expect("the selected invariant proof function");
    let Some(syn::Stmt::Macro(last)) = proof.block.stmts.last() else {
        panic!("the invariant's last statement must be its domain cover");
    };
    assert_eq!(last.mac.path.segments.last().unwrap().ident, "cover");
}

/// Each field read by an object invariant is a separate bounded state-field draw.
#[trace("FR-015-AC-39", "TC-025")]
#[test]
fn fsl_invariant_draws_each_selected_model_field_it_reads() {
    let twin = Twin::with_distinct_invariant_field_ranges("self.balance <= self.audit");
    let (package, clause) = twin.emitted_package("BalanceNonnegative");
    let oracle = generate_v2_clause_oracle(&package, &clause).expect("two-field FSL oracle");
    assert_eq!(oracle.descriptor.inputs.len(), 2);
    assert_eq!(
        oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| (input.name.as_str(), input.lower, input.upper))
            .collect::<Vec<_>>(),
        [("current_audit", 7, 12), ("current_balance", -5, 10)]
    );
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("two-field invariant admitted");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("one two-field invariant harness");
    };
    assert!(harness.identity.arguments.is_empty());
    assert_eq!(
        harness
            .identity
            .state_fields
            .iter()
            .map(|field| (field.field_name.as_str(), field.identifier.as_str()))
            .collect::<Vec<_>>(),
        [("audit", "current_audit"), ("balance", "current_balance")]
    );
    assert!(harness.rust.contents.contains("current_balance >= -5"));
    assert!(harness.rust.contents.contains("current_balance <= 10"));
    assert!(harness.rust.contents.contains("current_audit >= 7"));
    assert!(harness.rust.contents.contains("current_audit <= 12"));
    assert!(harness.rust.contents.contains(&oracle.source));
}

/// A selected field with no finite domain cannot become a symbolic invariant argument.
#[trace("FR-015-AC-39", "FR-015-AC-181", "TC-025")]
#[test]
fn fsl_invariant_unbounded_field_refuses_without_harness() {
    let (package, clause) =
        Twin::with_unbounded_balance_invariant().emitted_package("BalanceNonnegative");
    let outcome = negotiate(&[ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }]);
    let [record] = outcome.records() else {
        panic!("one selected invariant record");
    };
    assert_eq!(record.kind, Some(ObligationKind::Invariant));
    assert!(matches!(
        &record.disposition,
        ObligationDisposition::RequiresBound { unbounded_type } if package.resolved_graph().nodes.iter().any(|node|
            &node.node_id == unbounded_type && &*node.node_tag == "scalar_type" && &*node.semantic_form == "integer")
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("a well-formed unbounded item is accounted individually");
    };
    assert!(v2_clause_harnesses.is_empty());
}

/// The invariant uses the current native selection and preserves deterministic sealed artifacts.
#[trace(
    "TC-025",
    "FR-015-AC-40",
    "FR-015-AC-47",
    "FR-015-AC-49",
    "FR-015-AC-125"
)]
#[test]
fn fsl_native_invariant_preserves_oracle_selection_and_deterministic_identity() {
    let (package, clause) = Twin::with_balance_invariant().emitted_package("BalanceNonnegative");
    let oracle = generate_v2_clause_native_oracle(&package, &clause).unwrap();
    let items = [ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }];
    let generate = |unwind: u32| {
        let outcome = negotiate_kani_native_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
            },
        )
        .unwrap();
        let KaniObligationOutcome::Emitted {
            mut v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("native invariant is emitted");
        };
        assert_eq!(
            v2_clause_harnesses.len(),
            1,
            "native invariant is supported"
        );
        v2_clause_harnesses.remove(0)
    };
    let first = generate(3);
    let repeated = generate(3);
    assert_eq!(first.rust.contents, repeated.rust.contents);
    assert_eq!(first.record.contents, repeated.record.contents);
    assert_ne!(first.record.contents, generate(4).record.contents);
    assert!(first.rust.contents.contains(&oracle.source));
    assert_eq!(
        first.identity.native_integer_selection,
        oracle.native_integer_selection
    );
    assert_eq!(
        first.identity.integer_representation,
        filament_contract_codegen::ScalarIntegerRepresentation::Native
    );
    assert_eq!(
        first.identity.proof_execution_state,
        ProofExecutionState::NotRun
    );
    assert!(first.identity.arguments.is_empty());
    assert_eq!(first.identity.state_fields[0].minimum, 0);
    assert_eq!(first.identity.state_fields[0].maximum, 1000);
    assert!(first
        .rust
        .contents
        .contains("nx::NativeInteger::new(i128::from(current_balance))"));
    assert!(!first.rust.contents.contains(REQUEST_SUBJECT));
}

/// Arithmetic invariants remain refused until their independent arithmetic probes are lowered.
#[trace("TC-025", "FR-015-AC-41", "FR-015-AC-49")]
#[test]
fn fsl_invariant_arithmetic_is_refused_without_unchecked_harness() {
    let (package, clause) = Twin::with_balance_invariant_condition("self.balance + 1 >= 0")
        .emitted_package("BalanceNonnegative");
    generate_v2_clause_oracle(&package, &clause).expect("the clause oracle supports arithmetic");
    let items = [ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    }];
    let outcome = negotiate(&items);
    assert!(matches!(&outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseConditionNotRendered { node_id }
        } if node_id == &clause));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("one unsupported invariant item is accounted");
    };
    assert!(v2_clause_harnesses.is_empty());
}

/// Admitted operators outside the V2 grammar are named before oracle or collection lowering,
/// while an admitted FSL precondition in the same request still emits its harness.
#[trace("FR-015-AC-42", "TC-025")]
#[test]
fn v2_unsupported_clause_operator_names_exact_identity_without_suppressing_sibling() {
    let division = Shape {
        variant: 2201,
        scope: 2201,
        condition: Condition::Division,
        ..Shape::HEALTHY
    };
    let modulo = Shape {
        variant: 2202,
        scope: 2202,
        condition: Condition::Modulo,
        ..Shape::HEALTHY
    };
    let text_equality = Shape {
        variant: 2203,
        scope: 2203,
        condition: Condition::TextEquality,
        ..Shape::HEALTHY
    };
    let limits = CheckedPackageReadLimits {
        bytes: 8 << 20,
        ..CheckedPackageReadLimits::bounded()
    };
    let (package, resolver) =
        package_of(&[&division, &modulo, &text_equality]).admit_with_resolved(limits);
    let refused_clauses = [
        ids(&division).resolved(&resolver).clause,
        ids(&modulo).resolved(&resolver).clause,
        ids(&text_equality).resolved(&resolver).clause,
    ];
    let (supported_package, supported_clause) =
        Twin::with_bounded_other_precondition().emitted_package("OtherBelowLimit");
    let outcome = negotiate(&[
        ObligationItem::V2Clause {
            package: &package,
            clause: &refused_clauses[0],
            claim: &crate::common::v2_claim::claim_for(&package, &refused_clauses[0]),
            link: None,
            dependencies: None,
        },
        ObligationItem::V2Clause {
            package: &package,
            clause: &refused_clauses[1],
            claim: &crate::common::v2_claim::claim_for(&package, &refused_clauses[1]),
            link: None,
            dependencies: None,
        },
        ObligationItem::V2Clause {
            package: &package,
            clause: &refused_clauses[2],
            claim: &crate::common::v2_claim::claim_for(&package, &refused_clauses[2]),
            link: None,
            dependencies: None,
        },
        ObligationItem::V2Clause {
            package: &supported_package,
            clause: &supported_clause,
            claim: &crate::common::v2_claim::claim_for(&supported_package, &supported_clause),
            link: None,
            dependencies: None,
        },
    ]);
    let [division_record, modulo_record, text_record, admitted] = outcome.records() else {
        panic!("every selected clause has a record");
    };
    for (record, node_id, operation_identity) in [
        (
            division_record,
            &refused_clauses[0],
            "filament.op.integer.div",
        ),
        (
            modulo_record,
            &refused_clauses[1],
            "filament.op.integer.mod",
        ),
        (text_record, &refused_clauses[2], "filament.op.text.eq"),
    ] {
        assert_eq!(
            record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseOperatorNotSupported {
                    node_id: node_id.clone(),
                    operator_node_id: None,
                    operation_identity: operation_identity.to_owned(),
                }
            }
        );
    }
    assert!(matches!(
        &admitted.disposition,
        ObligationDisposition::Supported { .. }
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the valid sibling emits a harness");
    };
    let [harness] = v2_clause_harnesses.as_slice() else {
        panic!("only the valid sibling emits a harness");
    };
    assert_eq!(harness.identity.clause, supported_clause);
}

/// Compile the emitted oracle bytes against the locked runtime and compare real evaluations
/// with independent native predicates at admitted boundaries, including a false invariant.
#[trace("TC-025", "FR-015-AC-40", "FR-015-AC-49", "FR-015-AC-125")]
#[test]
fn fsl_invariant_emitted_oracles_execute_healthy_mutant_and_two_field_conditions() {
    let mut source = String::new();
    for (index, condition) in [
        "self.balance >= 0",
        "self.balance > 0",
        "self.balance <= self.audit",
        "true",
        "false",
    ]
    .into_iter()
    .enumerate()
    {
        let (package, clause) =
            Twin::with_balance_invariant_condition(condition).emitted_package("BalanceNonnegative");
        for native in [false, true] {
            let request = KaniObligationRequest {
                ceilings: crate::common::proof_ceilings::proof_ceilings(),
                items: &[ObligationItem::V2Clause {
                    package: &package,
                    clause: &clause,
                    claim: &crate::common::v2_claim::claim_for(&package, &clause),
                    link: None,
                    dependencies: None,
                }],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            };
            let outcome = if native {
                negotiate_kani_native_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
            } else {
                negotiate_kani_obligations(
                    crate::generation_context::generation_context!(),
                    &request,
                )
            }
            .unwrap();
            let KaniObligationOutcome::Emitted {
                v2_clause_harnesses,
                ..
            } = outcome
            else {
                panic!("an invariant request is emitted");
            };
            let [harness] = v2_clause_harnesses.as_slice() else {
                panic!("the bounded invariant must have one harness");
            };
            let carrier = if native {
                "nx::NativeInteger::new(i128::from(value))"
            } else {
                "rt::Integer::from(value)"
            };
            let arguments = if index == 2 {
                "&audit_value, &balance_value, "
            } else {
                "&balance_value, "
            };
            let expected = match index {
                0 => "balance >= 0",
                1 => "balance > 0",
                2 => "balance <= audit",
                3 => "true",
                4 => "false",
                _ => unreachable!(),
            };
            let evaluation = if index >= 3 {
                format!("assert_eq!(oracle_clause(), {expected});")
            } else {
                let completed = if native {
                    "Ok(actual)"
                } else {
                    "Ok(rt::Outcome::Completed(actual))"
                };
                format!("let outcome = oracle_clause({arguments}&mut meter); assert!(matches!(outcome, {completed} if actual == ({expected})), \"actual generated invariant oracle disagrees: {{outcome:?}}\");")
            };
            source.push_str(&format!(r#"
mod case_{index}_{native} {{
{artifact}
pub fn check() {{
    let convert = |value: i64| {carrier};
    for balance in [0i64, 500, 1000] {{
        for audit in [0i64, 500, 1000] {{
            let balance_value = convert(balance);
            let audit_value = convert(audit);
            let _ = &audit_value;
            let mut meter = rt::Meter::new(rt::ScalarLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000, work_units: 1000, result_units: 1000 }});
            {evaluation}
        }}
    }}
}}
}}
"#, artifact = harness.rust.contents));
        }
    }
    source.push_str("fn main() { case_0_false::check(); case_0_true::check(); case_1_false::check(); case_1_true::check(); case_2_false::check(); case_2_true::check(); case_3_false::check(); case_3_true::check(); case_4_false::check(); case_4_true::check(); }\n");
    let directory = super::scratch_crate::TemporaryDirectory::new("ir948-invariant-native-oracles");
    fs::write(directory.path.join("src/main.rs"), source).unwrap();
    super::scratch_crate::write_manifest(
        &directory.path,
        &format!(
            "[package]\nname = \"generated-v2-invariant-oracles\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
        ),
    );
    super::scratch_crate::resolve_seeded_lock(&directory.path);
    eprintln!("invariant oracle scratch metadata resolved offline; all Git sources verified against repository Cargo.lock");
    // Cargo resolves and links the actual owner libraries from this seeded lock. The enclosing
    // test invocation holds the host build lock; reacquiring it here would deadlock.
    let evaluated = std::process::Command::new(env!("CARGO"))
        .args(["run", "--locked", "--offline", "-j2", "--quiet"])
        .env("CARGO_BUILD_JOBS", "2")
        .env("CARGO_TARGET_DIR", directory.path.join("target"))
        .env("RUSTFLAGS", "--check-cfg=cfg(kani)")
        .current_dir(&directory.path)
        .output()
        .expect("compile and execute actual emitted invariant oracles with locked owner libraries");
    assert!(
        evaluated.status.success(),
        "actual invariant oracle compilation or evaluation failed: {}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
}

/// A clause that reads no state has one empty valuation and must still assert its Boolean body.
#[trace(
    "TC-025",
    "FR-015-AC-38",
    "FR-015-AC-39",
    "FR-015-AC-40",
    "FR-015-AC-46",
    "FR-015-AC-49"
)]
#[test]
fn fsl_constant_invariants_need_no_symbolic_input_or_subject() {
    for condition in ["true", "false", "0 <= 1", "0 > 1"] {
        let (package, clause) =
            Twin::with_balance_invariant_condition(condition).emitted_package("BalanceNonnegative");
        let oracle = generate_v2_clause_oracle(&package, &clause).expect("constant clause oracle");
        assert!(oracle.descriptor.inputs.is_empty());
        let outcome = negotiate(&[ObligationItem::V2Clause {
            package: &package,
            clause: &clause,
            claim: &crate::common::v2_claim::claim_for(&package, &clause),
            link: None,
            dependencies: None,
        }]);
        let KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } = outcome
        else {
            panic!("constant invariant item is accounted");
        };
        let [harness] = v2_clause_harnesses.as_slice() else {
            panic!("constant invariant {condition} must have one harness");
        };
        assert!(harness.identity.arguments.is_empty());
        assert_eq!(harness.identity.kind, ObligationKind::Invariant);
        assert!(harness.rust.contents.contains(&oracle.source));
        assert!(!harness.rust.contents.contains("kani::any"));
        assert!(!harness.rust.contents.contains(REQUEST_SUBJECT));
        assert_eq!(harness.rust.contents.matches("assert!(").count(), 1);
        assert_eq!(harness.rust.contents.matches("kani::cover!(").count(), 1);
        if oracle.descriptor.operation_identities.is_empty() {
            assert!(harness
                .rust
                .contents
                .contains("let outcome = oracle_clause();"));
            assert!(harness.rust.contents.contains("assert!(outcome,"));
            assert!(!harness.rust.contents.contains("let mut meter"));
        } else {
            assert!(harness
                .rust
                .contents
                .contains("assert!(matches!(&outcome, Ok(rt::Outcome::Completed(true)))"));
        }
        // A harness that forgets a meter reads its cover condition first and ends with the cover.
        let cover = if oracle.descriptor.operation_identities.is_empty() {
            "kani::cover!(matches!(invariant_domain, ()),"
        } else {
            "let cover_reached: bool = matches!(invariant_domain, ());"
        };
        assert!(harness.rust.contents.contains(cover), "{condition}");
    }
}

/// Source of the generated scalar helper whose doc line names `operation`.
fn generated_helper_name(source: &str, operation: &str) -> String {
    let at = source
        .find(&format!("/// `{operation}`.\npub fn "))
        .expect("the generated oracle holds the helper");
    let tail = &source[at..];
    let name = &tail[tail.find("pub fn ").unwrap() + "pub fn ".len()..];
    name[..name.find('(').unwrap()].to_owned()
}

/// The Boolean `=` and `!=` helpers the generator renders on the native path, compiled and run
/// against the typed route they replace: value, outcome kind, every captured charge event and
/// every counter, over the four Boolean pairs, unlimited and at every bound up to the spend of
/// each of the ten limit kinds, and every limit kind a run does not spend is zero. The same
/// crate drives the generated native clause oracle into its payload-free out-of-domain stop.
#[trace("TC-025", "FR-015-AC-145", "FR-015-AC-146", "FR-015-AC-150")]
#[test]
fn generated_native_boolean_equality_matches_the_typed_route() {
    let mut source = String::from("#![allow(dead_code)]\nuse filament_exact as rt;\nuse filament_semantic_value::declaration as sv;\n");
    let mut cases = String::new();
    for (index, (condition, operation, operator)) in [
        (
            "result = (amount < 1000 implies amount + 1 <= 1000)",
            "filament.op.boolean.eq",
            "Equal",
        ),
        (
            "result != (amount < 1000 implies amount + 1 <= 1000)",
            "filament.op.boolean.ne",
            "NotEqual",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (package, clause) = Twin::with_bounded_amount_implication_condition(condition)
            .emitted_package("BalanceNeverDrops");
        let native = generate_v2_clause_native_oracle(&package, &clause).expect("native eligible");
        let helper = generated_helper_name(&native.source, operation);
        source.push_str(&format!(
            "mod generated_{index} {{\n{}\npub fn classify_out_of_domain() -> Result<bool, ClauseStop> {{\n    measured(rt::Outcome::<bool>::Refused(rt::Refusal::IntegerOutOfDomain {{ target: Box::new(rt::IntegerInterval::new(rt::Integer::from(0i64), rt::Integer::from(1000i64)).expect(\"interval\")) }}))\n}}\n}}\n",
            native.source
        ));
        cases.push_str(&format!(
            "    check(sv::EqualityOperator::{operator}, &|l, r, m| generated_{index}::{helper}(l, r, m).expect(\"oracle\"));\n    stop_kind(generated_{index}::oracle_clause);\n    println!(\"CLASSIFY {{:?}}\", generated_{index}::classify_out_of_domain());\n"
        ));
    }
    source.push_str(r#"
const KINDS: [rt::LimitKind; 10] = [
    rt::LimitKind::IntegerBits, rt::LimitKind::DecimalDigits, rt::LimitKind::ScaleExpansion,
    rt::LimitKind::TextInputBytes, rt::LimitKind::TextScalars, rt::LimitKind::NormalizedScalars,
    rt::LimitKind::UnitEdges, rt::LimitKind::ValueOccurrences, rt::LimitKind::WorkUnits,
    rt::LimitKind::ResultUnits,
];
fn limits() -> rt::ScalarLimits {
    rt::ScalarLimits {
        integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX,
        unit_edges: u64::MAX, value_occurrences: u64::MAX, work_units: u64::MAX,
        result_units: u64::MAX, projection_bytes: u64::MAX,
    }
}
fn tighten(mut l: rt::ScalarLimits, kind: rt::LimitKind, bound: u64) -> rt::ScalarLimits {
    match kind {
        rt::LimitKind::IntegerBits => l.integer_bits = bound,
        rt::LimitKind::DecimalDigits => l.decimal_digits = bound,
        rt::LimitKind::ScaleExpansion => l.scale_expansion = bound,
        rt::LimitKind::TextInputBytes => l.text_input_bytes = bound,
        rt::LimitKind::TextScalars => l.text_scalars = bound,
        rt::LimitKind::NormalizedScalars => l.normalized_scalars = bound,
        rt::LimitKind::UnitEdges => l.unit_edges = bound,
        rt::LimitKind::ValueOccurrences => l.value_occurrences = bound,
        rt::LimitKind::WorkUnits => l.work_units = bound,
        rt::LimitKind::ResultUnits => l.result_units = bound,
        _ => unreachable!(),
    }
    l
}
type Run = (rt::Outcome<bool>, Vec<rt::ChargeEvent>, Vec<u64>);
fn run(l: rt::ScalarLimits, f: &dyn Fn(&mut rt::Meter) -> rt::Outcome<bool>) -> Run {
    let mut meter = rt::Meter::new(l);
    meter.enable_charge_capture(64, 256);
    let outcome = f(&mut meter);
    let counters = KINDS.iter().map(|k| meter.consumed(*k)).collect();
    let events = match meter.disable_charge_capture() {
        Some(Ok(capture)) => capture.events().to_vec(),
        _ => panic!("charge capture missing or truncated"),
    };
    (outcome, events, counters)
}
fn typed(op: sv::EqualityOperator, l: bool, r: bool, m: &mut rt::Meter) -> rt::Outcome<bool> {
    let env = sv::TypeEnvironment::default();
    let Ok(checked) = env.check_equality(
        op,
        sv::EqualityOperand::typed(rt::ValueType::Boolean),
        sv::EqualityOperand::typed(rt::ValueType::Boolean),
        &filament_semantic_value::enumeration::EnumMemberIndex::default(),
    ) else { panic!("well typed") };
    checked.evaluate(&env, &rt::Value::Boolean(l), &rt::Value::Boolean(r), m)
}
fn check(op: sv::EqualityOperator, generated: &dyn Fn(bool, bool, &mut rt::Meter) -> rt::Outcome<bool>) {
    for left in [false, true] {
        for right in [false, true] {
            let (outcome, events, counters) = run(limits(), &|m| typed(op, left, right, m));
            let expected = (left == right) == matches!(op, sv::EqualityOperator::Equal);
            assert_eq!(outcome, rt::Outcome::Completed(expected), "{op:?} {left} {right}");
            assert_eq!(events.len(), 4);
            assert_eq!(
                run(limits(), &|m| generated(left, right, m)),
                (outcome, events, counters.clone()),
                "{op:?} {left} {right} unlimited"
            );
            for (kind, spend) in KINDS.iter().zip(&counters) {
                if !matches!(kind, rt::LimitKind::ValueOccurrences | rt::LimitKind::WorkUnits | rt::LimitKind::ResultUnits) {
                    assert_eq!(*spend, 0, "{kind:?} is not spent by Boolean equality");
                }
                for bound in 0..=*spend {
                    let tight = tighten(limits(), *kind, bound);
                    assert_eq!(
                        run(tight, &|m| generated(left, right, m)),
                        run(tight, &|m| typed(op, left, right, m)),
                        "{op:?} {left} {right} {kind:?} {bound}"
                    );
                }
            }
        }
    }
}
fn stop_kind<S: core::fmt::Debug + PartialEq>(
    oracle: fn(&rt::NativeInteger, bool, &mut rt::Meter) -> Result<bool, S>,
) {
    for amount in [-5i128, 0, 999, 1000, i128::from(i64::MAX)] {
        let mut meter = rt::Meter::new(limits());
        let stop = oracle(&rt::NativeInteger::new(amount), true, &mut meter);
        println!("STOP {amount} {stop:?}");
    }
}
fn main() {
"#);
    source.push_str(&cases);
    source.push_str("}\n");
    let directory = super::scratch_crate::TemporaryDirectory::new("ir1022-native-boolean-equality");
    fs::write(directory.path.join("src/main.rs"), source).unwrap();
    super::scratch_crate::write_manifest(
        &directory.path,
        &format!(
            "[package]\nname = \"generated-native-boolean-equality\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
            super::scratch_crate::runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
        ),
    );
    super::scratch_crate::resolve_seeded_lock(&directory.path);
    let evaluated = std::process::Command::new(env!("CARGO"))
        .args(["run", "--locked", "--offline", "-j2", "--quiet"])
        .env("CARGO_BUILD_JOBS", "2")
        .env("CARGO_TARGET_DIR", directory.path.join("target"))
        .env("RUSTFLAGS", "--check-cfg=cfg(kani)")
        .current_dir(&directory.path)
        .output()
        .expect("compile and run the generated Boolean equality helpers");
    assert!(
        evaluated.status.success(),
        "generated Boolean equality disagrees with the typed route: {}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    let stops = String::from_utf8_lossy(&evaluated.stdout);
    assert!(
        stops.contains("CLASSIFY Err(IntegerOutOfDomain)")
            && stops.contains("STOP -5 Err(Oracle)")
            && stops.contains("STOP 999 Ok("),
        "the generated stop classifier keeps an out-of-domain refusal as its payload-free kind: {stops}"
    );
    eprintln!("{stops}");
}

mod invariant_preservation {
    use super::*;
    use filament_contract_codegen::{
        kani::{
            generate::outcome::InvariantOperationLinkReason,
            run::user_source::{
                execute_kani_invariant_proof, prepare_kani_invariant_playback,
                KaniInvariantProofRequest, KaniInvariantReplayError, KaniPreservationInputValue,
            },
        },
        CheckedInvariantInputs, CheckedInvariantOperationLink, CheckedRuleHarness,
        CheckedRuleInputs, CheckedRuleKind, KaniInconclusiveReason, OwnedRuleFunctionLink,
        SelectedCheckedRule, TypedValueView, WitnessDecodeLimits,
    };

    struct Fixture {
        user: super::super::scratch_crate::TemporaryDirectory,
        package: CheckedPackageV2,
        claim: filament_contract_codegen::V2ClauseObligationClaim,
        links: [(CheckedNodeId, OwnedRuleFunctionLink); 2],
    }

    impl Fixture {
        fn new(transfer_precondition: &str, transfer_body: &str) -> Self {
            Self::from_twin(
                Twin::with_preservation_contract(transfer_precondition),
                transfer_body,
            )
        }

        fn with_constraint(
            transfer_precondition: &str,
            transfer_body: &str,
            constraint: &str,
        ) -> Self {
            Self::from_twin(
                Twin::with_preservation_contract(transfer_precondition)
                    .with_preservation_constraint(constraint),
                transfer_body,
            )
        }

        fn from_twin(twin: Twin, transfer_body: &str) -> Self {
            static NEXT_FIXTURE: std::sync::atomic::AtomicUsize =
                std::sync::atomic::AtomicUsize::new(0);
            let prefix = format!(
                "ir1676-preservation-{}",
                NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let user = super::super::scratch_crate::TemporaryDirectory::new(&prefix);
            fs::write(
                user.path.join("Cargo.toml"),
                "[package]\nname = 'bank'\nversion = '0.0.0'\nedition = '2021'\n",
            )
            .unwrap();
            fs::write(
                user.path.join("src/lib.rs"),
                format!(
                    "pub struct Account {{ pub balance: i64 }}
                 impl Account {{
                     pub fn deposit(&mut self) {{}}
                     pub fn transfer(&mut self, amount: i64) -> Result<i64, u8> {{ {transfer_body} }}
                 }}"
                ),
            )
            .unwrap();
            let (package, invariant) = twin.emitted_package("NonNegative");
            let claim = crate::common::v2_claim::claim_for(&package, &invariant);
            let links = ["DepositContract", "TransferContract"].map(|clause| {
                let link = Self::link(&user.path, &twin, clause);
                let frame = Self::frame(&package, &link);
                (frame, link)
            });
            Self {
                user,
                package,
                claim,
                links,
            }
        }

        fn link(path: &std::path::Path, twin: &Twin, clause: &str) -> OwnedRuleFunctionLink {
            let populations = twin
                .population_names()
                .into_iter()
                .map(|name| format!("population Bank::{name} to \"{name}\";"))
                .collect::<Vec<_>>()
                .join("\n");
            capture_recipe::bound_link::link_for(
                twin,
                clause,
                &format!(
                    r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {{
    type Bank::Account to "Account" {{ balance to "balance" means Int[-10, 10]; }};
    {populations}
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
    operation Bank::Account::transfer to "Account::transfer" receiver "self" (amount to "amount" means Int[-10, 10]) result means Int[-10, 10];;
}}
"#
                ),
                path,
            )
        }

        fn frame(package: &CheckedPackageV2, link: &OwnedRuleFunctionLink) -> CheckedNodeId {
            let selected = link
                .bound
                .bindings
                .iter()
                .find_map(|(_, binding)| match binding {
                    fsl_semantics::check::CheckedBinding::Frame(frame) => frame.frame_nodes(),
                    _ => None,
                })
                .expect("contract link has an operation frame");
            package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    package
                        .structural_key(&node.node_id)
                        .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
                        .is_some_and(|key| key == selected.frame())
                })
                .expect("emitted package has the same frame")
                .node_id
                .clone()
        }

        fn generate(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
        ) -> KaniObligationOutcome {
            self.generate_selected(links, None)
        }

        fn generate_with_constraint(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
        ) -> KaniObligationOutcome {
            self.generate_selected(links, Some(self.state_constraint()))
        }

        fn state_constraint(&self) -> (CheckedNodeId, CheckedOccurrence) {
            let node = self
                .package
                .resolved_graph()
                .nodes
                .iter()
                .find_map(|entry| {
                    let CheckedTerm::Application { operation, .. } =
                        self.package.term(&entry.node_id)?
                    else {
                        return None;
                    };
                    (operation.state_clause_kind().ok().flatten()
                        == Some(filament_contract_model::StateClauseKind::Constraint))
                    .then(|| entry.node_id.clone())
                })
                .expect("fixture has a state constraint");
            let occurrence = self
                .package
                .source_map()
                .iter()
                .find(|source| source.node_id == node)
                .map(|source| CheckedOccurrence {
                    role: source.role.clone(),
                    ordinal: source.ordinal,
                })
                .expect("constraint occurrence has a source map");
            (node, occurrence)
        }

        fn generate_selected(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
            constraint: Option<(CheckedNodeId, CheckedOccurrence)>,
        ) -> KaniObligationOutcome {
            self.generate_with_views_and_constraint(links, &[], constraint)
        }

        fn generate_with_views(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
            typed_values: &[TypedValueView],
        ) -> KaniObligationOutcome {
            self.generate_with_views_and_constraint(links, typed_values, None)
        }

        fn generate_with_views_and_constraint(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
            typed_values: &[TypedValueView],
            constraint: Option<(CheckedNodeId, CheckedOccurrence)>,
        ) -> KaniObligationOutcome {
            let operations = links
                .iter()
                .map(|(frame, link)| CheckedInvariantOperationLink {
                    operation: frame,
                    link: link.as_link(),
                })
                .collect::<Vec<_>>();
            let rule = SelectedCheckedRule {
                package: &self.package,
                occurrence: &self.claim.record.occurrence,
                name: "NonNegative",
                kind: CheckedRuleKind::Invariant,
                typed_values,
            };
            let constraint = constraint.as_ref().map(|(node, occurrence)| {
                filament_contract_codegen::kani::generate::checked_rule::CheckedStateConstraint {
                    node,
                    occurrence,
                }
            });
            negotiate_kani_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                        KANI_TIMEOUT,
                    ),
                    items: &[rule.with_inputs(CheckedRuleInputs::Invariant(
                        CheckedInvariantInputs {
                            claim: &self.claim,
                            operations: &operations,
                            constraint,
                            dependencies: None,
                        },
                    ))],
                    unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
                },
            )
            .expect("preservation negotiation completes")
        }

        fn generate_selected_constraints(
            &self,
            links: &[&(CheckedNodeId, OwnedRuleFunctionLink)],
            constraints: &[(CheckedNodeId, CheckedOccurrence)],
        ) -> KaniObligationOutcome {
            let operations = links
                .iter()
                .map(|(frame, link)| CheckedInvariantOperationLink {
                    operation: frame,
                    link: link.as_link(),
                })
                .collect::<Vec<_>>();
            let rule = SelectedCheckedRule {
                package: &self.package,
                occurrence: &self.claim.record.occurrence,
                name: "NonNegative",
                kind: CheckedRuleKind::Invariant,
                typed_values: &[],
            };
            let items = constraints
                .iter()
                .map(|(node, occurrence)| {
                    rule.with_inputs(CheckedRuleInputs::Invariant(CheckedInvariantInputs {
                        claim: &self.claim,
                        operations: &operations,
                        constraint: Some(
                            filament_contract_codegen::kani::generate::checked_rule::CheckedStateConstraint {
                                node,
                                occurrence,
                            },
                        ),
                        dependencies: None,
                    }))
                })
                .collect::<Vec<_>>();
            negotiate_kani_obligations(
                crate::generation_context::generation_context!(),
                &KaniObligationRequest {
                    ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                        KANI_TIMEOUT,
                    ),
                    items: &items,
                    unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
                },
            )
            .expect("multiple selected preservation constraints negotiate")
        }

        fn run(
            &self,
            generated: &KaniObligationOutcome,
        ) -> filament_contract_codegen::kani::run::user_source::KaniInvariantProofEvidence {
            execute_kani_invariant_proof(&KaniInvariantProofRequest {
                generated,
                item_index: 0,
                manifest_path: &self.user.path.join("Cargo.toml"),
                installation: &KaniInstallation::discover().expect("installed Kani"),
                cancel: &filament_exact::Cancel::new(),
                home_directory: None,
            })
            .expect("the staged invariant proof runs")
        }
    }

    fn enum_preservation_fixture(
        condition: &str,
    ) -> (Fixture, Vec<TypedValueView>, [CheckedNodeId; 2]) {
        use filament_contract_codegen::{InvariantSide, TypedValueSlot, V2ClauseRead};

        let user = super::super::scratch_crate::TemporaryDirectory::new("ir1677-enum-preservation");
        fs::write(
            user.path.join("Cargo.toml"),
            "[package]\nname = 'bank'\nversion = '0.0.0'\nedition = '2021'\n",
        )
        .unwrap();
        fs::write(
            user.path.join("src/lib.rs"),
            r#"
pub enum Audit { Tripped = 22, Empty = 3 }
pub struct Account { pub balance: i64, pub audit: Audit }
impl Account {
    pub fn deposit(&mut self) {}
    pub fn transfer(&mut self, amount: Audit) -> Result<i64, u8> { self.audit = amount; Ok(0) }
}
"#,
        )
        .unwrap();
        let twin = Twin::with_enum_preservation_contract(condition);
        let (package, invariant) = twin.emitted_package("NonNegative");
        let mut claim = crate::common::v2_claim::claim_for(&package, &invariant);
        let links = ["DepositContract", "TransferContract"].map(|clause| {
            let link = capture_recipe::bound_link::link_for(
                &twin,
                clause,
                r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance" means Int[-10, 10]; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
    operation Bank::Account::transfer to "Account::transfer" receiver "self" (amount to "amount") result means Int[-10, 10];;
}
"#,
                &user.path,
            );
            (Fixture::frame(&package, &link), link)
        });
        let anchors = links.each_ref().map(|(_, link)| {
            let owner_anchor = link
                .bound
                .bindings
                .iter()
                .find_map(|(_, binding)| match binding {
                    fsl_semantics::check::CheckedBinding::Frame(frame) => {
                        frame.frame_nodes().map(|nodes| nodes.anchor())
                    }
                    _ => None,
                })
                .expect("the owner exported the bound operation anchor");
            package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    package
                        .structural_key(&node.node_id)
                        .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
                        .is_some_and(|key| key == owner_anchor)
                })
                .expect("the package contains the operation anchor")
                .node_id
                .clone()
        });
        assert_ne!(anchors[0], anchors[1]);
        let field_view = variant_audit_view(&package, &claim.record.occurrence);
        let TypedValueSlot::Field { declaration, name } = &field_view.selection.slot else {
            panic!("the fixture selects the audit field");
        };
        claim.record.state_reads = vec![V2ClauseRead {
            declaring_node_id: declaration.clone(),
            field_name: name.clone(),
            minimum: 0,
            maximum: 1,
            element: None,
        }];
        let mut views = Vec::new();
        for anchor in &anchors {
            for side in [InvariantSide::Pre, InvariantSide::Post] {
                let mut view = field_view.clone();
                view.selection.slot = TypedValueSlot::InvariantField {
                    operation: anchor.clone(),
                    declaration: declaration.clone(),
                    side,
                    name: name.clone(),
                };
                views.push(view);
            }
        }
        let mut parameter = field_view;
        parameter.selection.slot = TypedValueSlot::Parameter {
            operation: anchors[1].clone(),
            position: 0,
            name: "amount".to_owned(),
        };
        views.push(parameter);
        (
            Fixture {
                user,
                package,
                claim,
                links,
            },
            views,
            anchors,
        )
    }

    #[trace("FR-015-AC-189")]
    #[test]
    fn checked_invariant_preserves_direct_enum_fields_and_parameters() {
        use filament_contract_codegen::{InvariantSide, TypedValueSlot};

        let (fixture, views, anchors) = enum_preservation_fixture("self.audit = self.audit");
        let generate =
            |typed_values| fixture.generate_with_views(&fixture.links.each_ref(), typed_values);
        let generated = generate(&views);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!(
                "the audited invariant preserves each linked operation: {:?}",
                generated.records()
            );
        };
        assert_eq!(harnesses.len(), 2);
        for harness in harnesses {
            let source = &harness.rust.contents;
            let preservation = harness.identity.preservation_operation.as_ref().unwrap();
            let transfer = preservation.name == "transfer";
            let anchor = &anchors[usize::from(transfer)];
            assert!(harness.identity.typed_values.iter().all(|value| {
                match &value.selection.slot {
                    TypedValueSlot::InvariantField { operation, .. }
                    | TypedValueSlot::Parameter { operation, .. } => operation == anchor,
                    _ => false,
                }
            }));
            assert_eq!(
                harness.identity.typed_values.len(),
                if transfer { 3 } else { 2 }
            );
            assert_eq!(
                source.matches("kani::any()").count(),
                if transfer { 4 } else { 3 },
                "{source}"
            );
            assert!(source.contains("compare_admitted_enum_ranks"), "{source}");
            assert!(!source.contains("compare_native_enum"), "{source}");
            assert!(!source.contains("Meter :: new"), "{source}");
            assert!(source.contains("Audit :: Tripped => 1"), "{source}");
            let inputs = &harness.preservation_link().unwrap().inputs;
            assert!(inputs
                .iter()
                .filter_map(|input| input.enum_slot.as_ref())
                .all(|slot| match slot {
                    TypedValueSlot::InvariantField {
                        operation,
                        side: InvariantSide::Pre,
                        ..
                    }
                    | TypedValueSlot::Parameter { operation, .. } => operation == anchor,
                    _ => false,
                }));
            assert_eq!(
                inputs
                    .iter()
                    .filter(|input| input.enum_slot.is_some())
                    .count(),
                if transfer { 2 } else { 1 }
            );
        }
        let mut missing_post = views.clone();
        missing_post.remove(1);
        assert!(matches!(
            generate(&missing_post).records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::TypedValueView {
                    reason: filament_contract_codegen::TypedValueViewRefusal::MissingView,
                    ..
                }
            }
        ));
    }

    #[trace("FR-015-AC-189")]
    #[test]
    #[ignore = "kani lane: run through ix-build with installed Kani"]
    fn invariant_enum_mutation_preserves_the_selected_operation_and_replays_members() {
        use filament_contract_codegen::{
            kani::run::user_source::prepare_kani_invariant_playback_with_typed_values,
            TypedValueKind, TypedValueSlot,
        };
        let (fixture, views, anchors) =
            enum_preservation_fixture("self.audit = Bank::audit_range::Clear");
        let generated = fixture.generate_with_views(&fixture.links.each_ref(), &views);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!("the enum invariant lowers: {:?}", generated.records());
        };
        assert_eq!(harnesses.len(), 2);
        let evidence = fixture.run(&generated);
        let first_execution = &evidence.operations[0].proof.execution;
        assert!(
            matches!(&first_execution.outcome, KaniRunOutcome::Verified),
            "first operation proof did not verify: outcome={:?}, exit_code={:?}, diagnostics={:#?}",
            first_execution.outcome,
            first_execution.exit_code,
            first_execution.diagnostics
        );
        assert!(
            matches!(evidence.outcome, KaniRunOutcome::Falsified { .. }),
            "{evidence:?}"
        );
        assert_eq!(evidence.operation.as_ref().unwrap().name, "transfer");
        let selected = views
            .iter()
            .filter_map(|view| {
                let operation = match &view.selection.slot {
                    TypedValueSlot::InvariantField { operation, .. }
                    | TypedValueSlot::Parameter { operation, .. } => operation,
                    _ => return None,
                };
                let TypedValueKind::Enum(domain) = &view.kind else {
                    return None;
                };
                (operation == &anchors[1]).then(|| {
                    filament_codegen_core::core::typed_value::admit_typed_value(
                        &views,
                        &fixture.package,
                        &fixture.claim.record.occurrence,
                        &view.selection.slot,
                        &CheckedMemberType::Variant(domain.declaration.clone()),
                    )
                    .unwrap()
                    .identity()
                })
            })
            .collect::<Vec<_>>();
        let limits = WitnessDecodeLimits {
            bytes: 8192,
            values: 16,
        };
        let prepare = |selection| {
            prepare_kani_invariant_playback_with_typed_values(
                &generated,
                0,
                &fixture.claim.obligation,
                &evidence,
                limits,
                selection,
            )
        };
        assert!(matches!(
            prepare(&[]),
            Err(KaniInvariantReplayError::TypedValueIdentityMismatch)
        ));
        let prepared =
            prepare(&selected).expect("the falsifying enum operation can be replayed natively");
        assert_eq!(prepared.operation.name, "transfer");
        let [_, audit, amount] = prepared.inputs.as_slice() else {
            panic!("draw order: {:?}", prepared.inputs)
        };
        assert_eq!(audit.name, "audit");
        assert!(audit.receiver);
        assert!(
            matches!(&audit.value, KaniPreservationInputValue::Enum { member, rust_variant, .. }
            if member == "Clear" && rust_variant == "Empty")
        );
        assert_eq!(amount.name, "amount");
        assert!(!amount.receiver);
        assert!(
            matches!(&amount.value, KaniPreservationInputValue::Enum { member, rust_variant, .. }
            if member == "Flagged" && rust_variant == "Tripped")
        );
    }

    #[trace("FR-015-AC-176")]
    #[test]
    fn missing_operation_refuses_the_retained_invariant() {
        let fixture = Fixture::new("self.balance >= 0", "Ok(amount)");
        let generated = fixture.generate(&[&fixture.links[0]]);
        assert!(generated.checked_rule_harness(0).is_none());
        assert!(
            matches!(
                &generated.records()[0].disposition,
                ObligationDisposition::Unsupported { reason: UnsupportedObligation::InvariantOperationLink {
                    operation, reason: InvariantOperationLinkReason::Missing, ..
                } } if operation == "transfer"
            ),
            "{:?}",
            generated.records()[0].disposition
        );
    }

    #[trace("FR-015-AC-176")]
    #[test]
    fn foreign_operation_refuses_the_retained_invariant() {
        let fixture = Fixture::new("self.balance >= 0", "Ok(amount)");
        let twin = Twin::with_preservation_contract("self.balance >= 0")
            .with_source_identity("test:foreign-invariant-operations");
        let (package, _) = twin.emitted_package("NonNegative");
        let foreign_link = Fixture::link(&fixture.user.path, &twin, "TransferContract");
        let foreign = (Fixture::frame(&package, &foreign_link), foreign_link);
        let generated = fixture.generate(&[&fixture.links[0], &foreign]);
        assert!(generated.checked_rule_harness(0).is_none());
        assert!(
            matches!(
                &generated.records()[0].disposition,
                ObligationDisposition::Unsupported { reason: UnsupportedObligation::InvariantOperationLink {
                    operation, reason: InvariantOperationLinkReason::Foreign, ..
                } } if operation == "transfer"
            ),
            "{:?}",
            generated.records()[0].disposition
        );
    }

    #[trace("FR-015-AC-179")]
    #[test]
    #[ignore = "kani lane: run through ix-build with installed Kani"]
    fn only_the_second_operation_breaks_the_invariant_on_err() {
        let fixture = Fixture::new(
            "self.balance >= 0 and amount > 0",
            "if amount > 0 { self.balance = -1; Err(1) } else { Ok(amount) }",
        );
        // The request order is deliberately reversed. The result follows the checked census.
        let generated = fixture.generate(&[&fixture.links[1], &fixture.links[0]]);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!(
                "invariant did not lower: {:?}",
                generated.records()[0].disposition
            );
        };
        assert_eq!(harnesses.len(), 2);
        assert_ne!(
            harnesses[0].identity.module_symbol,
            harnesses[1].identity.module_symbol
        );
        assert!(harnesses
            .iter()
            .all(|harness| harness.obligation == fixture.claim.obligation));
        let evidence = fixture.run(&generated);
        assert_eq!(evidence.operations[0].operation.name, "deposit");
        assert_eq!(
            evidence.operations[0].proof.execution.outcome,
            KaniRunOutcome::Verified
        );
        assert_eq!(evidence.operation.as_ref().unwrap().name, "transfer");
        assert!(
            matches!(evidence.outcome, KaniRunOutcome::Falsified { ref counterexample }
            if counterexample.contains("invariant") && counterexample.contains("transfer")),
            "{evidence:?}"
        );
        let limits = WitnessDecodeLimits {
            bytes: 8192,
            values: 16,
        };
        let replay = |index| {
            prepare_kani_invariant_playback(
                &generated,
                index,
                &fixture.claim.obligation,
                &evidence,
                limits,
            )
        };
        assert!(matches!(
            replay(1),
            Err(KaniInvariantReplayError::ItemMismatch)
        ));
        let prepared = replay(0).expect("exact operation prepared for owner playback");
        assert_eq!(prepared.operation.name, "transfer");
        assert_eq!(prepared.link.resolved.error_type.as_deref(), Some("u8"));
        assert_eq!(
            prepared.link.resolved.function.return_type.as_deref(),
            Some("i64")
        );
        assert_eq!(prepared.inputs.len(), 2);
        assert_eq!(prepared.inputs[0].name, "balance");
        assert!(matches!(
            prepared.inputs[0].value,
            KaniPreservationInputValue::Integer(0..=5)
        ));
        assert_eq!(prepared.inputs[1].name, "amount");
        assert!(matches!(
            prepared.inputs[1].value,
            KaniPreservationInputValue::Integer(1..=10)
        ));
        let different_obligation =
            ObligationIdentity::new(fixture.claim.obligation.node().clone(), None, 99);
        assert!(matches!(
            prepare_kani_invariant_playback(
                &generated,
                0,
                &different_obligation,
                &evidence,
                limits
            ),
            Err(KaniInvariantReplayError::ItemMismatch),
        ));
    }

    #[trace("FR-196-AC-8")]
    #[test]
    fn selected_constraint_is_in_preservation_identity_and_precedes_cover_and_call() {
        let fixture = Fixture::with_constraint(
            "self.balance >= 0 and amount > 0",
            "if amount > 0 { self.balance -= 1; Ok(amount) } else { Ok(amount) }",
            "self.balance + 1 >= 1",
        );
        let generated = fixture.generate_with_constraint(&[&fixture.links[0], &fixture.links[1]]);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!(
                "selected constraint should preserve the invariant: {:?}",
                generated.records()[0].disposition
            );
        };
        let transfer = harnesses
            .iter()
            .find(|harness| {
                harness
                    .identity
                    .preservation_operation
                    .as_ref()
                    .is_some_and(|op| op.name == "transfer")
            })
            .expect("transfer harness");
        let constraint = transfer
            .identity
            .preservation_constraint
            .as_ref()
            .expect("selected constraint is part of preservation identity");
        assert_ne!(constraint.node, fixture.claim.record.occurrence.node_id);
        assert!(transfer
            .rust
            .contents
            .contains(&constraint.undefined_assertion));
        assert!(transfer.rust.contents.contains("linked_state.balance"));
        assert!(transfer
            .rust
            .contents
            .contains("preservation_other_state.balance"));
        assert!(transfer.rust.contents.contains(
            "kani::assume(((i128::from(preservation_other_state.balance) + 1_i128) >= 1_i128))"
        ));
        assert_eq!(
            transfer
                .rust
                .contents
                .matches(&constraint.undefined_assertion)
                .count(),
            2,
            "definedness is asserted for both receiver and arbitrary other object"
        );
        assert!(
            !transfer
                .rust
                .contents
                .contains("transfer(&mut preservation_other_state"),
            "the arbitrary population object is constrained but never receives the operation"
        );
        let preservation = transfer
            .preservation_link()
            .expect("owner playback retains the draw roles");
        assert!(preservation.inputs.iter().any(|input| {
            input.object
                == Some(
                    filament_contract_codegen::kani::identity::InvariantPreservationObject::Other,
                )
        }));
        assert!(preservation.inputs.iter().any(|input| {
            input.object
                == Some(
                    filament_contract_codegen::kani::identity::InvariantPreservationObject::Receiver,
                )
        }));
        assert!(matches!(
            &generated.records()[0].subject,
            filament_contract_codegen::kani::generate::outcome::ObligationSubject::CheckedNode { source_map, .. }
                if source_map.iter().any(|source| source.node_id == constraint.node
                    && source.role == constraint.occurrence.role
                    && source.ordinal == constraint.occurrence.ordinal)
        ));
        let first_undefined = transfer
            .rust
            .contents
            .find(&constraint.undefined_assertion)
            .expect("undefined check occurs");
        let last_undefined = transfer
            .rust
            .contents
            .rfind(&constraint.undefined_assertion)
            .expect("peer undefined check occurs");
        let completion_assume = transfer.rust.contents[first_undefined..]
            .find("kani::assume(")
            .map(|position| position + first_undefined)
            .expect("undefined candidates are pruned before the operation");
        let completion_end = transfer.rust.contents[completion_assume..]
            .find(");")
            .map(|position| completion_assume + position + 2)
            .expect("completion assumption is terminated");
        let completion_statement = &transfer.rust.contents[completion_assume..completion_end];
        let cover = transfer
            .rust
            .contents
            .find("kani::cover!")
            .expect("reachability cover remains");
        let call = transfer
            .rust
            .contents
            .find("transfer(")
            .expect("operation call remains");
        let receiver_constraint = transfer
            .rust
            .contents
            .find("kani::assume(((i128::from(linked_state.balance) + 1_i128) >= 1_i128))")
            .expect("receiver constraint is assumed only after its definedness check");
        let peer_constraint = transfer
            .rust
            .contents
            .find(
                "kani::assume(((i128::from(preservation_other_state.balance) + 1_i128) >= 1_i128))",
            )
            .expect("peer constraint is assumed only after its definedness check");
        assert!(completion_statement.contains("&&") && completion_statement.contains("||"));
        assert!(
            first_undefined < last_undefined
                && last_undefined < completion_assume
                && last_undefined < receiver_constraint
                && last_undefined < peer_constraint
                && receiver_constraint < cover
                && peer_constraint < cover
                && cover < call
        );
    }

    #[trace("FR-196-AC-8")]
    #[test]
    fn selected_constraint_without_a_population_draws_only_the_receiver() {
        let fixture = Fixture::from_twin(
            Twin::with_preservation_contract("self.balance >= 0")
                .with_preservation_constraint("self.balance >= 1")
                .without_populations(),
            "Ok(amount)",
        );
        let links = [&fixture.links[0], &fixture.links[1]];
        let generated = fixture.generate_with_constraint(&links);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!("the selected constraint should be supported");
        };
        assert!(harnesses
            .iter()
            .all(|harness| { !harness.rust.contents.contains("preservation_other_state") }));
    }

    #[trace("FR-196-AC-8")]
    #[test]
    fn selected_constraint_bounded_census_checks_catalog_only_below_two() {
        use filament_contract_codegen::kani::identity::InvariantPreservationObject;

        for (maximum, with_archives) in [(1, false), (1, true), (2, true)] {
            let twin = Twin::with_preservation_contract("self.balance >= 0")
                .with_preservation_constraint("self.balance >= 1")
                .with_account_population_bound(maximum);
            let twin = if with_archives {
                twin.with_archive_population()
            } else {
                twin
            };
            let fixture = Fixture::from_twin(twin, "Ok(amount)");
            let (node, occurrence) = fixture.state_constraint();
            let census = fixture
                .package
                .checked_term_data()
                .expect("checked term data")
                .clause_population_domains
                .iter()
                .find(|row| row.clause == node && row.occurrence == occurrence)
                .expect("selected constraint census");
            let [accounts] = census.domains.as_slice() else {
                panic!("only accounts can contribute to the constraint census");
            };
            assert_eq!(accounts.population.as_ref(), "ix://test/bank/accounts");
            assert_eq!(
                accounts.maximum.as_deref(),
                Some(maximum.to_string().as_str())
            );

            let generated = fixture.generate_selected(
                &[&fixture.links[0], &fixture.links[1]],
                Some((node.clone(), occurrence)),
            );
            if maximum == 1 && with_archives {
                assert!(generated.checked_rule_harness(0).is_none());
                assert!(
                    matches!(
                        &generated.records()[0].disposition,
                        ObligationDisposition::Unsupported {
                            reason: UnsupportedObligation::InvariantConstraintPopulation {
                                operation,
                                node_id,
                                population,
                            },
                        } if operation == "deposit" && node_id == &node
                            && population == "ix://test/bank/archives"
                    ),
                    "{:?}",
                    generated.records()[0].disposition
                );
            } else {
                let Some(CheckedRuleHarness::Invariant(harnesses)) =
                    generated.checked_rule_harness(0)
                else {
                    panic!(
                        "bounded census should lower: {:?}",
                        generated.records()[0].disposition
                    );
                };
                assert_eq!(harnesses.len(), 2);
                for harness in harnesses {
                    let peer_draws = harness
                        .preservation_link()
                        .expect("owner playback retains the symbolic draws")
                        .inputs
                        .iter()
                        .filter(|input| input.object == Some(InvariantPreservationObject::Other))
                        .count();
                    assert_eq!(peer_draws, usize::from(maximum == 2));
                }
            }
        }
    }

    #[trace("FR-196-AC-8")]
    #[test]
    #[ignore = "kani lane: run through ix-build with installed Kani"]
    fn selected_constraint_is_assumed_for_an_other_population_object() {
        let fixture = Fixture::from_twin(
            Twin::with_preservation_contract("self.balance <= 0 and amount > 0")
                .with_preservation_constraint("self.balance + 9223372036854775807 >= 0"),
            "Ok(amount)",
        );
        let links = [&fixture.links[0], &fixture.links[1]];
        let generated = fixture.generate_with_constraint(&links);
        let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
        else {
            panic!(
                "selected constraint should produce a population-aware harness: {:?}",
                generated.records()[0].disposition
            );
        };
        let transfer = harnesses
            .iter()
            .find(|harness| {
                harness
                    .identity
                    .preservation_operation
                    .as_ref()
                    .is_some_and(|operation| operation.name == "transfer")
            })
            .expect("transfer harness");
        assert!(transfer
            .rust
            .contents
            .contains("preservation_other_state.balance"));
        let evidence = fixture.run(&generated);
        assert_eq!(evidence.outcome, KaniRunOutcome::Verified, "{evidence:?}");
        assert_eq!(evidence.operations.len(), 2);
    }

    #[trace("FR-196-AC-8")]
    #[test]
    fn repeated_constraint_node_keeps_the_selected_occurrence_identity() {
        let twin = Twin::with_preservation_contract("self.balance >= 0")
            .with_preservation_constraint("self.balance >= 1")
            .with_named_preservation_constraint("PreservationDomainAgain", "self.balance >= 1");
        let fixture = Fixture::from_twin(
            twin,
            "if amount > 0 { self.balance -= 1; Ok(amount) } else { Ok(amount) }",
        );
        let constraint_node = fixture
            .package
            .resolved_graph()
            .nodes
            .iter()
            .find_map(|entry| {
                let CheckedTerm::Application { operation, .. } =
                    fixture.package.term(&entry.node_id)?
                else {
                    return None;
                };
                (operation.state_clause_kind().ok().flatten()
                    == Some(filament_contract_model::StateClauseKind::Constraint))
                .then(|| entry.node_id.clone())
            })
            .expect("the repeated state constraint is admitted");
        let occurrences = fixture
            .package
            .source_map()
            .iter()
            .filter(|entry| entry.node_id == constraint_node)
            .map(|entry| CheckedOccurrence {
                role: entry.role.clone(),
                ordinal: entry.ordinal,
            })
            .collect::<Vec<_>>();
        assert!(
            occurrences.len() >= 2,
            "the clause node has two source occurrences"
        );
        assert_ne!(occurrences[0], occurrences[1]);

        let links = [&fixture.links[0], &fixture.links[1]];
        let unselected = fixture.generate(&links);
        let Some(CheckedRuleHarness::Invariant(unselected_harnesses)) =
            unselected.checked_rule_harness(0)
        else {
            panic!("an unselected package constraint does not change generation");
        };
        assert!(unselected_harnesses
            .iter()
            .all(|harness| harness.identity.preservation_constraint.is_none()));
        assert!(unselected_harnesses
            .iter()
            .all(|harness| !harness.rust.contents.contains("preservation_other_state")));

        let first = fixture.generate_selected(
            &links,
            Some((constraint_node.clone(), occurrences[0].clone())),
        );
        let second = fixture.generate_selected(
            &links,
            Some((constraint_node.clone(), occurrences[1].clone())),
        );
        let preservation_identity = |generated: &KaniObligationOutcome| {
            let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(0)
            else {
                panic!("selected constraint should produce preservation harnesses");
            };
            harnesses
                .iter()
                .find(|harness| {
                    harness
                        .identity
                        .preservation_operation
                        .as_ref()
                        .is_some_and(|operation| operation.name == "transfer")
                })
                .and_then(|harness| harness.identity.preservation_constraint.as_ref())
                .expect("selected constraint participates in the item identity")
                .occurrence
                .clone()
        };
        assert_eq!(preservation_identity(&first), occurrences[0]);
        assert_eq!(preservation_identity(&second), occurrences[1]);

        let selected_pair = fixture.generate_selected_constraints(
            &links,
            &[
                (constraint_node.clone(), occurrences[0].clone()),
                (constraint_node.clone(), occurrences[1].clone()),
            ],
        );
        let Some(CheckedRuleHarness::Invariant(first_harnesses)) =
            selected_pair.checked_rule_harness(0)
        else {
            panic!("first distinct selection should be emitted");
        };
        let Some(CheckedRuleHarness::Invariant(second_harnesses)) =
            selected_pair.checked_rule_harness(1)
        else {
            panic!("second distinct selection should be emitted");
        };
        assert!(matches!(
            selected_pair.records()[0].disposition,
            ObligationDisposition::SupportedInvariant { .. }
        ));
        assert!(matches!(
            selected_pair.records()[1].disposition,
            ObligationDisposition::SupportedInvariant { .. }
        ));
        let symbol_pair = |harnesses: &[filament_contract_codegen::kani::identity::KaniV2ClauseObligationHarness]| {
            let transfer = harnesses
                .iter()
                .find(|harness| {
                    harness
                        .identity
                        .preservation_operation
                        .as_ref()
                        .is_some_and(|op| op.name == "transfer")
                })
                .expect("transfer preservation harness");
            (
                transfer.identity.module_symbol.clone(),
                transfer.identity.harness_symbol.clone(),
            )
        };
        assert_ne!(symbol_pair(first_harnesses), symbol_pair(second_harnesses));

        let mut wrong_role = occurrences[0].clone();
        wrong_role.role = filament_contract_model::CheckedOccurrenceRole::Declaration;
        let wrong_role =
            fixture.generate_selected(&links, Some((constraint_node.clone(), wrong_role)));
        assert!(matches!(
            &wrong_role.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::InvariantConstraintSelection {
                    reason: filament_contract_codegen::kani::generate::outcome::InvariantConstraintSelectionReason::WrongRole,
                    ..
                }
            }
        ));

        let mut missing = occurrences[0].clone();
        missing.ordinal = missing.ordinal.saturating_add(100);
        let refused = fixture.generate_selected(&links, Some((constraint_node, missing)));
        assert!(matches!(
            &refused.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::InvariantConstraintSelection {
                    reason: filament_contract_codegen::kani::generate::outcome::InvariantConstraintSelectionReason::MissingOccurrence,
                    ..
                }
            }
        ));
    }

    #[trace("FR-196-AC-8")]
    #[test]
    #[ignore = "kani lane: run through ix-build with installed Kani"]
    fn constraint_controls_preservation_and_vacuity() {
        let body = "if amount > 0 { self.balance -= 1; Ok(amount) } else { Ok(amount) }";

        let constrained = Fixture::with_constraint("amount > 0", body, "self.balance >= 1");
        let constrained_links = [&constrained.links[0], &constrained.links[1]];
        let selected = constrained.generate_with_constraint(&constrained_links);
        assert_eq!(constrained.run(&selected).outcome, KaniRunOutcome::Verified);

        let unconstrained = Fixture::new("amount > 0", body);
        let unconstrained_links = [&unconstrained.links[0], &unconstrained.links[1]];
        let unselected = unconstrained.generate(&unconstrained_links);
        assert!(matches!(
            unconstrained.run(&unselected).outcome,
            KaniRunOutcome::Falsified { .. }
        ));

        let empty = Fixture::with_constraint("amount > 0", "Ok(amount)", "self.balance > 10");
        let empty_links = [&empty.links[0], &empty.links[1]];
        let empty_generated = empty.generate_with_constraint(&empty_links);
        assert_eq!(
            empty.run(&empty_generated).outcome,
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof
            }
        );
    }

    #[trace("FR-015-AC-179")]
    #[test]
    #[ignore = "kani lane: run through ix-build with installed Kani"]
    fn an_operation_without_admitted_state_makes_the_item_vacuous() {
        let fixture = Fixture::new("self.balance > 5", "Ok(amount)");
        let generated = fixture.generate(&[&fixture.links[0], &fixture.links[1]]);
        let evidence = fixture.run(&generated);
        assert_eq!(evidence.operations.len(), 2);
        assert_eq!(
            evidence.operations[0].proof.execution.outcome,
            KaniRunOutcome::Verified
        );
        assert_eq!(evidence.operation.unwrap().name, "transfer");
        assert_eq!(
            evidence.outcome,
            KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::VacuousProof,
            }
        );
    }
}
