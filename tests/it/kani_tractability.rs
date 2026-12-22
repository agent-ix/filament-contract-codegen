//! FR-056 (IR-1526): refuse a V2 clause whose operation at its width is a measured
//! not-Kani-tractable row. Host tests only (no Kani launch): the decider seam, the data-loaded
//! table, the refusal through public CG generation, and the corpus scoring.

use std::{
    fs,
    path::{Path, PathBuf},
};

use filament_contract_codegen::{
    ClauseFeatures, Decision, GENERATOR_VERSION, GenerationOptions, InputBound,
    IntegerDivisionProfile, IntegerRoute, KERNEL_VERSION, KaniObligationError,
    KaniObligationOutcome, KaniObligationRequest, NotTractable, ObligationDisposition,
    ObligationItem, OperationWidth, TractabilityDecider, TractabilityLoadError, TractabilityRow,
    TractabilityTable, UnsupportedObligation, WallSeconds, interval_bits,
    negotiate_kani_obligations, negotiate_kani_obligations_with_options,
};
use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use ix_trace_rs::trace;
use serde::Deserialize;
use serde_json::{Value, json};

use super::kani_obligations_state_frame::native_twin::Twin;
use super::kani_probes::{IR1526_NATIVE_WIDTHS, NativeOp, native_probe_clause};
use crate::scratch_crate::TemporaryDirectory;

const MUL: &str = "filament.op.integer.mul";
const ADD: &str = "filament.op.integer.add";

fn test_owner_pair() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20),
    )
}

fn derive_v2_clause_operation_widths(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
) -> Result<Vec<(String, Option<u32>)>, impl std::fmt::Debug> {
    let (bounds, storage) = test_owner_pair();
    filament_contract_codegen::derive_v2_clause_operation_widths(package, clause, &bounds, &storage)
}

fn generate_v2_clause_native_oracle(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
) -> Result<filament_contract_codegen::V2ClauseOracle, impl std::fmt::Debug> {
    let (bounds, storage) = test_owner_pair();
    filament_contract_codegen::generate_v2_clause_native_oracle(package, clause, &bounds, &storage)
}

fn op_width(operation_id: &str, bits: u32) -> OperationWidth {
    OperationWidth {
        operation_id: operation_id.to_owned(),
        bits: Some(bits),
        divisor_constant: None,
        division_profile: None,
    }
}

fn unknown_width(operation_id: &str) -> OperationWidth {
    OperationWidth {
        operation_id: operation_id.to_owned(),
        bits: None,
        divisor_constant: None,
        division_profile: None,
    }
}

fn op_division(
    operation_id: &str,
    bits: u32,
    divisor_constant: bool,
    profile: IntegerDivisionProfile,
) -> OperationWidth {
    OperationWidth {
        operation_id: operation_id.to_owned(),
        bits: Some(bits),
        divisor_constant: Some(divisor_constant),
        division_profile: Some(profile),
    }
}

fn features(operations: Vec<OperationWidth>) -> ClauseFeatures {
    features_on(IntegerRoute::General, operations)
}

fn features_on(route: IntegerRoute, operations: Vec<OperationWidth>) -> ClauseFeatures {
    ClauseFeatures::new(route, operations, Vec::new(), None)
}

/// A row as table-file JSON, current at CG's own generator and kernel versions.
fn row_json(ids: &[&str], max_operand_bits: u32, verdict: &str) -> Value {
    json!({
        "operation_ids": ids,
        "route": "general",
        "max_operand_bits": max_operand_bits,
        "collection_bound": null,
        "verdict": verdict,
        "wall_seconds": 600,
        "peak_bytes": 17_179_869_184_u64,
        "kani_version": "0.68.0",
        "cbmc_version": "6.11.0",
        "solver_version": "cadical-2.0",
        "generator_version": GENERATOR_VERSION,
        "kernel_version": KERNEL_VERSION,
    })
}

fn write_table(directory: &TemporaryDirectory, name: &str, rows: &[Value]) -> PathBuf {
    let path = directory.path.join(name);
    fs::write(&path, serde_json::to_vec(rows).unwrap()).unwrap();
    path
}

fn table_of(rows: &[Value]) -> TractabilityTable {
    TractabilityTable::from_rows(
        rows.iter()
            .map(|row| serde_json::from_value(row.clone()).unwrap())
            .collect(),
    )
}

fn options(path: &Path) -> GenerationOptions {
    GenerationOptions {
        tractability_table: Some(path.to_owned()),
    }
}

/// A precondition over `other` (`Int[0, other_upper]`) and `offset` (`Int[0, offset_upper]`).
fn package(
    other_upper: i64,
    offset_upper: i64,
    condition: &str,
) -> (CheckedPackageV2, CheckedNodeId) {
    Twin::with_two_parameter_precondition((0, other_upper), (0, offset_upper), condition)
        .emitted_package("TwoParameters")
}

fn negotiate_with(
    items: &[ObligationItem<'_>],
    options: &GenerationOptions,
) -> Result<KaniObligationOutcome, KaniObligationError> {
    negotiate_kani_obligations_with_options(
        crate::generation_context::generation_context!(),
        &request(items),
        options,
        IntegerRoute::General,
    )
}

fn request<'a>(items: &'a [ObligationItem<'a>]) -> KaniObligationRequest<'a> {
    KaniObligationRequest {
        ceilings: crate::common::proof_ceilings::proof_ceilings(),
        items,
        unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
    }
}

fn item<'a>(
    package: &'a CheckedPackageV2,
    clause: &'a CheckedNodeId,
    claim: &'a filament_contract_codegen::V2ClauseObligationClaim,
) -> ObligationItem<'a> {
    ObligationItem::V2Clause {
        package,
        clause,
        claim,
        link: None,
        dependencies: None,
    }
}

fn disposition(outcome: &KaniObligationOutcome, index: usize) -> &ObligationDisposition {
    &outcome.records()[index].disposition
}

fn harness_count(outcome: &KaniObligationOutcome) -> usize {
    match outcome {
        KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } => v2_clause_harnesses.len(),
        KaniObligationOutcome::Rejected { .. } => panic!("the request is valid"),
    }
}

/// An always-`Run` decider: a second implementation of the one interface.
struct AlwaysRun;

impl TractabilityDecider for AlwaysRun {
    fn decide(&self, _: &ClauseFeatures) -> Decision {
        Decision::Run
    }
}

/// An always-`Refuse` decider, for the scoring mutants.
struct AlwaysRefuse;

impl TractabilityDecider for AlwaysRefuse {
    fn decide(&self, _: &ClauseFeatures) -> Decision {
        Decision::Refuse {
            reason: NotTractable {
                operation_id: MUL.to_owned(),
                width_bits: 0,
            },
            evidence_row: Box::new(
                table_of(&[row_json(&[MUL], 64, "not_tractable")]).rows()[0].clone(),
            ),
        }
    }
}

/// FR-056-AC-1: both the table lookup and a test decider implement the one interface, whose
/// parameter is the feature value alone. Binding the method to a function pointer type fixes the
/// whole signature at compile time.
#[trace("FR-056-AC-1", "TC-070")]
#[test]
fn tc_070_the_decider_interface_takes_the_feature_value_alone() {
    let table = TractabilityTable::empty();
    let through_table: &dyn TractabilityDecider = &table;
    let through_trivial: &dyn TractabilityDecider = &AlwaysRun;
    let features = features(vec![op_width(MUL, 64)]);
    assert_eq!(through_table.decide(&features), Decision::Run);
    assert_eq!(through_trivial.decide(&features), Decision::Run);
    let signature: fn(&TractabilityTable, &ClauseFeatures) -> Decision =
        <TractabilityTable as TractabilityDecider>::decide;
    let _ = signature;
}

/// FR-056-AC-2: the exposed width of every operation of `other * offset + 3 <= 100` at three
/// widths equals the width of the intervals the native oracle rendering computes, and the add
/// after the multiply carries the propagated (product) width, not the declared operand width.
#[trace("FR-056-AC-2", "TC-070")]
#[test]
fn tc_070_the_exposed_width_is_the_propagated_width() {
    for k in [8_u32, 16, 24] {
        let upper = 1_i64 << k;
        let (package, clause) = package(upper, upper, "other * offset + 3 <= 100");
        let widths = derive_v2_clause_operation_widths(&package, &clause).expect("widths");
        let ids: Vec<&str> = widths.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, [MUL, ADD, "filament.op.integer.le"], "k = {k}");
        // The independent route: the intervals the rendering selected for each operation.
        let oracle = generate_v2_clause_native_oracle(&package, &clause).expect("native oracle");
        let selection = oracle.native_integer_selection.expect("a selection");
        let rendered: Vec<u32> = selection
            .operations
            .iter()
            .map(|decision| {
                decision
                    .operands
                    .iter()
                    .map(|operand| {
                        interval_bits(
                            operand.lower.parse().unwrap(),
                            operand.upper.parse().unwrap(),
                        )
                    })
                    .max()
                    .unwrap()
            })
            .collect();
        let exposed: Vec<u32> = widths
            .iter()
            .map(|(_, bits)| bits.expect("an integer operation has a width"))
            .collect();
        assert_eq!(exposed, rendered, "k = {k}");
        // `Int[0, 2^k]` counts as k + 1 bits; the product reaches 2k + 1.
        assert_eq!(exposed[0], k + 1, "multiply, k = {k}");
        assert!(
            exposed[1] > k + 1,
            "the add after the multiply carries the propagated width, not the declared one, k = {k}"
        );
    }
}

/// FR-056-AC-2 past the native kernel's capacity: the widths come from CG's own `i128` interval
/// propagation, so they exist at 32, 33, 64 and 65 bits (the product reaches 2^64) and an
/// operand that leaves `i128` has an unknown width, never zero.
#[trace("FR-056-AC-2", "TC-070")]
#[test]
fn tc_070_widths_exist_past_the_native_kernel_capacity() {
    let le = "filament.op.integer.le";
    let widths = |upper: i64| {
        let (package, clause) = package(upper, upper, "other * offset + 3 <= 100");
        derive_v2_clause_operation_widths(&package, &clause).expect("widths")
    };
    let some = |operations: [(&str, u32); 3]| -> Vec<(String, Option<u32>)> {
        operations
            .into_iter()
            .map(|(id, bits)| (id.to_owned(), Some(bits)))
            .collect()
    };
    // Int[0, 2^32 - 1] is 32 bits; the product is below 2^64.
    assert_eq!(
        widths((1 << 32) - 1),
        some([(MUL, 32), (ADD, 64), (le, 64)])
    );
    // Int[0, 2^32] is 33 bits; the product is 2^64, 65 bits.
    assert_eq!(widths(1 << 32), some([(MUL, 33), (ADD, 65), (le, 65)]));
    // Int[0, 2^62]: the product 2^124 still fits i128.
    assert_eq!(widths(1 << 62), some([(MUL, 63), (ADD, 125), (le, 125)]));
    // A chained multiply leaves i128: the second multiply's operand width is known, its result,
    // and so the add after it, is unknown.
    let (package, clause) = package(1 << 62, 1 << 62, "other * offset * offset + 3 <= 100");
    let chained = derive_v2_clause_operation_widths(&package, &clause).expect("widths");
    let ids: Vec<&str> = chained.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, [MUL, MUL, ADD, le]);
    assert_eq!(chained[0].1, Some(63));
    assert_eq!(chained[1].1, Some(125));
    assert_eq!(
        chained[2].1, None,
        "an operand beyond i128 is unknown, not zero"
    );
}

