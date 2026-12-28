// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shared input material for the existing checked value-clause evaluator.

use filament_codegen_core::core::proof_material::{
    function_scalar_inputs, Occurrence, ScalarInputFailure,
};
use filament_exact::{Bounds, StorageBudget};
use ix_trace_rs::implements;

use super::{
    not_rendered, CheckedNodeId, CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageV2,
    Domain, PhysicalSlots, V2ClauseOracle, ValueClauseReadError,
};

/// Join the checked callable's original declaration to the existing ordered Rust ABI.
/// This path is selected after the legacy checked evaluator has accepted the exact body.
#[implements("FR-060-AC-6")]
pub(super) fn bind(
    package: &CheckedPackageV2,
    declaration: &CheckedNodeId,
    root: &CheckedNodeId,
    oracle: &V2ClauseOracle,
    bounds: &Bounds,
    storage: &StorageBudget,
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
            original = Occurrence::from_checked(package, declaration, &site);
        }
    }
    let original = original.ok_or_else(refuse)?;
    let draws =
        function_scalar_inputs(original, bounds, storage).map_err(|failure| match failure {
            ScalarInputFailure::Unsupported => refuse(),
            ScalarInputFailure::Stopped(stop) => ValueClauseReadError::Stopped(stop),
        })?;
    let inputs = &oracle.descriptor.inputs;
    if inputs.len() != draws.lanes().len() {
        return Err(refuse());
    }
    for (input, lane) in inputs.iter().zip(draws.lanes()) {
        bounds.poll().map_err(ValueClauseReadError::Stopped)?;
        let agrees = match lane.domain {
            Domain::Boolean => input.boolean && input.lower == 0 && input.upper == 1,
            Domain::Signed { minimum, maximum } => {
                !input.boolean && (input.lower, input.upper) == (minimum.into(), maximum.into())
            }
            _ => false,
        };
        if !agrees {
            return Err(refuse());
        }
    }
    Ok(draws)
}
