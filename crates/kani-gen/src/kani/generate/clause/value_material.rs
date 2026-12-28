// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shared input material for the existing checked value-clause evaluator.

use filament_codegen_core::core::proof_material::{
    function_scalar_inputs, Occurrence, ScalarInputFailure,
};
use filament_exact::{Bounds, StorageBudget};
use ix_trace_rs::implements;

use super::{
    not_rendered, CheckedNodeId, CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageV2,
    Domain, PhysicalSlots, V2ClauseOracle, ValueClauseDecimalParameter, ValueClauseReadError,
};

/// Join the checked callable's original declaration to the existing ordered Rust ABI.
/// This path is selected after the legacy checked evaluator has accepted the exact body.
#[implements("FR-060-AC-6", "FR-060-AC-7")]
pub(super) fn bind(
    package: &CheckedPackageV2,
    declaration: &CheckedNodeId,
    root: &CheckedNodeId,
    parameters: &[CheckedNodeId],
    oracle: &V2ClauseOracle,
    decimals: &[ValueClauseDecimalParameter],
    (bounds, storage): (&Bounds, &StorageBudget),
) -> Result<PhysicalSlots, ValueClauseReadError> {
    let refuse = || ValueClauseReadError::Unsupported(not_rendered(root));
    let mut original = None;
    for entry in package.source_map() {
        bounds.poll().map_err(ValueClauseReadError::Stopped)?;
        if &entry.node_id == declaration && entry.role == CheckedOccurrenceRole::Declaration {
            let site = CheckedOccurrence {
                role: entry.role.clone(),
                ordinal: entry.ordinal,
            };
            if original.is_some() {
                return Err(refuse());
            }
            original =
                Some(Occurrence::from_checked(package, declaration, &site).ok_or_else(refuse)?);
        }
    }
    let original = original.ok_or_else(refuse)?;
    let draws =
        function_scalar_inputs(original, bounds, storage).map_err(|failure| match failure {
            ScalarInputFailure::Unsupported => refuse(),
            ScalarInputFailure::Stopped(stop) => ValueClauseReadError::Stopped(stop),
        })?;
    let inputs = &oracle.descriptor.inputs;
    let lanes = draws.slots().lanes();
    if inputs.len() != lanes.len() || decimals.len() != draws.decimals().len() {
        return Err(refuse());
    }
    for (input, lane) in inputs.iter().zip(lanes) {
        bounds.poll().map_err(ValueClauseReadError::Stopped)?;
        let agrees = match lane.domain {
            Domain::Boolean => input.boolean && input.lower == 0 && input.upper == 1,
            Domain::Signed { minimum, maximum } => {
                !input.boolean && (input.lower, input.upper) == (minimum.into(), maximum.into())
            }
            Domain::Unsigned {
                minimum: 0,
                maximum: u64::MAX,
            }
            | Domain::SignedHigh { .. } => {
                !input.boolean && (input.lower, input.upper) == (i64::MIN.into(), i64::MAX.into())
            }
            _ => false,
        };
        if !agrees {
            return Err(refuse());
        }
    }
    for (original, expected) in draws.decimals().iter().zip(decimals) {
        bounds.poll().map_err(ValueClauseReadError::Stopped)?;
        if parameters.get(original.argument) != Some(&expected.parameter)
            || original.scale != expected.scale
        {
            return Err(refuse());
        }
        let Some([low, high]) = inputs.get(original.words.clone()) else {
            return Err(refuse());
        };
        let Domain::SignedHigh {
            low: position,
            minimum,
            maximum,
        } = lanes.get(original.words.end - 1).ok_or_else(refuse)?.domain
        else {
            return Err(refuse());
        };
        if position != original.words.start
            || [low.name.as_str(), high.name.as_str()]
                != expected.coefficient_words.each_ref().map(String::as_str)
            || low.declared_name != expected.parameter_name
            || high.declared_name != expected.parameter_name
            || expected.coefficient_min.parse::<i128>() != Ok(minimum)
            || expected.coefficient_max.parse::<i128>() != Ok(maximum)
        {
            return Err(refuse());
        }
    }
    Ok(draws.into_slots())
}