/// FR-056-AC-3: the file format, the typed load errors naming the row, the empty table, and a
/// decision changed by data alone.
#[trace("FR-056-AC-3", "TC-070")]
#[test]
fn tc_070_the_table_loads_from_data_and_a_bad_row_fails_the_load() {
    let directory = TemporaryDirectory::new("ir1526-table-load");
    let valid = write_table(
        &directory,
        "valid.json",
        &[
            row_json(&[MUL], 64, "not_tractable"),
            row_json(&[ADD], 8, "tractable"),
        ],
    );
    let table = TractabilityTable::load(&valid).expect("a valid table loads");
    assert_eq!(table.rows().len(), 2);
    // Fractional seconds load and are kept as milliseconds.
    let mut fractional = row_json(&[MUL], 64, "not_tractable");
    fractional["wall_seconds"] = json!(44.625);
    let fractional = write_table(&directory, "fractional.json", &[fractional]);
    let loaded = TractabilityTable::load(&fractional).unwrap();
    assert_eq!(loaded.rows()[0].wall_seconds.unwrap().millis(), 44_625);
    let empty = write_table(&directory, "empty.json", &[]);
    assert!(TractabilityTable::load(&empty).unwrap().rows().is_empty());

    let mut unknown_verdict = row_json(&[MUL], 64, "not_tractable");
    unknown_verdict["verdict"] = json!("slow");
    let mut missing_field = row_json(&[MUL], 64, "not_tractable");
    missing_field.as_object_mut().unwrap().remove("peak_bytes");
    let mut null_peak = row_json(&[MUL], 64, "not_tractable");
    null_peak["peak_bytes"] = json!(null);
    let null_peak = write_table(&directory, "null-peak.json", &[null_peak]);
    assert_eq!(
        TractabilityTable::load(&null_peak).unwrap().rows()[0].peak_bytes,
        None
    );
    let mut missing_nullable = row_json(&[MUL], 64, "not_tractable");
    missing_nullable
        .as_object_mut()
        .unwrap()
        .remove("collection_bound");
    let mut fractional_width = row_json(&[MUL], 64, "not_tractable");
    fractional_width["max_operand_bits"] = json!(64.5);
    for (name, bad) in [
        ("unknown-verdict", unknown_verdict),
        ("missing-field", missing_field),
        ("missing-nullable", missing_nullable),
        ("fractional-width", fractional_width),
    ] {
        // The malformed row is the second one: the error names index 1, never 0.
        let path = write_table(
            &directory,
            &format!("{name}.json"),
            &[row_json(&[ADD], 8, "tractable"), bad],
        );
        match TractabilityTable::load(&path) {
            Err(TractabilityLoadError::MalformedRow {
                path: named, row, ..
            }) => {
                assert_eq!(named, path, "{name}");
                assert_eq!(row, 1, "{name}");
            }
            other => panic!("{name}: expected a malformed-row error, got {other:?}"),
        }
    }
    let missing = directory.path.join("absent.json");
    assert!(matches!(
        TractabilityTable::load(&missing),
        Err(TractabilityLoadError::Unreadable { path, .. }) if path == missing
    ));
    let not_an_array = directory.path.join("object.json");
    fs::write(&not_an_array, "{}").unwrap();
    assert!(matches!(
        TractabilityTable::load(&not_an_array),
        Err(TractabilityLoadError::NotATable { .. })
    ));

    // A row for a fresh operation id changes the decision with no source change.
    let fresh = "filament.op.fresh.operation";
    let clause = features(vec![op_width(fresh, 10)]);
    assert_eq!(table.decide(&clause), Decision::Run);
    let with_fresh = table_of(&[row_json(&[fresh], 10, "not_tractable")]);
    assert!(matches!(
        with_fresh.decide(&clause),
        Decision::Refuse { .. }
    ));
}

/// FR-056-AC-3 (request level): a path that does not load fails the request, naming the path,
/// and generates nothing; an absent option runs every clause.
#[trace("FR-056-AC-3", "TC-070")]
#[test]
fn tc_070_a_named_table_that_does_not_load_fails_the_request() {
    let directory = TemporaryDirectory::new("ir1526-request-load");
    let (package, clause) = package(1 << 8, 1 << 8, "other * offset + 3 <= 100");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let items = [item(&package, &clause, &claim)];

    let missing = directory.path.join("absent.json");
    match negotiate_with(&items, &options(&missing)) {
        Err(KaniObligationError::TractabilityTable(TractabilityLoadError::Unreadable {
            path,
            ..
        })) => assert_eq!(path, missing),
        other => panic!("expected a typed load error, got {other:?}"),
    }
    let mut bad = row_json(&[MUL], 64, "not_tractable");
    bad["verdict"] = json!("slow");
    let malformed = write_table(&directory, "malformed.json", &[bad]);
    match negotiate_with(&items, &options(&malformed)) {
        Err(KaniObligationError::TractabilityTable(TractabilityLoadError::MalformedRow {
            path,
            row,
            ..
        })) => {
            assert_eq!(path, malformed);
            assert_eq!(row, 0);
        }
        other => panic!("expected a typed load error, got {other:?}"),
    }
    let absent = negotiate_with(&items, &GenerationOptions::default()).expect("no table");
    assert_eq!(harness_count(&absent), 1);
}

/// FR-056-AC-4: a row that records no tool version still refuses, and the refusal carries the row
/// as it is, with no version.
#[trace("FR-056-AC-4", "TC-070")]
#[test]
fn tc_070_a_version_free_row_refuses_and_the_refusal_names_the_row_as_recorded() {
    let directory = TemporaryDirectory::new("ir1526-version-free");
    let mut bad = row_json(&[MUL], 21, "not_tractable");
    for field in ["kani_version", "cbmc_version", "solver_version"] {
        bad.as_object_mut().expect("a row object").remove(field);
    }
    let path = write_table(&directory, "table.json", std::slice::from_ref(&bad));
    let (wide, wide_clause) = package(1 << 20, 1 << 20, "other * offset + 3 <= 100");
    let wide_claim = crate::common::v2_claim::claim_for(&wide, &wide_clause);
    let items = [item(&wide, &wide_clause, &wide_claim)];
    let outcome = negotiate_with(&items, &options(&path)).expect("negotiates");
    let expected_row: TractabilityRow = serde_json::from_value(bad).unwrap();
    assert_eq!(expected_row.kani_version, None);
    let ObligationDisposition::Unsupported {
        reason: UnsupportedObligation::V2ClauseNotTractable { row, .. },
    } = disposition(&outcome, 0)
    else {
        panic!("a version-free row refuses: {:?}", disposition(&outcome, 0));
    };
    assert_eq!(**row, expected_row);
}

/// FR-056-AC-4: a clause with a current `not_tractable` row for its operation at or below its
/// width is refused with the typed reason and no harness; a sibling keeps its harness; an
/// operator the V2 path refuses keeps its own reason.
#[trace("FR-056-AC-4", "TC-070")]
#[test]
fn tc_070_a_measured_bad_row_refuses_the_clause_before_generation() {
    let directory = TemporaryDirectory::new("ir1526-refusal");
    let bad = row_json(&[MUL], 21, "not_tractable");
    let path = write_table(&directory, "table.json", std::slice::from_ref(&bad));

    let (wide, wide_clause) = package(1 << 20, 1 << 20, "other * offset + 3 <= 100");
    let wide_claim = crate::common::v2_claim::claim_for(&wide, &wide_clause);
    let (sibling, sibling_clause) = package(1000, 10, "other < 1000 and offset > 0");
    let sibling_claim = crate::common::v2_claim::claim_for(&sibling, &sibling_clause);
    let (division, division_clause) = package(
        1 << 20,
        1 << 20,
        "other * offset > 0 and offset > 0 and other mod offset > 0",
    );
    let division_claim = crate::common::v2_claim::claim_for(&division, &division_clause);
    let items = [
        item(&wide, &wide_clause, &wide_claim),
        item(&sibling, &sibling_clause, &sibling_claim),
        item(&division, &division_clause, &division_claim),
    ];
    let outcome = negotiate_with(&items, &options(&path)).expect("negotiates");
    let expected_row: TractabilityRow = serde_json::from_value(bad).unwrap();
    assert_eq!(
        disposition(&outcome, 0),
        &ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNotTractable {
                node_id: wide_clause.clone(),
                operation_identity: MUL.to_owned(),
                width_bits: 21,
                route: IntegerRoute::General,
                row: Box::new(expected_row.clone()),
            }
        }
    );
    // The row carries the Kani, CBMC, solver, generator and kernel versions.
    assert_eq!(expected_row.kani_version.as_deref(), Some("0.68.0"));
    assert_eq!(expected_row.cbmc_version.as_deref(), Some("6.11.0"));
    assert_eq!(expected_row.generator_version, GENERATOR_VERSION);
    assert_eq!(expected_row.kernel_version, KERNEL_VERSION);
    assert!(matches!(
        disposition(&outcome, 1),
        ObligationDisposition::Supported { .. }
    ));
    assert!(matches!(
        disposition(&outcome, 2),
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseOperatorNotSupported { .. }
        }
    ));
    // The operator-refused clause also holds a multiply the row would refuse at 21 bits: a
    // decider placed before the operator check would report `V2ClauseNotTractable` here.
    assert_eq!(harness_count(&outcome), 1, "only the sibling has a harness");
}

/// FR-056-AC-5 at the decider: the boundary is inclusive, in bits, and per operation.
#[trace("FR-056-AC-5", "TC-070")]
#[test]
fn tc_070_the_boundary_is_inclusive_in_bits_and_per_operation() {
    let table = table_of(&[row_json(&[MUL], 64, "not_tractable")]);
    let refused = |operations: Vec<OperationWidth>| {
        matches!(table.decide(&features(operations)), Decision::Refuse { .. })
    };
    // Int[0, 2^32] is 33 bits, Int[0, 2^64 - 1] is 64, Int[0, 2^64] is 65.
    assert_eq!(interval_bits(0, 1 << 32), 33);
    assert_eq!(interval_bits(0, (1_i128 << 64) - 1), 64);
    assert_eq!(interval_bits(0, 1_i128 << 64), 65);
    assert!(!refused(vec![op_width(MUL, 33)]));
    assert!(refused(vec![op_width(MUL, 64)]));
    assert!(refused(vec![op_width(MUL, 65)]));
    // The row for multiply says nothing of add.
    assert!(!refused(vec![op_width(ADD, 80)]));
    // A clause holding both refuses on the multiply.
    match table.decide(&features(vec![op_width(ADD, 8), op_width(MUL, 64)])) {
        Decision::Refuse { reason, .. } => assert_eq!(reason.operation_id, MUL),
        Decision::Run => panic!("the multiply refuses"),
    }
}

/// FR-056-AC-5 through generation at 33, 64 and 65 bits: a row at `B` bits refuses an operation
/// of `B` bits or more and runs a narrower one. The add after `other * offset` carries the
/// product's width: 64 bits for operands up to `2^32 - 1`, 65 for `2^32`.
#[trace("FR-056-AC-5", "TC-070")]
#[test]
fn tc_070_the_boundary_holds_through_generation() {
    let directory = TemporaryDirectory::new("ir1526-boundary");
    // (operation, row bits, parameter upper bound, refused)
    let cases = [
        // The multiply of two `Int[0, 2^32]` operands is 33 bits.
        (MUL, 33, 1_i64 << 32, true),
        (MUL, 33, (1_i64 << 32) - 1, false),
        (MUL, 34, 1_i64 << 32, false),
        // The add after the multiply: 64 bits at `2^32 - 1`, 65 at `2^32`.
        (ADD, 64, (1_i64 << 32) - 1, true),
        (ADD, 64, 1_i64 << 32, true),
        (ADD, 65, (1_i64 << 32) - 1, false),
        (ADD, 65, 1_i64 << 32, true),
        (ADD, 66, 1_i64 << 32, false),
    ];
    for (operation, bits, upper, refused) in cases {
        let path = write_table(
            &directory,
            "table.json",
            &[row_json(&[operation], bits, "not_tractable")],
        );
        let (package, clause) = package(upper, upper, "other * offset + 3 <= 100");
        let claim = crate::common::v2_claim::claim_for(&package, &clause);
        let outcome = negotiate_with(&[item(&package, &clause, &claim)], &options(&path)).unwrap();
        let is_refused = matches!(
            disposition(&outcome, 0),
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseNotTractable { .. }
            }
        );
        assert_eq!(
            is_refused, refused,
            "{operation} row at {bits} bits, upper = {upper}"
        );
        assert_eq!(harness_count(&outcome), usize::from(!refused));
    }
}

/// An operation with no known width never matches a row, however low the row's bound.
#[trace("FR-056-AC-5", "TC-070")]
#[test]
fn tc_070_an_unknown_width_runs() {
    let table = table_of(&[row_json(&[MUL], 0, "not_tractable")]);
    assert_eq!(
        table.decide(&features(vec![unknown_width(MUL), op_width(ADD, 1)])),
        Decision::Run
    );
    assert!(matches!(
        table.decide(&features(vec![unknown_width(MUL), op_width(MUL, 0)])),
        Decision::Refuse { .. }
    ));
}

/// FR-056-AC-6: a clause no row qualifies is generated byte-for-byte as with an empty table, and
/// a `tractable` row never refuses.
#[trace("FR-056-AC-6", "TC-070")]
#[test]
fn tc_070_an_unqualified_clause_is_generated_unchanged() {
    let directory = TemporaryDirectory::new("ir1526-unchanged");
    let (package, clause) = package(1 << 8, 1 << 8, "other * offset + 3 <= 100");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let items = [item(&package, &clause, &claim)];
    let baseline = negotiate_with(&items, &GenerationOptions::default()).unwrap();
    assert_eq!(harness_count(&baseline), 1);
    let nonmatching = write_table(
        &directory,
        "nonmatching.json",
        &[row_json(&["filament.op.integer.sub"], 1, "not_tractable")],
    );
    let tractable = write_table(
        &directory,
        "tractable.json",
        &[row_json(&[MUL], 1, "tractable")],
    );
    for path in [nonmatching, tractable] {
        let outcome = negotiate_with(&items, &options(&path)).unwrap();
        assert_eq!(outcome, baseline, "{}", path.display());
    }
    assert_eq!(
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &request(&items)
        )
        .unwrap(),
        baseline,
        "the table-free entry point is the empty table"
    );
}

