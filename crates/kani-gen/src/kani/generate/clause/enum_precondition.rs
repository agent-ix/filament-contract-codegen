//! Native precondition covers over admitted enum-valued inputs.

use super::*;
use crate::kani::generate::typed_value::{
    AdmittedTypedValue, AdmittedTypedValueKind, TypedValueSlot,
};
use crate::oracle::clause::{ClauseOracleInput, ClauseOracleStateField, V2ClauseDescriptor};

#[implements("FR-015-AC-181", "FR-015-AC-189", "FR-049-AC-12")]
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
    let enum_shapes = typed_values
        .iter()
        .filter_map(|value| match value.kind() {
            AdmittedTypedValueKind::Enum(domain) => {
                Some((domain.declaration().clone(), domain.shape().clone()))
            }
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let condition = crate::core::ir::clause::read_clause_with_enums(clause, view, &enum_shapes)
        .ok_or_else(refusal)?;
    // The native clause cover currently stores draws as i64. Until its ABI carries a
    // distinct bool draw, do not emit a Rust expression whose checked Boolean input is
    // represented by that integer ABI.
    if !native_inputs_have_supported_types(&condition.inputs) {
        return Err(refusal().into());
    }
    let mut inputs = Vec::with_capacity(condition.inputs.len());
    for input in &condition.inputs {
        let (name, state_field, slot_domain) = match input.side {
            ClauseInputSide::Current => {
                let declaration = input.declaring_node_id.as_ref().ok_or_else(refusal)?;
                let domain = typed_values.iter().find_map(|value| {
                    let (
                        TypedValueSlot::Field {
                            declaration: owner,
                            name,
                        },
                        AdmittedTypedValueKind::Enum(domain),
                    ) = (value.slot(), value.kind())
                    else {
                        return None;
                    };
                    (owner == declaration && name == &input.name).then_some(domain.as_ref())
                });
                (
                    format!("current_{}", input.name),
                    Some(ClauseOracleStateField {
                        declaring_node_id: declaration.clone(),
                        field_name: input.name.clone(),
                    }),
                    domain,
                )
            }
            ClauseInputSide::Parameter => {
                let domain = typed_values.iter().find_map(|value| {
                    let (
                        TypedValueSlot::Parameter { name, .. },
                        AdmittedTypedValueKind::Enum(domain),
                    ) = (value.slot(), value.kind())
                    else {
                        return None;
                    };
                    (name == &input.name).then_some(domain.as_ref())
                });
                (format!("parameter_{}", input.name), None, domain)
            }
            ClauseInputSide::Pre | ClauseInputSide::Result => return Err(refusal().into()),
        };
        let (lower, upper) = slot_domain.map_or((input.lower, input.upper), |domain| {
            let (lower, upper) = domain.rank_bounds();
            (i128::from(lower), i128::from(upper))
        });
        if input.leaf != ClauseLeaf::Whole || lower > upper {
            return Err(refusal().into());
        }
        inputs.push(ClauseOracleInput {
            name: name.clone(),
            declared_name: input.name.clone(),
            state_field,
            boolean: input.boolean,
            lower,
            upper,
        });
    }
    let bindings = condition
        .inputs
        .iter()
        .zip(&inputs)
        .map(|(input, lowered)| {
            let enumeration = typed_values.iter().find_map(|value| {
                let (slot, AdmittedTypedValueKind::Enum(domain)) = (value.slot(), value.kind())
                else {
                    return None;
                };
                match (slot, input.side) {
                    (TypedValueSlot::Field { declaration, name }, ClauseInputSide::Current)
                        if input.declaring_node_id.as_ref() == Some(declaration)
                            && input.name == *name =>
                    {
                        Some(domain.as_ref())
                    }
                    (TypedValueSlot::Parameter { name, .. }, ClauseInputSide::Parameter)
                        if input.name == *name =>
                    {
                        Some(domain.as_ref())
                    }
                    _ => None,
                }
            });
            NativeBinding {
                side: input.side,
                name: &input.name,
                leaf: input.leaf.clone(),
                symbolic: &lowered.name,
                enumeration,
            }
        })
        .collect::<Vec<_>>();
    let mut arithmetic = Vec::new();
    let mut overflow = None;
    let mut helpers = FunctionHelpers::default();
    helpers.source.insert(
        (clause.package.to_string(), clause.clone()),
        (
            "enum_comparisons".to_owned(),
            super::super::enum_value::enum_comparison_helper(),
        ),
    );
    let expectation = native_term_with_view_and_helpers(
        &condition.term,
        &bindings,
        &[],
        &mut arithmetic,
        &mut overflow,
        Some(view),
        Some(clause),
        &mut helpers,
    )
    .and_then(NativeTerm::boolean)
    .ok_or_else(|| {
        overflow.map_or_else(refusal, |operation_identity| {
            UnsupportedObligation::NativeIntegerIntermediateOverflow {
                node_id: clause.clone(),
                operation_identity,
            }
        })
    })?;
    refuse_clause_features(clause, &inputs, Vec::new(), IntegerRoute::Native, decider)?;
    let package = ContractSourceV1 {
        name: view.package().name().into(),
        lock: view.package().lock().clone(),
    };
    let kind = ObligationKind::Precondition;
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
        result_postcondition: None,
        state_postcondition: None,
        obligation: claim.obligation.clone(),
        linked: None,
        preservation: None,
        link_refusal: None,
        module_symbol,
        harness_symbol: "cover_precondition".to_owned(),
    })
}

fn native_inputs_have_supported_types(inputs: &[ClauseInput]) -> bool {
    !inputs.iter().any(|input| input.boolean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-015-AC-189")]
    #[test]
    fn mixed_boolean_and_enum_native_cover_inputs_are_refused() {
        let input = |name: &str, boolean| ClauseInput {
            name: name.to_owned(),
            leaf: ClauseLeaf::Whole,
            side: ClauseInputSide::Parameter,
            declaring_node_id: None,
            boolean,
            lower: 0,
            upper: 1,
        };
        assert!(native_inputs_have_supported_types(&[input(
            "enum_rank",
            false
        )]));
        assert!(!native_inputs_have_supported_types(&[
            input("enum_rank", false),
            input("enabled", true),
        ]));
    }
}
