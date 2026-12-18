//! Checked invariant selection before expanding preservation over its operations.

use super::*;
use crate::kani::generate::typed_value::{AdmittedTypedValue, AdmittedTypedValueKind};
use crate::oracle::clause::{ClauseOracleInput, ClauseOracleStateField, V2ClauseDescriptor};

#[implements("FR-015-AC-181", "FR-015-AC-189")]
pub(super) fn lower(
    view: &ClauseGraphView<'_>,
    clause: &CheckedNodeId,
    claim: &V2ClauseObligationClaim,
    typed_values: &[AdmittedTypedValue],
    decider: &dyn TractabilityDecider,
) -> Result<LoweredV2Clause, ClauseLoweringError> {
    let refusal = || UnsupportedObligation::V2ClauseConditionNotRendered {
        node_id: clause.clone(),
    };
    let enums = typed_values
        .iter()
        .filter_map(|value| match value.kind() {
            AdmittedTypedValueKind::Enum(domain) => {
                Some((domain.declaration().clone(), domain.shape().clone()))
            }
            _ => None,
        })
        .collect();
    let condition = crate::core::ir::clause::read_clause_with_enums(clause, view, &enums)
        .ok_or_else(refusal)?;
    let inputs = condition
        .inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let declaration = input.declaring_node_id.clone().ok_or_else(refusal)?;
            Ok(ClauseOracleInput {
                name: format!("invariant_operand_{index}"),
                declared_name: input.name.clone(),
                state_field: Some(ClauseOracleStateField {
                    declaring_node_id: declaration,
                    field_name: input.name.clone(),
                }),
                boolean: input.boolean,
                lower: input.lower,
                upper: input.upper,
            })
        })
        .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
    refuse_clause_features(clause, &inputs, Vec::new(), IntegerRoute::Native, decider)?;
    let package = ContractSourceV1 {
        name: view.package().name().into(),
        lock: view.package().lock().clone(),
    };
    let kind = ObligationKind::Invariant;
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
            source: String::new(),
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
        native_expectation: None,
        function_helpers: String::new(),
        function_unwind: None,
        arithmetic: Vec::new(),
        argument_groups: Vec::new(),
        result_union: None,
        symbolic_name: None,
        result_postcondition: None,
        state_postcondition: None,
        obligation: claim.obligation.clone(),
        linked: None,
        preservation: None,
        link_refusal: None,
        module_symbol,
        harness_symbol: "prove_clause".to_owned(),
    })
}