/// FR-056-AC-7: a row against another generator or kernel version is ignored; the Kani, CBMC and
/// solver versions do not make a row stale.
#[trace("FR-056-AC-7", "TC-070")]
#[test]
fn tc_070_a_stale_row_is_ignored() {
    let directory = TemporaryDirectory::new("ir1526-stale");
    let (package, clause) = package(1 << 8, 1 << 8, "other * offset + 3 <= 100");
    let claim = crate::common::v2_claim::claim_for(&package, &clause);
    let items = [item(&package, &clause, &claim)];
    let refused = |row: Value| {
        let path = write_table(&directory, "table.json", &[row]);
        let outcome = negotiate_with(&items, &options(&path)).unwrap();
        matches!(
            disposition(&outcome, 0),
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseNotTractable { .. }
            }
        )
    };
    let current = row_json(&[MUL], 1, "not_tractable");
    assert!(refused(current.clone()));
    let mut stale_generator = current.clone();
    stale_generator["generator_version"] = json!("0.0.0-stale");
    assert!(!refused(stale_generator), "generator_version");
    // The kernel half: `filament_exact::KERNEL_VERSION` is an integer, so any other value is stale.
    for other in [KERNEL_VERSION + 1, KERNEL_VERSION.wrapping_sub(1)] {
        let mut stale_kernel = current.clone();
        stale_kernel["kernel_version"] = json!(other);
        assert!(!refused(stale_kernel), "kernel_version {other}");
    }
    for field in ["kani_version", "cbmc_version", "solver_version"] {
        let mut other = current.clone();
        other[field] = json!("0.0.0-other");
        assert!(refused(other), "{field}");
    }
}

/// FR-056-AC-8: of several qualifying rows the smallest `max_operand_bits` wins, then file order,
/// then the clause's operation order; unrelated rows do not move the choice.
#[trace("FR-056-AC-8", "TC-070")]
#[test]
fn tc_070_the_reported_row_is_deterministic() {
    let clause = features(vec![op_width(MUL, 20), op_width(ADD, 30)]);
    let reported = |rows: &[Value]| match table_of(rows).decide(&clause) {
        Decision::Refuse {
            reason,
            evidence_row,
        } => (reason.operation_id, evidence_row.max_operand_bits),
        Decision::Run => panic!("a row qualifies"),
    };
    // A row qualifies when the operation's width reaches its bound: MUL is 20 bits, ADD 30.
    let wide = row_json(&[MUL], 12, "not_tractable");
    let narrow = row_json(&[ADD], 5, "not_tractable");
    let unrelated = row_json(&["filament.op.integer.sub"], 1, "not_tractable");
    let beyond = row_json(&[MUL], 25, "not_tractable");
    let expected = (ADD.to_owned(), 5);
    assert_eq!(reported(&[wide.clone(), narrow.clone()]), expected);
    assert_eq!(reported(&[narrow.clone(), wide.clone()]), expected);
    assert_eq!(
        reported(&[unrelated.clone(), wide.clone(), narrow.clone()]),
        expected
    );
    assert_eq!(
        reported(&[wide.clone(), unrelated, narrow.clone(), beyond]),
        expected
    );
    // Equal bits: file order.
    let first = row_json(&[MUL], 8, "not_tractable");
    let second = row_json(&[ADD], 8, "not_tractable");
    assert_eq!(
        reported(&[first.clone(), second.clone()]),
        (MUL.to_owned(), 8)
    );
    assert_eq!(reported(&[second, first]), (ADD.to_owned(), 8));
    // One row naming both operations: the clause's first qualifying operation.
    assert_eq!(
        reported(&[row_json(&[ADD, MUL], 10, "not_tractable")]),
        (MUL.to_owned(), 10)
    );
}

/// FR-056-AC-9: the runner never consults the decider, so a clause the decider lets through that
/// exceeds the wall-clock ceiling ends `Inconclusive` with the timed-out reason, which the
/// unchanged two-phase runner test `a_witness_phase_is_stopped_at_the_unchanged_wall_clock_ceiling`
/// asserts. Here: no non-test source under `src/kani/run/` consults the decider; the
/// pre-launch wrapper of IR-1530 lives in `src/kani/terminal/tractable.rs`, decides before any
/// process starts and is never reached from the launch, classification or timeout code.
#[trace("FR-056-AC-9", "TC-070")]
#[test]
fn tc_070_the_runner_does_not_consult_the_decider() {
    fn scan(directory: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let source = fs::read_to_string(&path).unwrap();
                if !name.contains("test")
                    && (source.to_lowercase().contains("tractab")
                        || source.contains(".decide(")
                        || source.contains("obligation_decided")
                        || source.contains("obligations_decided")
                        || source.contains("refuse_if_not_tractable"))
                {
                    found.push(path);
                }
            }
        }
    }
    let mut found = Vec::new();
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/kani/run"),
        &mut found,
    );
    assert!(
        found.is_empty(),
        "the runner mentions the decider: {found:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// The corpus and its scoring (FR-056-AC-10 to AC-12)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GroundTruth {
    Verified,
    Falsified,
    TimedOut,
    MemoryExhausted,
}

#[derive(Debug, Deserialize)]
struct CorpusRow {
    id: String,
    features: ClauseFeatures,
    ground_truth: GroundTruth,
    #[serde(default)]
    wall_seconds: Option<WallSeconds>,
    measurement_source: String,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct Score {
    false_refuse: usize,
    false_accept: usize,
}

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tractability")
        .join(name)
}

/// Loads the corpus row by row, so a malformed row is reported by its index.
fn try_load_corpus(path: &Path) -> Result<Vec<CorpusRow>, String> {
    let values: Vec<Value> = serde_json::from_slice(&fs::read(path).unwrap())
        .map_err(|error| format!("not a JSON array: {error}"))?;
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            serde_json::from_value(value).map_err(|error| format!("row {index}: {error}"))
        })
        .collect()
}

fn load_corpus(path: &Path) -> Vec<CorpusRow> {
    try_load_corpus(path).expect("a corpus file")
}

/// FR-056-AC-10: a corpus row without `route`, or with an unknown one, fails the load naming
/// its index.
#[trace("FR-056-AC-10", "TC-070")]
#[test]
fn tc_070_a_corpus_row_without_a_route_fails_the_load_naming_its_index() {
    let directory = TemporaryDirectory::new("ir1526-corpus-route");
    let rows: Vec<Value> =
        serde_json::from_slice(&fs::read(fixture_path("corpus.json")).unwrap()).unwrap();
    let broken = |mutate: &dyn Fn(&mut Value)| {
        let mut rows = rows.clone();
        mutate(&mut rows[2]["features"]);
        let path = directory.path.join("corpus.json");
        fs::write(&path, serde_json::to_vec(&rows).unwrap()).unwrap();
        try_load_corpus(&path).expect_err("a malformed corpus row fails the load")
    };
    let missing = broken(&|features| {
        features.as_object_mut().unwrap().remove("route");
    });
    assert!(
        missing.starts_with("row 2:") && missing.contains("route"),
        "{missing}"
    );
    let unknown = broken(&|features| features["route"] = json!("fast"));
    assert!(unknown.starts_with("row 2:"), "{unknown}");
}

/// The false-refuse and false-accept counts of `decider` over `corpus`.
fn score(decider: &dyn TractabilityDecider, corpus: &[CorpusRow]) -> Score {
    let mut score = Score {
        false_refuse: 0,
        false_accept: 0,
    };
    for row in corpus {
        let refused = matches!(decider.decide(&row.features), Decision::Refuse { .. });
        match (&row.ground_truth, refused) {
            (GroundTruth::Verified | GroundTruth::Falsified, true) => score.false_refuse += 1,
            (GroundTruth::TimedOut | GroundTruth::MemoryExhausted, false) => {
                score.false_accept += 1
            }
            _ => {}
        }
    }
    score
}

fn regressed(score: &Score, baseline: &Score) -> bool {
    score.false_refuse > baseline.false_refuse || score.false_accept > baseline.false_accept
}

/// FR-056-AC-10: every corpus row records its features, a measured ground truth and its source.
#[trace("FR-056-AC-10", "TC-070")]
#[test]
fn tc_070_every_corpus_row_names_its_measurement() {
    let corpus = load_corpus(&fixture_path("corpus.json"));
    assert!(!corpus.is_empty());
    let mut ids = std::collections::BTreeSet::new();
    for row in &corpus {
        assert!(ids.insert(row.id.clone()), "duplicate id {}", row.id);
        assert!(
            !row.measurement_source.trim().is_empty(),
            "{} names no measurement source",
            row.id
        );
        assert!(!row.features.operations.is_empty(), "{}", row.id);
        if matches!(
            row.ground_truth,
            GroundTruth::Verified | GroundTruth::Falsified
        ) {
            assert!(row.wall_seconds.is_some(), "{} was measured", row.id);
        }
    }
}

/// FR-056-AC-11: the scoring test prints both counts and fails only on regression; the two
/// trivial deciders each regress.
#[trace("FR-056-AC-11", "TC-070")]
#[test]
fn tc_070_the_current_decider_scores_no_worse_than_the_baseline() {
    let corpus = load_corpus(&fixture_path("corpus.json"));
    let baseline: Score =
        serde_json::from_slice(&fs::read(fixture_path("baseline.json")).unwrap()).unwrap();
    // The production decider is the table lookup over CG's own measured table.
    let table = TractabilityTable::load(&fixture_path("table.json")).expect("the measured table");
    let current = score(&table, &corpus);
    println!(
        "tractability corpus ({} rows): false-refuse {} (baseline {}), false-accept {} (baseline {})",
        corpus.len(),
        current.false_refuse,
        baseline.false_refuse,
        current.false_accept,
        baseline.false_accept,
    );
    assert!(
        !regressed(&current, &baseline),
        "the decider regressed: {current:?} against {baseline:?}"
    );

    // The mutants, against a corpus holding both kinds of ground truth and a zero baseline.
    let synthetic = vec![
        corpus_row("ok", MUL, 20, GroundTruth::Verified),
        corpus_row("slow", MUL, 60, GroundTruth::TimedOut),
    ];
    let zero = Score {
        false_refuse: 0,
        false_accept: 0,
    };
    // A table refusing from 40 bits on is right about both rows.
    let right = table_of(&[row_json(&[MUL], 40, "not_tractable")]);
    assert_eq!(score(&right, &synthetic), zero);
    // One refusing from 10 bits on refuses the verified 20-bit row.
    let too_eager = table_of(&[row_json(&[MUL], 10, "not_tractable")]);
    let eager_score = score(&too_eager, &synthetic);
    assert_eq!(eager_score.false_refuse, 1);
    assert!(regressed(&eager_score, &zero));
    // One refusing from 70 bits on lets the timed-out 60-bit row through.
    let too_lax = table_of(&[row_json(&[MUL], 70, "not_tractable")]);
    let lax_score = score(&too_lax, &synthetic);
    assert_eq!(lax_score.false_accept, 1);
    assert!(regressed(&lax_score, &zero));
    let refuse_all = score(&AlwaysRefuse, &synthetic);
    assert_eq!(refuse_all.false_refuse, 1);
    assert!(
        regressed(&refuse_all, &zero),
        "refuse-everything fails on false-refuse"
    );
    let run_all = score(&AlwaysRun, &synthetic);
    assert_eq!(run_all.false_accept, 1);
    assert!(
        regressed(&run_all, &zero),
        "run-everything fails on false-accept"
    );
    // On the shipped corpus the refuse-everything decider regresses too.
    assert!(
        regressed(&score(&AlwaysRefuse, &corpus), &baseline),
        "refuse-everything fails on the shipped corpus"
    );
    assert!(
        regressed(&score(&AlwaysRun, &corpus), &baseline),
        "run-everything fails on the shipped corpus"
    );
    // A count below the baseline passes.
    assert!(!regressed(
        &Score {
            false_refuse: 0,
            false_accept: 0
        },
        &Score {
            false_refuse: 1,
            false_accept: 1
        }
    ));
}

fn corpus_row(id: &str, operation: &str, bits: u32, truth: GroundTruth) -> CorpusRow {
    CorpusRow {
        id: id.to_owned(),
        features: ClauseFeatures::new(
            IntegerRoute::General,
            vec![op_width(operation, bits)],
            vec![InputBound {
                lower: 0,
                upper: 1,
                boolean: false,
            }],
            None,
        ),
        ground_truth: truth,
        wall_seconds: Some(serde_json::from_value(json!(1.0)).unwrap()),
        measurement_source: "synthetic".to_owned(),
    }
}

