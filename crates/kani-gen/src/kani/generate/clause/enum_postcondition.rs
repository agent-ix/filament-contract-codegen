//! Native state-reading postconditions over admitted enum ABI slots.

use super::*;
use crate::kani::generate::typed_value::AdmittedTypedValue;
use crate::oracle::clause::{
    interval_bits, ClauseOracleInput, ClauseOracleStateField, V2ClauseDescriptor,
};

#[implements("FR-015-AC-181", "FR-015-AC-189")]
pub(super) fn lower<'a>(
    view: &ClauseGraphView<'a>,
    clause: &CheckedNodeId,
    claim: &V2ClauseObligationClaim,
    typed_values: &[AdmittedTypedValue],
    siblings: &[CheckedNodeId],
    decider: &dyn TractabilityDecider,
    census: impl FnOnce(
        &'a CheckedPackageV2,
        &CheckedNodeId,
    ) -> Result<
        Result<CheckedModelOperations<'a>, CheckedOperationReadError>,
        CheckedTraversalBudgetError,
    >,
) -> Result<LoweredV2Clause, ClauseLoweringError> {
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: clause.clone(),
    };
    let signature = read_postcondition_signature(view, clause, typed_values, true, census)?;
    let condition =
        crate::core::ir::clause::read_clause_with_enums(clause, view, &signature.enum_shapes())
            .ok_or_else(refusal)?;
    let mut helpers = FunctionHelpers::default();
    let (state_postcondition, expectation, arithmetic) = read_state_postcondition(
        view,
        clause,
        &condition,
        &signature,
        siblings,
        (&[], None),
        &mut helpers,
    )?;
    let inputs = condition
        .inputs
        .iter()
        .enumerate()
        .map(|(index, input)| ClauseOracleInput {
            name: format!("typed_operand_{index}"),
            declared_name: input.name.clone(),
            state_field: input
                .declaring_node_id
                .as_ref()
                .map(|declaring| ClauseOracleStateField {
                    declaring_node_id: declaring.clone(),
                    field_name: input.name.clone(),
                }),
            boolean: input.boolean,
            lower: input.lower,
            upper: input.upper,
        })
        .collect::<Vec<_>>();
    let operations = arithmetic
        .iter()
        .filter_map(|probe| {
            Some(OperationWidth {
                operation_id: probe.operation_identity.clone(),
                bits: Some(
                    probe
                        .operand_bounds
                        .iter()
                        .map(|(lower, upper)| interval_bits(*lower, *upper))
                        .max()?,
                ),
                divisor_constant: None,
                division_profile: None,
            })
        })
        .collect();
    refuse_clause_features(clause, &inputs, operations, IntegerRoute::Native, decider)?;
    let package = ContractSourceV1 {
        name: view.package().name().into(),
        lock: view.package().lock().clone(),
    };
    let kind = ObligationKind::Postcondition;
    let (module_identity, module_symbol) = clause_module_identity(&package, clause, claim, kind)?;
    Ok(LoweredV2Clause {
        dependencies: Vec::new(),
        typed_values: typed_values
            .iter()
            .map(AdmittedTypedValue::identity)
            .collect(),
        module_identity,
        package,
        node_id: clause.clone(),
        kind,
        oracle: V2ClauseOracle {
            native_integer_selection: None,
            provenance: crate::oracle::scalar::OperationProvenance::IrConfirmed,
            source: super::super::enum_value::enum_comparison_helper(),
            descriptor: V2ClauseDescriptor {
                node_id: clause.clone(),
                condition_node_id: condition.condition_node_id,
                inputs,
                operation_identities: Vec::new(),
                expected_consequents: 0,
            },
            source_map: Vec::new(),
        },
        native_integer: true,
        native_expectation: Some(expectation),
        function_helpers: helpers.rendered_source(),
        function_unwind: helpers.recursion_unwind,
        arithmetic,
        argument_groups: Vec::new(),
        result_union: None,
        symbolic_name: None,
        result_postcondition: Some(signature),
        state_postcondition: Some(state_postcondition),
        obligation: claim.obligation.clone(),
        linked: None,
        preservation: None,
        link_refusal: None,
        module_symbol,
        harness_symbol: "prove_clause".to_owned(),
    })
}
