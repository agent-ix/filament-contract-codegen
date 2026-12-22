//! Public source-to-clause agreement for integer comparisons and literals.

use filament_contract_codegen::generate_v2_clause_oracle as generate_v2_clause_oracle_owned;
use filament_contract_model::CheckedNodeId;
use ix_trace_rs::trace;

use crate::kani_obligations_state_frame::native_twin::Twin;

fn generate(
    package: &filament_contract_model::CheckedPackageV2,
    clause: &CheckedNodeId,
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
    generate_v2_clause_oracle_owned(package, clause, &bounds, &storage)
}

#[trace("TC-024", "FR-014-AC-53", "FR-014-AC-54")]
#[test]
fn public_integer_literals_keep_their_source_operator_and_literal_shape() {
    let cases = [
        ("self.balance = 5", "filament.op.integer.eq", "5_i64"),
        ("self.balance != 5", "filament.op.integer.ne", "5_i64"),
        ("self.balance < 5", "filament.op.integer.lt", "5_i64"),
        ("self.balance <= 5", "filament.op.integer.le", "5_i64"),
        ("self.balance > 5", "filament.op.integer.gt", "5_i64"),
        ("self.balance >= 5", "filament.op.integer.ge", "5_i64"),
        (
            "self.balance < 9223372036854775808",
            "filament.op.integer.lt",
            "\"9223372036854775808\".parse().map_err(|_| ClauseStop::InvalidConstant)",
        ),
        (
            "self.balance >= -9223372036854775808",
            "filament.op.integer.ge",
            "IntegerArithmetic::Negate",
        ),
    ];

    for (condition, operation, literal_shape) in cases {
        let (package, clause) =
            Twin::with_balance_condition(condition).emitted_package("BalanceNeverDrops");
        let generated =
            generate(&package, &clause).unwrap_or_else(|error| panic!("{condition}: {error:?}"));
        assert_eq!(generated.descriptor.node_id, clause, "{condition}");
        assert!(
            generated
                .descriptor
                .operation_identities
                .iter()
                .any(|identity| identity == operation),
            "the source operator is retained: {condition}"
        );
        assert!(
            generated.source.contains(literal_shape),
            "the literal keeps its admitted representation: {condition}"
        );
        assert_eq!(
            generated,
            generate(&package, &clause).unwrap_or_else(|error| panic!("{condition}: {error:?}")),
            "generation is independent of prior sibling requests: {condition}"
        );
    }
}