/// FR-056-AC-12: appending a corpus row changes a scored count with no source change, and a
/// second decider is scored against the same file.
#[trace("FR-056-AC-12", "TC-070")]
#[test]
fn tc_070_a_new_corpus_row_and_a_second_decider_need_no_source_change() {
    let directory = TemporaryDirectory::new("ir1526-corpus");
    let mut rows: Vec<Value> =
        serde_json::from_slice(&fs::read(fixture_path("corpus.json")).unwrap()).unwrap();
    let copy = directory.path.join("corpus.json");
    fs::write(&copy, serde_json::to_vec(&rows).unwrap()).unwrap();
    let before = score(&AlwaysRun, &load_corpus(&copy));
    rows.push(json!({
        "id": "appended-timed-out-multiply",
        "features": {
            "route": "general",
            "operations": [{"operation_id": MUL, "bits": 63}],
            "inputs": [{"lower": 0, "upper": i64::MAX}],
            "collection_bound": null
        },
        "ground_truth": "timed_out",
        "wall_seconds": 600.0,
        "measurement_source": "synthetic row for this test"
    }));
    fs::write(&copy, serde_json::to_vec(&rows).unwrap()).unwrap();
    let after = score(&AlwaysRun, &load_corpus(&copy));
    assert_eq!(after.false_accept, before.false_accept + 1);
    let mut exhausted = rows.clone();
    exhausted.last_mut().unwrap()["ground_truth"] = json!("memory_exhausted");
    fs::write(&copy, serde_json::to_vec(&exhausted).unwrap()).unwrap();
    assert_eq!(
        score(&AlwaysRun, &load_corpus(&copy)).false_accept,
        before.false_accept + 1,
        "a memory-exhausted row scores as a false-accept"
    );
    // The table decider scores the same file through the same function.
    let table = table_of(&[row_json(&[MUL], 63, "not_tractable")]);
    assert_eq!(
        score(&table, &load_corpus(&copy)).false_accept,
        before.false_accept,
        "the appended multiply is now refused"
    );
}

/// The multiply fixtures of the installed-Kani FR-056-AC-13 test, negotiated on the host: the
/// wide multiply is refused and the narrow one is let through to a harness. The row is a
/// general-route row, so the native route is not refused by it. The native route cannot render a two-parameter precondition at all
/// (`RenderFailed`), so the narrow clause is checked on the general route.
#[trace("FR-056-AC-13", "FR-056-AC-14", "FR-056-AC-4", "TC-070")]
#[test]
fn tc_070_the_ac13_multiply_fixtures_split_on_the_row_bound() {
    let directory = TemporaryDirectory::new("ir1526-ac13");
    let path = write_table(
        &directory,
        "table.json",
        &[row_json(&[MUL], 21, "not_tractable")],
    );
    let negotiate = |upper: i64, route: IntegerRoute| {
        let (package, clause) = package(upper, upper, "other * offset + 3 <= 100");
        let claim = crate::common::v2_claim::claim_for(&package, &clause);
        negotiate_kani_obligations_with_options(
            crate::generation_context::generation_context!(),
            &request(&[item(&package, &clause, &claim)]),
            &options(&path),
            route,
        )
        .unwrap()
    };
    let wide = negotiate(1 << 20, IntegerRoute::General);
    assert!(matches!(
        disposition(&wide, 0),
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNotTractable { .. }
        }
    ));
    assert_eq!(harness_count(&wide), 0);
    // The row is a general-route row: the native route is not refused by it (it ends in another
    // disposition, the native route rendering no two-parameter precondition).
    let native_wide = negotiate(1 << 20, IntegerRoute::Native);
    assert!(!matches!(
        disposition(&native_wide, 0),
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNotTractable { .. }
        }
    ));
    // The reverse: a native-route row refuses the native clause, reports the native route and
    // leaves the general clause alone (FR-056-AC-2, AC-4, AC-14 through negotiation).
    let native_path = {
        let mut native_row = row_json(&[MUL], 21, "not_tractable");
        native_row["route"] = json!("native");
        write_table(&directory, "native-table.json", &[native_row])
    };
    let negotiate_on = |route: IntegerRoute| {
        let (package, clause) = package(1 << 20, 1 << 20, "other * offset + 3 <= 100");
        let claim = crate::common::v2_claim::claim_for(&package, &clause);
        negotiate_kani_obligations_with_options(
            crate::generation_context::generation_context!(),
            &request(&[item(&package, &clause, &claim)]),
            &options(&native_path),
            route,
        )
        .unwrap()
    };
    assert!(matches!(
        disposition(&negotiate_on(IntegerRoute::Native), 0),
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNotTractable {
                route: IntegerRoute::Native,
                ..
            }
        }
    ));
    assert!(!matches!(
        disposition(&negotiate_on(IntegerRoute::General), 0),
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::V2ClauseNotTractable { .. }
        }
    ));
    let narrow = negotiate(1 << 9, IntegerRoute::General);
    assert_eq!(harness_count(&narrow), 1);
    assert!(
        matches!(
            disposition(&narrow, 0),
            ObligationDisposition::Supported { .. }
        ),
        "{:?}",
        disposition(&narrow, 0)
    );
}

// IR-1530: the run-level refusal of the general `rt::Integer` scalar route, through the same
// decider seam, table and `V2ClauseNotTractable` arm.

const GENERAL_SCALAR_TABLE: &str = "docs/qualification/ir1530-general-route-scalar-table.json";

fn general_scalar_table() -> TractabilityTable {
    TractabilityTable::shipped_general_route_scalar().expect("the embedded row loads")
}

#[trace("TC-070", "FR-056-AC-15")]
#[test]
fn tc_070_the_embedded_general_route_table_is_the_docs_file() {
    let from_file =
        TractabilityTable::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join(GENERAL_SCALAR_TABLE))
            .expect("the docs file loads");
    assert_eq!(general_scalar_table(), from_file);
    assert_eq!(from_file.rows().len(), 81);
}

/// A row with an explicit divisor shape refuses only that shape. Missing shape information
/// cannot be used to guess a match.
#[trace("FR-056-AC-15", "TC-070")]
#[test]
fn tc_070_division_rows_match_the_lowered_divisor_shape() {
    const DIV: &str = "filament.op.integer.div";
    let table = TractabilityTable::from_rows(vec![
        serde_json::from_value(json!({
            "operation_ids": [DIV],
            "route": "native",
            "divisor_constant": false,
            "division_profile": "floor",
            "max_operand_bits": 16,
            "collection_bound": null,
            "verdict": "not_tractable",
            "wall_seconds": 600,
            "peak_bytes": 1,
            "generator_version": GENERATOR_VERSION,
            "kernel_version": KERNEL_VERSION
        }))
        .expect("the measured row"),
    ]);

    for is_constant in [false, true] {
        let feature = op_division(DIV, 16, is_constant, IntegerDivisionProfile::Floor);
        let decision = table.decide(&features_on(IntegerRoute::Native, vec![feature]));
        assert_eq!(matches!(decision, Decision::Refuse { .. }), !is_constant);
    }
    assert_eq!(
        table.decide(&features_on(
            IntegerRoute::Native,
            vec![op_division(
                DIV,
                16,
                false,
                IntegerDivisionProfile::Truncating,
            )],
        )),
        Decision::Run,
        "a floor measurement does not refuse truncating division"
    );
    assert_eq!(
        table.decide(&features_on(IntegerRoute::Native, vec![op_width(DIV, 16)])),
        Decision::Run,
        "unknown divisor shape does not match a shape-specific row"
    );
}

/// Historical division measurements remain in the table with their profile, while stale rows do
/// not decide a current generated shape.
#[trace("FR-056-AC-15", "FR-056-AC-16", "TC-070")]
#[test]
fn tc_070_shipped_division_rows_preserve_every_measured_verified_shape() {
    let table = general_scalar_table();
    for (id, profile) in [
        ("filament.op.integer.div", IntegerDivisionProfile::Floor),
        ("filament.op.integer.rem", IntegerDivisionProfile::Euclidean),
        ("filament.op.integer.mod", IntegerDivisionProfile::Euclidean),
    ] {
        let refusal = table
            .rows()
            .iter()
            .find(|row| {
                row.route == IntegerRoute::Native
                    && row.operation_ids == [id]
                    && row.verdict == filament_contract_codegen::RowVerdict::NotTractable
            })
            .expect("one native variable-divisor timeout row");
        assert_eq!(refusal.max_operand_bits, 16);
        assert_eq!(refusal.divisor_constant, Some(false));
        assert_eq!(refusal.division_profile, Some(profile));
        assert_eq!(refusal.generator_version, "0.1.0");
        assert_ne!(refusal.generator_version, GENERATOR_VERSION);
        for candidate_profile in [
            IntegerDivisionProfile::Truncating,
            IntegerDivisionProfile::Floor,
            IntegerDivisionProfile::Euclidean,
        ] {
            assert_eq!(
                table.decide(&features_on(
                    IntegerRoute::Native,
                    vec![op_division(id, 16, false, candidate_profile)],
                )),
                Decision::Run,
                "stale {id} measurement does not decide a generated profile"
            );
            for bits in [8, 16, 64] {
                assert_eq!(
                    table.decide(&features_on(
                        IntegerRoute::Native,
                        vec![op_division(id, bits, true, candidate_profile)],
                    )),
                    Decision::Run,
                    "{id}, {bits} bits, constant divisor passes for {candidate_profile:?}"
                );
            }
        }
        if id != "filament.op.integer.mod" {
            for bits in [32, 64] {
                assert_eq!(
                    table.decide(&features_on(
                        IntegerRoute::Native,
                        vec![op_division(
                            id,
                            bits,
                            false,
                            IntegerDivisionProfile::Truncating,
                        )],
                    )),
                    Decision::Run,
                    "stale {id} timeout evidence does not decide generated Kani"
                );
                assert_eq!(
                    table.decide(&features_on(
                        IntegerRoute::Native,
                        vec![op_division(
                            id,
                            bits,
                            false,
                            IntegerDivisionProfile::Euclidean,
                        )],
                    )),
                    Decision::Run,
                    "truncating timeout evidence does not refuse Euclidean shape"
                );
            }
        }
    }
}

/// FR-056-AC-15: each Kani row ships fresh kernel-2 measurement evidence, and each
/// Decimal row retains its kernel-2 Verus proof evidence.
#[trace("TC-070", "FR-056-AC-15")]
#[test]
fn tc_070_every_shipped_row_carries_current_kernel_evidence() {
    let table = general_scalar_table();
    let rows = table.rows();
    assert_eq!(rows.len(), 81);
    for (index, row) in rows.iter().enumerate() {
        let context = format!("table row {index}");
        assert_eq!(row.kernel_version, KERNEL_VERSION, "{context}");
        let provenance = row.provenance.as_deref().expect("row provenance");
        if index < 74 {
            assert!(row.wall_seconds.is_some(), "{context}");
            assert!(row.peak_bytes.is_some(), "{context}");
            assert_eq!(row.kani_version.as_deref(), Some("0.68.0"), "{context}");
            assert_eq!(row.cbmc_version.as_deref(), Some("6.11.0"), "{context}");
            assert_eq!(
                row.solver_version.as_deref(),
                Some("cadical-3.0.0"),
                "{context}"
            );
            let current_evidence = if (2..=6).contains(&index) {
                provenance.contains("IR-1568 kernel-2 aggregate refreshed")
            } else {
                provenance.contains("IR-1568 kernel-2 remeasurement")
            };
            assert!(current_evidence, "{context}: {provenance}");
        } else if index < 77 {
            assert_eq!(row.wall_seconds, None, "{context}");
            assert_eq!(row.peak_bytes, None, "{context}");
            assert!(row.verus_proof.is_some(), "{context}");
            assert!(
                provenance.contains("IR-1568 kernel-2 source comparison"),
                "{context}: {provenance}"
            );
        } else {
            assert_eq!(row.generator_version, "0.1.0", "{context}");
            assert_eq!(row.wall_seconds.unwrap().millis(), 1_800_000, "{context}");
            assert_eq!(row.peak_bytes, None, "{context}");
            assert_eq!(
                row.division_profile,
                Some(IntegerDivisionProfile::Truncating),
                "{context}"
            );
            assert_eq!(row.divisor_constant, Some(false), "{context}");
            assert!(provenance.contains("IR-1436"), "{context}: {provenance}");
        }
    }
}

/// One expected native float or rational row freshly measured against kernel 2:
/// operation ids, `max_operand_bits`, whether `tractable`, Kani verification time (or the limit) in
/// milliseconds, ix-build's measured peak bytes and the harness id.
type NativeRow = (&'static [&'static str], u32, bool, u64, u64, &'static str);

