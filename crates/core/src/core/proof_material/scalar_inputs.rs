// SPDX-License-Identifier: AGPL-3.0-or-later
//! Join the source callable's original input sites to the existing scalar Kani ABI.

use filament_contract_model::SelectedExactIdentities;
use filament_exact::{NodeKey, PopulationId, ValueType};
use fsl_proof_ir::shape::{DomainSite, Nominal, ReferenceDomain};
use ix_trace_rs::implements;

use super::*;
use crate::core::physical_layout::{Activity, Lane, PhysicalSlots};

/// Failure to bind the original callable to the existing scalar harness ABI.
#[derive(Debug)]
pub enum ScalarInputFailure {
    Unsupported,
    Stopped(Stop),
}

impl From<MaterialError<'_>> for ScalarInputFailure {
    fn from(error: MaterialError<'_>) -> Self {
        match error {
            MaterialError::Proof(ProofRefusal::Stopped(stop))
            | MaterialError::Layout(LayoutError::Stopped(stop))
            | MaterialError::Transport(TransportError::Stopped(stop)) => Self::Stopped(stop),
            _ => Self::Unsupported,
        }
    }
}

pub(super) struct NativeDeclarations(pub(super) SelectedExactIdentities);

impl<'a> Declarations<'a> for NativeDeclarations {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        &self.0
    }

    fn nominal(&self, _key: &NodeKey) -> Option<Nominal<'a>> {
        None
    }

    fn reference(
        &self,
        _site: DomainSite<'_, 'a>,
    ) -> Result<Option<ReferenceDomain<'a>>, ProofRefusal<'a>> {
        Ok(None)
    }

    fn population(
        &self,
        _site: DomainSite<'_, 'a>,
    ) -> Result<Option<(&'a ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        Ok(None)
    }
}

/// Take only original bound argument draws from the shared checked material.
/// The caller supplies the independently checked value-clause evaluator for the condition.
#[implements("FR-060-AC-6")]
pub fn function_scalar_inputs(
    original: Occurrence<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<PhysicalSlots, ScalarInputFailure> {
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None)
        .ok_or(ScalarInputFailure::Unsupported)?;
    let invocation = Invocation::<(), ()>::InputsOnly;
    let domains = NativeDeclarations(SelectedExactIdentities::default());
    let types = SourceReadTypes::project(
        SourceSelection {
            origin: MemberOrigin::Function(original),
            original,
            rule: RuleKind::Function,
            scope: &scope,
            invocation: &invocation,
        },
        &domains,
        bounds,
        storage,
    )?;
    let source = types.member()?;
    let prepared = prepare(&source, bounds, storage)?;
    let material = KaniMaterial::admit(&prepared)?;
    let plan = material.plan();
    let mut draws =
        PhysicalSlots::new(plan.draw_count(), bounds, storage).map_err(MaterialError::from)?;
    for (representation, layout) in plan.manifest() {
        let Some(range) = &layout.draw else { continue };
        let [lane] = layout.physical.slots().lanes() else {
            return Err(ScalarInputFailure::Unsupported);
        };
        let Some(binding) = material
            .program()
            .site(representation.site())
            .and_then(|site| site.read().binding())
        else {
            return Err(ScalarInputFailure::Unsupported);
        };
        if binding.position() != range.start
            || !matches!(
                lane,
                Lane {
                    domain: Domain::Boolean | Domain::Signed { .. },
                    activity: Activity::Always,
                }
            )
        {
            return Err(ScalarInputFailure::Unsupported);
        }
        draws.push(*lane, bounds).map_err(MaterialError::from)?;
    }
    Ok(draws)
}