const NATIVE_FLOAT_AND_RATIONAL_ROWS: [NativeRow; 58] = [
    (
        &["filament.op.ieee.float32.negate"],
        32,
        true,
        6571,
        966098944,
        "native_float_kani_proofs::float32_negate",
    ),
    (
        &["filament.op.ieee.float32.add"],
        32,
        true,
        123364,
        613896192,
        "native_float_kani_proofs::float32_add_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.add"],
        32,
        true,
        86737,
        740663296,
        "native_float_kani_proofs::float32_add_exact",
    ),
    (
        &["filament.op.ieee.float32.add"],
        32,
        true,
        32181,
        961310720,
        "native_float_kani_proofs::float32_add_directed",
    ),
    (
        &["filament.op.ieee.float32.sub"],
        32,
        true,
        121957,
        589770752,
        "native_float_kani_proofs::float32_subtract_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.sub"],
        32,
        true,
        88368,
        882655232,
        "native_float_kani_proofs::float32_subtract_exact",
    ),
    (
        &["filament.op.ieee.float32.sub"],
        32,
        true,
        29251,
        617271296,
        "native_float_kani_proofs::float32_subtract_directed",
    ),
    (
        &["filament.op.ieee.float32.mul"],
        32,
        true,
        44832,
        683048960,
        "native_float_kani_proofs::float32_multiply_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.mul"],
        32,
        true,
        63517,
        589205504,
        "native_float_kani_proofs::float32_multiply_exact",
    ),
    (
        &["filament.op.ieee.float32.mul"],
        32,
        true,
        31910,
        899956736,
        "native_float_kani_proofs::float32_multiply_directed",
    ),
    (
        &["filament.op.ieee.float32.div"],
        32,
        false,
        600000,
        632139776,
        "native_float_kani_proofs::float32_divide_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.div"],
        32,
        false,
        1800000,
        675479552,
        "native_float_kani_proofs::float32_divide_exact",
    ),
    (
        &["filament.op.ieee.float32.div"],
        32,
        true,
        569459,
        956645376,
        "native_float_kani_proofs::float32_divide_directed",
    ),
    (
        &["filament.op.ieee.float32.sqrt"],
        32,
        false,
        600000,
        737837056,
        "native_float_kani_proofs::float32_square_root_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.sqrt"],
        32,
        true,
        65873,
        1189478400,
        "native_float_kani_proofs::float32_square_root_exact",
    ),
    (
        &["filament.op.ieee.float32.sqrt"],
        32,
        true,
        34185,
        814198784,
        "native_float_kani_proofs::float32_square_root_directed",
    ),
    (
        &["filament.op.ieee.float32.fma"],
        32,
        false,
        600000,
        626147328,
        "native_float_kani_proofs::float32_fused_multiply_add_nearest_even",
    ),
    (
        &["filament.op.ieee.float32.fma"],
        32,
        false,
        900000,
        663633920,
        "native_float_kani_proofs::float32_fused_multiply_add_exact",
    ),
    (
        &["filament.op.ieee.float32.fma"],
        32,
        true,
        59588,
        792317952,
        "native_float_kani_proofs::float32_fused_multiply_add_directed",
    ),
    (
        &["filament.op.ieee.numeric_equal"],
        32,
        true,
        9581,
        572624896,
        "native_float_kani_proofs::float32_numeric_equal",
    ),
    (
        &["filament.op.ieee.total_order"],
        32,
        true,
        7718,
        582041600,
        "native_float_kani_proofs::float32_total_order",
    ),
    (
        &["filament.op.ieee.bit_identical"],
        32,
        true,
        5488,
        571891712,
        "native_float_kani_proofs::float32_bit_identical",
    ),
    (
        &["filament.op.ieee.float64.negate"],
        64,
        true,
        8635,
        604315648,
        "native_float_kani_proofs::float64_negate",
    ),
    (
        &["filament.op.ieee.float64.add"],
        64,
        false,
        600000,
        580726784,
        "native_float_kani_proofs::float64_add_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.add"],
        64,
        false,
        600000,
        618541056,
        "native_float_kani_proofs::float64_add_exact",
    ),
    (
        &["filament.op.ieee.float64.add"],
        64,
        true,
        58485,
        853499904,
        "native_float_kani_proofs::float64_add_directed",
    ),
    (
        &["filament.op.ieee.float64.sub"],
        64,
        false,
        600000,
        589815808,
        "native_float_kani_proofs::float64_subtract_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.sub"],
        64,
        true,
        554433,
        1127952384,
        "native_float_kani_proofs::float64_subtract_exact",
    ),
    (
        &["filament.op.ieee.float64.sub"],
        64,
        true,
        51844,
        767057920,
        "native_float_kani_proofs::float64_subtract_directed",
    ),
    (
        &["filament.op.ieee.float64.mul"],
        64,
        false,
        600000,
        579092480,
        "native_float_kani_proofs::float64_multiply_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.mul"],
        64,
        false,
        600000,
        792559616,
        "native_float_kani_proofs::float64_multiply_exact",
    ),
    (
        &["filament.op.ieee.float64.mul"],
        64,
        true,
        40766,
        739790848,
        "native_float_kani_proofs::float64_multiply_directed",
    ),
    (
        &["filament.op.ieee.float64.div"],
        64,
        false,
        600000,
        680087552,
        "native_float_kani_proofs::float64_divide_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.div"],
        64,
        false,
        600000,
        892669952,
        "native_float_kani_proofs::float64_divide_exact",
    ),
    (
        &["filament.op.ieee.float64.div"],
        64,
        false,
        600000,
        725876736,
        "native_float_kani_proofs::float64_divide_directed",
    ),
    (
        &["filament.op.ieee.float64.sqrt"],
        64,
        false,
        600000,
        1079201792,
        "native_float_kani_proofs::float64_square_root_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.sqrt"],
        64,
        false,
        600000,
        1116200960,
        "native_float_kani_proofs::float64_square_root_exact",
    ),
    (
        &["filament.op.ieee.float64.sqrt"],
        64,
        true,
        89085,
        1041088512,
        "native_float_kani_proofs::float64_square_root_directed",
    ),
    (
        &["filament.op.ieee.float64.fma"],
        64,
        false,
        600000,
        808816640,
        "native_float_kani_proofs::float64_fused_multiply_add_nearest_even",
    ),
    (
        &["filament.op.ieee.float64.fma"],
        64,
        false,
        600000,
        757301248,
        "native_float_kani_proofs::float64_fused_multiply_add_exact",
    ),
    (
        &["filament.op.ieee.float64.fma"],
        64,
        true,
        57333,
        853835776,
        "native_float_kani_proofs::float64_fused_multiply_add_directed",
    ),
    (
        &["filament.op.ieee.numeric_equal"],
        64,
        true,
        7681,
        574824448,
        "native_float_kani_proofs::float64_numeric_equal",
    ),
    (
        &["filament.op.ieee.total_order"],
        64,
        true,
        7096,
        573857792,
        "native_float_kani_proofs::float64_total_order",
    ),
    (
        &["filament.op.ieee.bit_identical"],
        64,
        true,
        6686,
        570900480,
        "native_float_kani_proofs::float64_bit_identical",
    ),
    (
        &["filament.native.rational.from_i64_parts"],
        64,
        false,
        600000,
        1952727040,
        "native_rational_from_i64_parts_matches_reference",
    ),
    (
        &["filament.op.rational.eq"],
        8,
        true,
        117628,
        1520787456,
        "native_rational_equal_cg_domain_matches_reference",
    ),
    (
        &["filament.op.rational.lt", "filament.op.rational.le"],
        8,
        true,
        343255,
        1780178944,
        "native_rational_order_cg_domain_matches_reference",
    ),
    (
        &["filament.op.rational.mul"],
        8,
        true,
        306894,
        3526934528,
        "native_rational_multiply_cg_domain_matches_reference",
    ),
    (
        &["filament.op.rational.add"],
        8,
        false,
        600000,
        3645960192,
        "native_rational_add_cg_domain_matches_reference",
    ),
    (
        &["filament.op.rational.sub"],
        8,
        false,
        600000,
        3701538304,
        "native_rational_subtract_cg_domain_matches_reference",
    ),
    (
        &["filament.op.rational.sub"],
        8,
        false,
        600000,
        4163788800,
        "native_rational_subtract_cg_domain_from_i64_parts_matches_reference",
    ),
    (
        &["filament.op.rational.add"],
        8,
        false,
        600000,
        6558097408,
        "native_rational_add_is_commutative_over_cg_domain",
    ),
    (
        &["filament.op.rational.add"],
        8,
        false,
        600000,
        6888947712,
        "native_rational_add_is_commutative_from_i64_parts_over_cg_domain",
    ),
    (
        &["filament.op.rational.eq"],
        64,
        false,
        600000,
        1515999232,
        "native_rational_equal_full_i64_matches_reference",
    ),
    (
        &["filament.op.rational.lt", "filament.op.rational.le"],
        64,
        false,
        600000,
        1912053760,
        "native_rational_order_full_i64_matches_reference",
    ),
    (
        &["filament.op.rational.add"],
        64,
        false,
        600000,
        15615692800,
        "native_rational_add_full_i64_matches_reference",
    ),
    (
        &["filament.op.rational.sub"],
        64,
        false,
        600000,
        15593037824,
        "native_rational_subtract_full_i64_matches_reference",
    ),
    (
        &["filament.op.rational.mul"],
        64,
        false,
        600000,
        15407640576,
        "native_rational_multiply_full_i64_matches_reference",
    ),
];

/// FR-056-AC-15: the 58 native-route float and rational rows freshly measured against
/// kernel 2 are, in order after the 16 earlier rows, exactly the expected list: operation ids,
/// width, verdict, Kani verification time or timeout limit, peak and harness id. A row with a
/// wrong width, operation id, peak or time, or without its IR-1568 provenance and harness id fails.
/// The measured tractable counts (27 float rows, 3 rational rows) are asserted as well.
#[trace("TC-070", "FR-056-AC-15")]
#[test]
fn tc_070_the_shipped_table_holds_the_kernel_native_float_and_rational_rows() {
    use filament_contract_codegen::{IntegerRoute, RowVerdict};
    let table = general_scalar_table();
    let rows = table.rows();
    assert_eq!(
        rows.len(),
        16 + NATIVE_FLOAT_AND_RATIONAL_ROWS.len() + 3 + 4
    );
    for (index, expected) in NATIVE_FLOAT_AND_RATIONAL_ROWS.iter().enumerate() {
        let (ids, bits, tractable, wall_millis, peak, harness) = *expected;
        let row = &rows[16 + index];
        let context = format!("row {}: {row:?}", 16 + index);
        assert_eq!(row.route, IntegerRoute::Native, "{context}");
        assert_eq!(row.operation_ids, ids, "{context}");
        assert_eq!(row.max_operand_bits, bits, "{context}");
        assert_eq!(row.collection_bound, None, "{context}");
        assert_eq!(
            row.verdict,
            if tractable {
                RowVerdict::Tractable
            } else {
                RowVerdict::NotTractable
            },
            "{context}"
        );
        assert_eq!(
            row.wall_seconds.expect("measured").millis(),
            wall_millis,
            "{context}"
        );
        assert_eq!(row.peak_bytes, Some(peak), "{context}");
        let provenance = row
            .provenance
            .as_deref()
            .expect("a native row names its record");
        assert!(
            provenance.contains("IR-1568 kernel-2 remeasurement")
                && provenance.contains("55faa981d137831c0192d3820082eeb3cc8965fd")
                && provenance.contains(&format!("harness {harness};")),
            "{context}"
        );
        assert!(
            provenance.contains("TC-953") || provenance.contains("TC-956"),
            "{context}"
        );
        if !tractable {
            assert!(
                provenance.contains("no proof verdict")
                    && !provenance.contains("deductive lane")
                    && !provenance.contains("owner IR-"),
                "{context}"
            );
        }
    }
    let float = &NATIVE_FLOAT_AND_RATIONAL_ROWS[..44];
    let rational = &NATIVE_FLOAT_AND_RATIONAL_ROWS[44..];
    assert!(
        float
            .iter()
            .all(|row| row.0[0].starts_with("filament.op.ieee."))
    );
    assert!(
        rational
            .iter()
            .all(|row| !row.0[0].starts_with("filament.op.ieee."))
    );
    let tractable = |rows: &[NativeRow]| rows.iter().filter(|row| row.2).count();
    assert_eq!((tractable(float), tractable(rational)), (27, 3));
}

/// The theorems of the kernel's TC-953 record, as CG's own pinned copy; a float row that cites one the record
/// does not hold fails.
const FLOAT_RECORD: [&str; 2] = ["lemma_decode_rounded", "lemma_grid_round"];
const FLOAT_ROUND: &str = "lemma_round";

const DIVIDE_THEOREMS: [&str; 5] = [
    "row_divide",
    "lemma_plan_divide",
    FLOAT_ROUND,
    FLOAT_RECORD[0],
    FLOAT_RECORD[1],
];
const SQRT_THEOREMS: [&str; 6] = [
    "row_square_root",
    "lemma_plan_square_root",
    "integer_square_root loop invariant",
    FLOAT_ROUND,
    FLOAT_RECORD[0],
    FLOAT_RECORD[1],
];
const FMA_THEOREMS: [&str; 5] = [
    "row_fused_multiply_add",
    "lemma_sum",
    FLOAT_ROUND,
    FLOAT_RECORD[0],
    FLOAT_RECORD[1],
];

const FLOAT_ROWS: [(usize, &str, &str, &str); 12] = [
    (
        26,
        "filament.op.ieee.float32.div",
        "Divide Binary32 NearestEven",
        "div",
    ),
    (
        27,
        "filament.op.ieee.float32.div",
        "Divide Binary32 Exact",
        "div",
    ),
    (
        29,
        "filament.op.ieee.float32.sqrt",
        "SquareRoot Binary32 NearestEven",
        "sqrt",
    ),
    (
        32,
        "filament.op.ieee.float32.fma",
        "FusedMultiplyAdd Binary32 NearestEven",
        "fma",
    ),
    (
        45,
        "filament.op.ieee.float64.mul",
        "Multiply Binary64 NearestEven",
        "mul",
    ),
    (
        48,
        "filament.op.ieee.float64.div",
        "Divide Binary64 NearestEven",
        "div",
    ),
    (
        49,
        "filament.op.ieee.float64.div",
        "Divide Binary64 Exact",
        "div",
    ),
    (
        50,
        "filament.op.ieee.float64.div",
        "Divide Binary64 directed",
        "div",
    ),
    (
        51,
        "filament.op.ieee.float64.sqrt",
        "SquareRoot Binary64 NearestEven",
        "sqrt",
    ),
    (
        52,
        "filament.op.ieee.float64.sqrt",
        "SquareRoot Binary64 Exact",
        "sqrt",
    ),
    (
        54,
        "filament.op.ieee.float64.fma",
        "FusedMultiplyAdd Binary64 NearestEven",
        "fma",
    ),
    (
        55,
        "filament.op.ieee.float64.fma",
        "FusedMultiplyAdd Binary64 Exact",
        "fma",
    ),
];

const DECIMAL_ROWS: [(usize, &[&str]); 3] = [
    (74, &["filament.native.decimal.from_bindings"]),
    (
        75,
        &[
            "filament.op.decimal.add",
            "filament.op.decimal.sub",
            "filament.op.decimal.mul",
            "filament.op.decimal.div",
            "filament.op.decimal.negate",
            "filament.native.decimal.round",
        ],
    ),
    (
        76,
        &[
            "filament.op.decimal.lt",
            "filament.op.decimal.le",
            "filament.op.decimal.gt",
            "filament.op.decimal.ge",
        ],
    ),
];

fn assert_proof(
    index: usize,
    row: &TractabilityRow,
    context: &str,
    records: &[&str],
    changes: &[&str],
    theorems: &[&str],
) {
    let proof = row
        .verus_proof
        .as_ref()
        .unwrap_or_else(|| panic!("{context}: the Verus verdict is recorded"));
    assert_eq!(proof.records, records, "{context}");
    assert_eq!(proof.changes, changes, "{context}");
    assert_eq!(proof.theorems, theorems, "{context}");
    let (_, proved, not_proved, assumes, run) = super::kani_verus_record::EXPECTED
        .iter()
        .copied()
        .find(|expected| expected.0 == index)
        .unwrap_or_else(|| panic!("{context}: the record transcription has the row"));
    let upstream = format!(
        "{context} (upstream records {records:?}; re-check against the records per TC-070 step 16)"
    );
    assert_eq!(proof.proved, proved, "{upstream}");
    assert_eq!(proof.not_proved, not_proved, "{upstream}");
    assert_eq!(proof.assumes, assumes, "{upstream}");
    assert_eq!(proof.run, run, "{upstream}");
    // A record, never a tool version or a pin.
    for text in [&proof.proved, &proof.not_proved, &proof.assumes, &proof.run] {
        assert!(
            !text.contains(" version") && !text.contains("Kani 0") && !text.contains("Verus 0"),
            "{context}: {text}"
        );
    }
    assert!(
        row.kani_version.is_none() && row.cbmc_version.is_none() && row.solver_version.is_none(),
        "{context}"
    );
}

/// FR-056-AC-16 (IR-1562): the Verus verdicts of the kernel's record (filament-exact FR-405,
/// FR-408, FR-409 with TC-953, TC-956, TC-957) are recorded on exactly the rows they cover: the
/// twelve float, six full-`i64` rational and three native division rows, each keeping its Kani
/// `not_tractable` verdict, every other measured row carrying none. A row that cites an id, change
/// or theorem the record does not hold, drops what is unproved, or loses its Kani verdict fails.
#[trace("TC-070", "FR-056-AC-16")]
#[test]
fn tc_070_the_verus_verdicts_sit_on_exactly_the_rows_the_kernel_proves() {
    use filament_contract_codegen::RowVerdict;
    let table = general_scalar_table();
    let rows = table.rows();
    let proved: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.verus_proof.is_some())
        .map(|(index, _)| index)
        .collect();
    let mut expected: Vec<usize> = [11, 13, 15, 60, 69, 70, 71, 72, 73].to_vec();
    expected.extend(FLOAT_ROWS.iter().map(|row| row.0));
    expected.extend(DECIMAL_ROWS.iter().map(|row| row.0));
    expected.sort_unstable();
    assert_eq!(proved, expected, "the rows that carry a Verus verdict");

    for (index, id, label, shape) in FLOAT_ROWS {
        let row = &rows[index];
        let context = format!("float row {index}: {label}");
        assert_eq!(row.operation_ids, [id], "{context}");
        assert_eq!(row.verdict, RowVerdict::NotTractable, "{context}");
        assert!(
            row.provenance
                .as_deref()
                .is_some_and(|text| text.contains(label)),
            "{context}"
        );
        let theorems: &[&str] = match shape {
            "div" => &DIVIDE_THEOREMS,
            "sqrt" => &SQRT_THEOREMS,
            "fma" => &FMA_THEOREMS,
            _ => &[
                "row_multiply",
                "lemma_plan_multiply",
                FLOAT_ROUND,
                FLOAT_RECORD[0],
                FLOAT_RECORD[1],
            ],
        };
        assert_proof(
            index,
            row,
            &context,
            &["FR-405-AC-17", "FR-405-AC-18", "TC-953"],
            &["filament-exact#181"],
            theorems,
        );
        let proof = row.verus_proof.as_ref().unwrap();
        for unproved in [
            "NaN result",
            "invalid flag",
            "the order of charges",
            "composition inside arithmetic",
        ] {
            assert!(proof.not_proved.contains(unproved), "{context}: {unproved}");
        }
        assert_eq!(
            proof.not_proved.contains("strict Exact refusal"),
            label.ends_with("Exact"),
            "{context}: only the Exact rows add the strict refusal"
        );
        assert_eq!(
            proof.proved.contains("Exact is rounded as nearest-even"),
            label.ends_with("Exact"),
            "{context}"
        );
    }

    for (index, id) in [(11, "div"), (13, "rem"), (15, "mod")] {
        let row = &rows[index];
        let context = format!("division row {index}");
        assert_eq!(
            row.operation_ids,
            [format!("filament.op.integer.{id}")],
            "{context}"
        );
        assert_eq!(row.verdict, RowVerdict::NotTractable, "{context}");
        assert_proof(
            index,
            row,
            &context,
            &["FR-409-AC-11", "FR-409-AC-12", "TC-957"],
            &["filament-exact#179"],
            &["div_rem_post", "lemma_truncating"],
        );
        let proof = row.verus_proof.as_ref().unwrap();
        assert!(proof.not_proved.contains("IR-1561"), "{context}");
        assert!(proof.proved.contains("i128::MIN / -1"), "{context}");
    }

    let rational: [(usize, &[&str], &[&str]); 6] = [
        (
            60,
            &["filament.native.rational.from_i64_parts"],
            &[
                "row_from_i64_parts",
                "lemma_is_canonical_pair",
                "lemma_coprime",
            ],
        ),
        (
            69,
            &["filament.op.rational.eq"],
            &["row_equal_structural_is_cross_product"],
        ),
        (
            70,
            &["filament.op.rational.lt", "filament.op.rational.le"],
            &["row_order"],
        ),
        (
            71,
            &["filament.op.rational.add"],
            &["row_add", "lemma_form_i64", "lemma_reduce"],
        ),
        (
            72,
            &["filament.op.rational.sub"],
            &["row_subtract", "lemma_form_i64", "lemma_reduce"],
        ),
        (
            73,
            &["filament.op.rational.mul"],
            &["row_multiply", "lemma_form_i64", "lemma_reduce"],
        ),
    ];
    for (index, ids, theorems) in rational {
        let row = &rows[index];
        let context = format!("rational row {index}");
        assert_eq!(row.operation_ids, ids, "{context}");
        assert_eq!(row.verdict, RowVerdict::NotTractable, "{context}");
        let records: &[&str] = if index == 69 {
            &["FR-408-AC-13", "FR-408-AC-14", "TC-956", "FR-408-AC-15"]
        } else {
            &["FR-408-AC-13", "FR-408-AC-14", "TC-956"]
        };
        assert_proof(
            index,
            row,
            &context,
            records,
            &["filament-exact#175"],
            theorems,
        );
        let proof = row.verus_proof.as_ref().unwrap();
        assert!(proof.assumes.contains("Meter::charge_units"), "{context}");
        if matches!(index, 70..=73) {
            assert!(
                proof
                    .not_proved
                    .contains("Which requests a given Meter admits"),
                "{context}"
            );
        }
        // Equality: the production function is not proved in Verus; the Kani harness completes it.
        assert_eq!(
            proof.proved.contains("NOT proved in Verus"),
            index == 69,
            "{context}"
        );
    }
}

/// FR-056-AC-16 (IR-1562): the decimal rows carry the Verus verdict and no Kani measurement, state
/// the `POWERS_OF_TEN` assumption, and say the operation proof is a mathematical statement and not
/// equality with the executable owner route. They never refuse a clause.
#[trace("TC-070", "FR-056-AC-16")]
#[test]
fn tc_070_the_decimal_rows_state_the_proof_scope_and_never_refuse() {
    use filament_contract_codegen::RowVerdict;
    let table = general_scalar_table();
    let rows = table.rows();
    assert_eq!(rows.len(), 81);
    for (index, ids) in DECIMAL_ROWS {
        let row = &rows[index];
        let context = format!("decimal row {index}");
        assert_eq!(row.operation_ids, ids, "{context}");
        assert_eq!(row.route, IntegerRoute::Native, "{context}");
        assert_eq!(row.verdict, RowVerdict::VerusProved, "{context}");
        assert_eq!(row.max_operand_bits, 128, "{context}");
        assert_eq!(row.wall_seconds, None, "{context}");
        assert_eq!(row.peak_bytes, None, "{context}");
        let provenance = row.provenance.as_deref().expect("the record");
        for stated in [
            "never returned",
            "19 GiB or more",
            "16 GiB ceiling",
            "never refuses a clause",
            "needs its own not_tractable row",
            "IR-259",
        ] {
            assert!(provenance.contains(stated), "{context}: {stated}");
        }
        let proof = row.verus_proof.as_ref().expect("the proof");
        assert!(proof.assumes.contains("POWERS_OF_TEN"), "{context}");
        assert!(proof.assumes.contains("10^38"), "{context}");
        if index == 74 {
            assert_proof(
                index,
                row,
                &context,
                &["FR-402-AC-13", "FR-402-AC-14", "FR-402-AC-15", "TC-950"],
                &["filament-exact#186"],
                &[
                    "lemma_normalized",
                    "row_normalized",
                    "lemma_admits_normalized",
                    "row_from_bindings",
                ],
            );
            assert!(proof.not_proved.contains("read-out"), "{context}");
        } else {
            let theorems: &[&str] = if index == 75 {
                &[
                    "lemma_quotient_parts",
                    "lemma_divide_parts",
                    "lemma_late_refusals",
                    "lemma_round_units",
                    "lemma_rounds_unique",
                    "lemma_proxy_rounds",
                    "lemma_rounds_scale",
                    "lemma_scaled_means",
                    "lemma_quotient_means",
                    "lemma_admitted",
                    "lemma_strip_twos",
                    "lemma_strip_fives",
                    "lemma_loss_record",
                    "lemma_bits_of",
                    "lemma_digits_of",
                ]
            } else {
                &[
                    "lemma_compare_shifted",
                    "lemma_widening_mul",
                    "lemma_compare_magnitudes",
                    "lemma_order_values",
                    "lemma_bits_of",
                    "lemma_digits_of",
                ]
            };
            assert_proof(
                index,
                row,
                &context,
                &["FR-403-AC-15", "FR-403-AC-16", "TC-951"],
                &["filament-exact#188"],
                theorems,
            );
            assert!(
                proof
                    .not_proved
                    .contains("NOT equality with evaluate_decimal and order_numbers"),
                "{context}"
            );
            assert!(proof.not_proved.contains("FR-403-AC-11"), "{context}");
        }
        for id in ids.iter().filter(|id| id.starts_with("filament.op.")) {
            let features = ClauseFeatures::new(
                IntegerRoute::Native,
                vec![op_width(id, 128)],
                Vec::new(),
                None,
            );
            assert_eq!(table.decide(&features), Decision::Run, "{context}: {id}");
        }
    }
}

/// FR-056-AC-17 (IR-1562): the loader rejects a row that contradicts its verdict (a Verus verdict
/// without its proof or with a Kani measurement, a Kani verdict without a wall time) and a proof
/// with an unknown field.
#[trace("TC-070", "FR-056-AC-17")]
#[test]
fn tc_070_the_loader_rejects_rows_that_contradict_their_verdict() {
    let directory = TemporaryDirectory::new("ir1562-verdict-rows");
    let proof = json!({
        "records": ["FR-403-AC-15"],
        "changes": ["filament-exact#188"],
        "theorems": ["lemma_order_values"],
        "proved": "p",
        "not_proved": "n",
        "assumes": "a",
        "run": "r",
    });
    let mut proved = row_json(&[ADD], 128, "verus_proved");
    proved["wall_seconds"] = json!(null);
    proved["peak_bytes"] = json!(null);
    proved["verus_proof"] = proof.clone();
    let ok = write_table(&directory, "ok.json", &[proved.clone()]);
    assert_eq!(TractabilityTable::load(&ok).unwrap().rows().len(), 1);
    let features = ClauseFeatures::new(
        IntegerRoute::Native,
        vec![op_width(ADD, 128)],
        Vec::new(),
        None,
    );
    let mut native_proved = proved.clone();
    native_proved["route"] = json!("native");
    assert_eq!(
        table_of(&[native_proved]).decide(&features),
        Decision::Run,
        "a verus_proved row never refuses"
    );

    let mut without_proof = proved.clone();
    without_proof.as_object_mut().unwrap().remove("verus_proof");
    let mut with_wall = proved.clone();
    with_wall["wall_seconds"] = json!(1);
    let mut with_peak = proved.clone();
    with_peak["peak_bytes"] = json!(1);
    let mut kani_without_wall = row_json(&[ADD], 8, "not_tractable");
    kani_without_wall["wall_seconds"] = json!(null);
    let mut tractable_without_wall = row_json(&[ADD], 8, "tractable");
    tractable_without_wall["wall_seconds"] = json!(null);
    let mut extra_field = proved.clone();
    extra_field["verus_proof"]["tool"] = json!("x");
    for (name, bad) in [
        ("without-proof", without_proof),
        ("with-wall", with_wall),
        ("with-peak", with_peak),
        ("kani-without-wall", kani_without_wall),
        ("tractable-without-wall", tractable_without_wall),
        ("extra-field", extra_field),
    ] {
        let path = write_table(&directory, &format!("{name}.json"), &[bad]);
        assert!(
            matches!(
                TractabilityTable::load(&path),
                Err(TractabilityLoadError::MalformedRow { row: 0, .. })
            ),
            "{name}"
        );
    }
}

/// A request whose launcher and crate do not exist: any attempt to run it would be a different
/// refusal (`Tool` or `HarnessNotInCrate`), so a `NotTractable` refusal proves no launch.
fn unlaunchable<'a>(
    cancel: &'a filament_exact::Cancel,
    installation: &'a filament_contract_codegen::KaniInstallation,
    harness: filament_contract_codegen::KaniExecutableHarness<'a>,
    missing: &'a Path,
) -> filament_contract_codegen::KaniExecutionRequest<'a> {
    filament_contract_codegen::KaniExecutionRequest {
        cancel,
        installation,
        harness,
        crate_directory: missing,
        target_directory: missing,
        home_directory: None,
    }
}

#[trace("TC-070", "FR-056-AC-15")]
#[test]
fn tc_070_a_general_route_scalar_harness_is_refused_before_kani_with_its_row() {
    use filament_contract_codegen::{
        DecidedRunRefusal, execute_kani_obligation_decided, execute_kani_obligations_decided,
    };
    let table = general_scalar_table();
    let (harness, _) = super::kani_obligations::routed_scalar_increment();
    let cancel = filament_exact::Cancel::new();
    let installation = filament_contract_codegen::KaniInstallation::new("/nonexistent/cargo-kani");
    let missing = Path::new("/nonexistent/crate");
    let request = unlaunchable(&cancel, &installation, (&harness).into(), missing);

    let refusal = execute_kani_obligation_decided(&request, &table)
        .expect_err("the general route is a measured not-tractable row");
    let DecidedRunRefusal::NotTractable {
        harness_path,
        refusal,
    } = refusal
    else {
        panic!("expected NotTractable, got {refusal:?}");
    };
    assert_eq!(harness_path, harness.rust.path);
    let UnsupportedObligation::V2ClauseNotTractable {
        node_id,
        operation_identity,
        width_bits,
        route,
        row,
    } = *refusal
    else {
        panic!("the one refusal arm is V2ClauseNotTractable");
    };
    assert_eq!(node_id, harness.identity.node_id);
    assert_eq!(operation_identity, ADD);
    assert_eq!(operation_identity, harness.identity.operation_identity);
    assert_eq!(width_bits, 4, "Int[0, 9] is 4 bits");
    assert_eq!(route, IntegerRoute::General);
    assert_eq!(&*row, &general_scalar_table().rows()[0]);
    assert_eq!(row.operation_ids, [ADD]);
    assert_eq!(
        row.max_operand_bits, 2,
        "the smallest add width observed to time out"
    );
    assert_eq!(row.kani_version.as_deref(), Some("0.68.0"));
    assert_eq!(row.cbmc_version.as_deref(), Some("6.11.0"));
    assert_eq!(row.solver_version.as_deref(), Some("cadical-3.0.0"));
    assert_eq!(row.generator_version, GENERATOR_VERSION);
    assert_eq!(row.kernel_version, KERNEL_VERSION);

    // A batch is refused whole, before any process starts.
    let batch = execute_kani_obligations_decided(std::slice::from_ref(&request), &table);
    assert!(matches!(batch, Err(DecidedRunRefusal::NotTractable { .. })));

    // A mixed batch, the general harness second, is refused whole: the check does not stop at the
    // first member and a refused member does not leave the others to run.
    let (native, _) = super::kani_obligations::native_scalar_increment();
    let native_request = unlaunchable(&cancel, &installation, (&native).into(), missing);
    let mixed = [native_request, request];
    match execute_kani_obligations_decided(&mixed, &table) {
        Err(DecidedRunRefusal::NotTractable { harness_path, .. }) => {
            assert_eq!(harness_path, harness.rust.path);
        }
        other => panic!("a mixed batch is refused whole: {other:?}"),
    }
    // The refusal is an error value with a message.
    let message = execute_kani_obligations_decided(&mixed, &table)
        .err()
        .map(|refusal| refusal.to_string())
        .unwrap();
    assert!(
        message.contains(ADD) && message.contains("4 bits"),
        "{message}"
    );
}

/// FR-056-AC-18: a matching stale `not_tractable` measurement blocks the scalar launch without
/// changing the decider result, while stale rows with other verdicts do not block.
#[trace("TC-070", "FR-056-AC-18")]
#[test]
fn tc_070_stale_not_tractable_scalar_evidence_blocks_before_kani() {
    use filament_contract_codegen::{
        DecidedRunRefusal, KaniExecutionRefusal, execute_kani_obligation_decided,
        execute_kani_obligations_decided,
    };

    let (harness, _) = super::kani_obligations::routed_scalar_increment();
    let cancel = filament_exact::Cancel::new();
    let installation = filament_contract_codegen::KaniInstallation::new("/nonexistent/cargo-kani");
    let missing = Path::new("/nonexistent/crate");
    let request = unlaunchable(&cancel, &installation, (&harness).into(), missing);
    let current_features = features(vec![op_width(ADD, 4)]);

    for (name, mutate) in [
        (
            "generator version",
            Box::new(|row: &mut Value| row["generator_version"] = json!("0.0.0-stale"))
                as Box<dyn Fn(&mut Value)>,
        ),
        (
            "kernel version",
            Box::new(|row: &mut Value| row["kernel_version"] = json!(KERNEL_VERSION - 1))
                as Box<dyn Fn(&mut Value)>,
        ),
    ] {
        let mut row = row_json(&[ADD], 2, "not_tractable");
        mutate(&mut row);
        let table = table_of(&[row.clone()]);
        assert_eq!(table.decide(&current_features), Decision::Run, "{name}");

        let refusal = execute_kani_obligation_decided(&request, &table)
            .expect_err("stale negative evidence blocks launch");
        let DecidedRunRefusal::StaleEvidence {
            harness_path,
            evidence,
            current_generator_version,
            current_kernel_version,
        } = refusal
        else {
            panic!("expected stale evidence refusal for {name}, got {refusal:?}");
        };
        assert_eq!(harness_path, harness.rust.path);
        assert_eq!(evidence.reason.operation_id, ADD);
        assert_eq!(evidence.reason.width_bits, 4);
        assert_eq!(*evidence.evidence_row, table.rows()[0]);
        assert_eq!(
            evidence.evidence_row.generator_version,
            row["generator_version"].as_str().unwrap()
        );
        assert_eq!(
            evidence.evidence_row.kernel_version,
            u32::try_from(row["kernel_version"].as_u64().unwrap()).unwrap()
        );
        assert_eq!(current_generator_version, GENERATOR_VERSION);
        assert_eq!(current_kernel_version, KERNEL_VERSION);

        let batch = execute_kani_obligations_decided(std::slice::from_ref(&request), &table);
        assert!(
            matches!(batch, Err(DecidedRunRefusal::StaleEvidence { .. })),
            "{name}"
        );
    }

    // Put an executable, crate-valid native-route member first, followed by stale general-route
    // evidence. The marker makes a process launch observable even though the fake launcher exits
    // immediately; whole-batch preflight must refuse before touching it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let (native, _) = super::kani_obligations::native_scalar_increment();
        let mut stale_row = row_json(&[ADD], 2, "not_tractable");
        stale_row["kernel_version"] = json!(KERNEL_VERSION - 1);
        let table = table_of(&[stale_row]);
        let scratch = crate::scratch_crate::TemporaryDirectory::new("fr056-stale-batch-preflight");
        let crate_directory = scratch.path.join("native-crate");
        let source_directory = crate_directory.join("src");
        let target_directory = scratch.path.join("target");
        fs::create_dir_all(&source_directory).unwrap();
        fs::create_dir_all(&target_directory).unwrap();
        fs::write(
            crate_directory.join("Cargo.toml"),
            "[package]\nname = \"native_harness\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(source_directory.join("lib.rs"), &native.rust.contents).unwrap();

        let marker = scratch.path.join("launched");
        let launcher = scratch.path.join("fake-cargo-kani");
        fs::write(
            &launcher,
            format!("#!/bin/sh\nprintf x >> '{}'\nexit 0\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
        let installation = filament_contract_codegen::KaniInstallation::new(&launcher);
        let cancel = filament_exact::Cancel::new();
        let first_runnable = filament_contract_codegen::KaniExecutionRequest {
            cancel: &cancel,
            installation: &installation,
            harness: (&native).into(),
            crate_directory: &crate_directory,
            target_directory: &target_directory,
            home_directory: None,
        };
        let later_stale = unlaunchable(&cancel, &installation, (&harness).into(), missing);

        match execute_kani_obligations_decided(&[first_runnable, later_stale], &table) {
            Err(DecidedRunRefusal::StaleEvidence { harness_path, .. }) => {
                assert_eq!(harness_path, harness.rust.path);
            }
            other => panic!("later stale member must refuse before any launch: {other:?}"),
        }
        assert!(!marker.exists(), "the earlier runnable member was launched");
    }

    let mut stale_tractable = row_json(&[ADD], 2, "tractable");
    stale_tractable["kernel_version"] = json!(KERNEL_VERSION - 1);
    let mut stale_proved = row_json(&[ADD], 2, "verus_proved");
    stale_proved["kernel_version"] = json!(KERNEL_VERSION - 1);
    stale_proved["wall_seconds"] = Value::Null;
    stale_proved["peak_bytes"] = Value::Null;
    stale_proved["verus_proof"] = json!({
        "records": ["FR-056-AC-18", "TC-070"],
        "changes": ["test-only historical fixture"],
        "theorems": ["fixture-control"],
        "proved": "fixture control only",
        "not_proved": "Kani tractability",
        "assumes": "valid row fixture",
        "run": "host test fixture"
    });

    for (name, row) in [
        ("stale tractable", stale_tractable),
        ("stale verus_proved", stale_proved),
    ] {
        let table = table_of(&[row]);
        assert!(
            matches!(
                execute_kani_obligation_decided(&request, &table),
                Err(DecidedRunRefusal::Execution(
                    KaniExecutionRefusal::HarnessNotInCrate { .. } | KaniExecutionRefusal::Tool(_)
                ))
            ),
            "{name} rows do not block execution at the stale-evidence boundary"
        );
    }

    let mut wrong_route = row_json(&[ADD], 2, "not_tractable");
    wrong_route["route"] = json!("native");
    let mut wrong_operation = row_json(&["filament.op.integer.sub"], 2, "not_tractable");
    wrong_operation["kernel_version"] = json!(KERNEL_VERSION - 1);
    let mut too_wide = row_json(&[ADD], 5, "not_tractable");
    too_wide["kernel_version"] = json!(KERNEL_VERSION - 1);
    for (name, row) in [
        ("other route", wrong_route),
        ("other operation", wrong_operation),
        ("row wider than harness", too_wide),
    ] {
        let table = table_of(&[row]);
        assert!(
            matches!(
                execute_kani_obligation_decided(&request, &table),
                Err(DecidedRunRefusal::Execution(
                    KaniExecutionRefusal::HarnessNotInCrate { .. } | KaniExecutionRefusal::Tool(_)
                ))
            ),
            "{name} rows do not match the harness"
        );
    }

    let mut broader = row_json(&[ADD], 3, "not_tractable");
    broader["kernel_version"] = json!(KERNEL_VERSION - 1);
    let mut narrow = row_json(&[ADD], 2, "not_tractable");
    narrow["kernel_version"] = json!(KERNEL_VERSION - 1);
    let table = table_of(&[broader, narrow.clone()]);
    let DecidedRunRefusal::StaleEvidence { evidence, .. } =
        execute_kani_obligation_decided(&request, &table)
            .expect_err("matching stale evidence blocks launch")
    else {
        panic!("expected stale evidence to block launch");
    };
    assert_eq!(evidence.evidence_row.max_operand_bits, 2);
    assert_eq!(
        evidence.evidence_row.generator_version,
        narrow["generator_version"].as_str().unwrap()
    );
}

#[trace("TC-070", "FR-056-AC-15")]
#[test]
fn tc_070_native_route_and_v2_clause_features_are_not_refused_by_the_general_row() {
    use filament_contract_codegen::{
        DecidedRunRefusal, KaniExecutionRefusal, execute_kani_obligation_decided,
    };
    // Route and width matching need current rows; historical shipped measurements can be
    // stale under FR-056-AC-7 after a kernel version move.
    let table = table_of(&[
        row_json(&[ADD], 2, "not_tractable"),
        row_json(&["filament.op.integer.sub"], 4, "not_tractable"),
    ]);
    let (native, _) = super::kani_obligations::native_scalar_increment();
    let cancel = filament_exact::Cancel::new();
    let installation = filament_contract_codegen::KaniInstallation::new("/nonexistent/cargo-kani");
    let missing = Path::new("/nonexistent/crate");
    let request = unlaunchable(&cancel, &installation, (&native).into(), missing);
    // The decider lets the native harness through: the run proceeds to its own refusals.
    assert!(matches!(
        execute_kani_obligation_decided(&request, &table),
        Err(DecidedRunRefusal::Execution(
            KaniExecutionRefusal::HarnessNotInCrate { .. } | KaniExecutionRefusal::Tool(_)
        ))
    ));

    // The same operation at the same width on the native route matches no general row.
    let general = features(vec![op_width(ADD, 4)]);
    assert!(matches!(table.decide(&general), Decision::Refuse { .. }));
    let native_features = features_on(IntegerRoute::Native, vec![op_width(ADD, 4)]);
    assert!(matches!(table.decide(&native_features), Decision::Run));
    // The add row starts at the smallest width observed to time out, 2 bits (IR-1530 probe,
    // `x + 1` over `Int[2, 2]`, and 3 bits from the driver's `Int[4, 4]` run); narrower is
    // unmeasured and runs.
    for bits in [2, 3, 4] {
        assert!(
            matches!(
                table.decide(&features(vec![op_width(ADD, bits)])),
                Decision::Refuse { .. }
            ),
            "add at {bits} bits"
        );
        assert!(
            matches!(
                table.decide(&features_on(
                    IntegerRoute::Native,
                    vec![op_width(ADD, bits)]
                )),
                Decision::Run
            ),
            "native add at {bits} bits"
        );
    }
    assert!(matches!(
        table.decide(&features(vec![op_width(ADD, 1)])),
        Decision::Run
    ));
    // Subtraction is measured at 4 bits only: 3 bits runs.
    let sub = |bits| features(vec![op_width("filament.op.integer.sub", bits)]);
    assert!(matches!(table.decide(&sub(3)), Decision::Run));
    assert!(matches!(table.decide(&sub(4)), Decision::Refuse { .. }));
}

/// A decider that records the features it is given and always runs.
struct Recording(std::cell::RefCell<Vec<ClauseFeatures>>);

impl TractabilityDecider for Recording {
    fn decide(&self, features: &ClauseFeatures) -> Decision {
        self.0.borrow_mut().push(features.clone());
        Decision::Run
    }
}

/// FR-056-AC-2 (route): negotiating `other * offset + 3 <= 100` on each route hands the decider
/// features whose route is that route, with the same propagated widths; a fixed route fails.
#[trace("FR-056-AC-2", "TC-070")]
#[test]
fn tc_070_the_decider_receives_the_negotiation_route() {
    let seen = |route: IntegerRoute| {
        let (package, clause) = package(1 << 9, 1 << 9, "other * offset + 3 <= 100");
        let claim = crate::common::v2_claim::claim_for(&package, &clause);
        let recording = Recording(std::cell::RefCell::new(Vec::new()));
        filament_contract_codegen::negotiate_kani_obligations_with_decider(
            crate::generation_context::generation_context!(),
            &request(&[item(&package, &clause, &claim)]),
            &recording,
            route,
        )
        .expect("negotiates");
        recording.0.into_inner()
    };
    let general = seen(IntegerRoute::General);
    let native = seen(IntegerRoute::Native);
    let [general] = general.as_slice() else {
        panic!("one decision on the general route: {general:?}");
    };
    let [native] = native.as_slice() else {
        panic!("one decision on the native route: {native:?}");
    };
    assert_eq!(general.route, IntegerRoute::General);
    assert_eq!(native.route, IntegerRoute::Native);
    assert_eq!(general.operations, native.operations);
    assert!(
        general
            .operations
            .iter()
            .any(|operation| operation.operation_id == MUL)
    );
}

/// FR-056-AC-14 (decider level): rows match only features of their own route, in both
/// directions, a `tractable` row never refuses, the report names the route and a native row at a
/// smaller bound does not take precedence on the general route.
#[trace("FR-056-AC-14", "TC-070")]
#[test]
fn tc_070_rows_match_only_their_own_route() {
    let row = |route: &str, bits: u32, verdict: &str| {
        let mut row = row_json(&[ADD], bits, verdict);
        row["route"] = json!(route);
        row
    };
    for (row_route, clause_route, other) in [
        ("general", IntegerRoute::General, IntegerRoute::Native),
        ("native", IntegerRoute::Native, IntegerRoute::General),
    ] {
        let table = table_of(&[row(row_route, 8, "not_tractable")]);
        let same = features_on(clause_route, vec![op_width(ADD, 8)]);
        let Decision::Refuse { evidence_row, .. } = table.decide(&same) else {
            panic!("a same-route row refuses");
        };
        assert_eq!(evidence_row.route, clause_route);
        let across = features_on(other, vec![op_width(ADD, 8)]);
        assert!(matches!(table.decide(&across), Decision::Run));
        let tractable = table_of(&[row(row_route, 8, "tractable")]);
        assert!(matches!(tractable.decide(&same), Decision::Run));
    }
    let table = table_of(&[
        row("native", 2, "not_tractable"),
        row("general", 8, "not_tractable"),
    ]);
    let Decision::Refuse { evidence_row, .. } = table.decide(&features(vec![op_width(ADD, 8)]))
    else {
        panic!("the general row refuses");
    };
    assert_eq!(evidence_row.max_operand_bits, 8);
}

/// FR-056-AC-3 (route): a row or features without a `route` key, or with another value, are
/// malformed; there is no default route.
#[trace("FR-056-AC-3", "TC-070")]
#[test]
fn tc_070_a_missing_or_unknown_route_is_malformed() {
    let directory = TemporaryDirectory::new("tc070-route");
    for (index, mutate) in [None, Some("other")].into_iter().enumerate() {
        let mut bad = row_json(&[ADD], 8, "not_tractable");
        match mutate {
            None => {
                bad.as_object_mut().unwrap().remove("route");
            }
            Some(value) => bad["route"] = json!(value),
        }
        let path = write_table(
            &directory,
            &format!("route-{index}.json"),
            &[row_json(&[ADD], 8, "tractable"), bad],
        );
        assert!(matches!(
            TractabilityTable::load(&path),
            Err(TractabilityLoadError::MalformedRow { row: 1, .. })
        ));
    }
    let mut feature = serde_json::to_value(features(vec![op_width(ADD, 8)])).unwrap();
    assert_eq!(feature["route"], json!("general"));
    feature.as_object_mut().unwrap().remove("route");
    assert!(serde_json::from_value::<ClauseFeatures>(feature).is_err());
}

/// The features the decider computes for `condition` over `other` and `offset`, both
/// `Int[0, 2^operand_bits - 1]` (`operand_bits` unsigned bits, FR-056 Terms).
fn probe_features(condition: &str, operand_bits: u32) -> ClauseFeatures {
    let upper = (1_i64 << operand_bits) - 1;
    let (package, clause) = package(upper, upper, condition);
    let oracle = generate_v2_clause_native_oracle(&package, &clause).expect("native oracle");
    ClauseFeatures::new(
        IntegerRoute::General,
        derive_v2_clause_operation_widths(&package, &clause)
            .expect("widths")
            .into_iter()
            .map(|(operation_id, bits)| OperationWidth {
                operation_id,
                bits,
                divisor_constant: None,
                division_profile: None,
            })
            .collect(),
        oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| InputBound {
                lower: input.lower,
                upper: input.upper,
                boolean: input.boolean,
            })
            .collect(),
        None,
    )
}

/// The features the decider computes on `route` for the AC-10 native probe clause of `op` at
/// `operand_bits`, built from the one definition the probe measures.
fn native_probe_features(op: NativeOp, operand_bits: u32, route: IntegerRoute) -> ClauseFeatures {
    let (package, clause) = native_probe_clause(op, operand_bits);
    let oracle = generate_v2_clause_native_oracle(&package, &clause).expect("native oracle");
    ClauseFeatures::new(
        route,
        derive_v2_clause_operation_widths(&package, &clause)
            .expect("widths")
            .into_iter()
            .map(|(operation_id, bits)| OperationWidth {
                operation_id,
                bits,
                divisor_constant: None,
                division_profile: None,
            })
            .collect(),
        oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| InputBound {
                lower: input.lower,
                upper: input.upper,
                boolean: input.boolean,
            })
            .collect(),
        None,
    )
}

/// The native-route probe rows carry exactly the features the decider computes, are measured
/// `verified`, and the shipped general-route table does not refuse them (FR-056-AC-10, AC-14).
#[trace("FR-056-AC-10", "TC-070")]
#[test]
fn tc_070_the_native_probe_rows_carry_the_decider_features_and_are_not_refused() {
    let corpus = load_corpus(&fixture_path("corpus.json"));
    let table = TractabilityTable::load(&fixture_path("table.json")).expect("the measured table");
    for op in NativeOp::ALL {
        for bits in IR1526_NATIVE_WIDTHS {
            let id = format!("ir1526-native-{}-{bits}bit-operands", op.corpus_name());
            let row = corpus.iter().find(|row| row.id == id).expect(&id);
            assert!(matches!(row.ground_truth, GroundTruth::Verified), "{id}");
            assert!(row.wall_seconds.is_some(), "{id} was measured");
            let mut computed = native_probe_features(op, bits, IntegerRoute::Native);
            computed.generator_version = row.features.generator_version.clone();
            computed.kernel_version = row.features.kernel_version;
            assert_eq!(row.features, computed, "{id}");
            assert_eq!(
                table.decide(&row.features),
                Decision::Run,
                "{id}: a general-route row does not refuse a native clause"
            );
            // A lookup that ignored the route would refuse the verified native rows from 15 bits:
            // the same features on the general route are refused there and run at 10 bits, where
            // only the chain's 20-bit add is wide enough to match.
            let mut on_general = computed;
            on_general.route = IntegerRoute::General;
            let refused = matches!(table.decide(&on_general), Decision::Refuse { .. });
            let expected = bits >= 15 || matches!(op, NativeOp::Chain);
            assert_eq!(
                refused, expected,
                "{id}: the same clause on the general route"
            );
        }
    }
}

/// The probe rows of the shipped corpus carry exactly the features the decider computes, at the
/// generator and kernel versions the probe ran against (which the row records, so that scoring
/// does not depend on the current crate version).
#[trace("FR-056-AC-10", "TC-070")]
#[test]
fn tc_070_the_probe_corpus_rows_carry_the_decider_features() {
    let corpus = load_corpus(&fixture_path("corpus.json"));
    for bits in [15, 23, 31] {
        let id = format!("ir1526-wide-multiply-{bits}bit-operands");
        let row = corpus.iter().find(|row| row.id == id).expect(&id);
        assert!(matches!(row.ground_truth, GroundTruth::TimedOut), "{id}");
        let mut computed = probe_features("other * offset + 3 <= 100", bits);
        computed.generator_version = row.features.generator_version.clone();
        computed.kernel_version = row.features.kernel_version;
        assert_eq!(row.features, computed, "{id}");
        assert_eq!(
            row.features.operations[0].bits,
            Some(bits),
            "{id}: mul width"
        );
    }
    // The add control holds no multiply.
    let id = "ir1526-wide-add-15bit-operands";
    let row = corpus.iter().find(|row| row.id == id).expect(id);
    assert!(
        matches!(row.ground_truth, GroundTruth::MemoryExhausted),
        "{id}"
    );
    let mut computed = probe_features("other + offset <= 100", 15);
    computed.generator_version = row.features.generator_version.clone();
    computed.kernel_version = row.features.kernel_version;
    assert_eq!(row.features, computed, "{id}");
    assert!(
        row.features
            .operations
            .iter()
            .all(|op| op.operation_id != MUL)
    );
}
