// SPDX-License-Identifier: AGPL-3.0-or-later
//! Join the source callable's original input sites to the existing scalar Kani ABI.

use filament_contract_model::SelectedExactIdentities;
#[cfg(test)]
use filament_contract_model::{CheckedNodeId, CheckedTerm};
use filament_exact::{NodeKey, PopulationId, ValueType};
use fsl_proof_ir::shape::{DomainSite, Nominal, ReferenceDomain};
use ix_trace_rs::implements;

use super::*;
use crate::core::physical_layout::{Activity, Lane, PhysicalSlots};

/// The shared physical words and original fixed-scale Decimal positions of a value clause.
pub struct ClauseInputs {
    slots: PhysicalSlots,
    decimals: Vec<FixedScaleDecimalInput>,
    _lease: StorageLease,
}

/// Two coefficient words and their original checked binder and scale.
pub struct FixedScaleDecimalInput {
    /// Original checked argument position.
    pub argument: usize,
    /// Low and high signed words in playback order.
    pub words: Range<usize>,
    /// The original checked scale used by the native input ABI.
    pub scale: u32,
}

impl ClauseInputs {
    /// The authoritative indexed Rust draws.
    pub fn slots(&self) -> &PhysicalSlots {
        &self.slots
    }

    /// The original argument coordinates of fixed-scale Decimal draws.
    pub fn decimals(&self) -> &[FixedScaleDecimalInput] {
        &self.decimals
    }

    /// Take the draws after matching the original argument bindings.
    pub fn into_slots(self) -> PhysicalSlots {
        self.slots
    }
}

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

    #[cfg(test)]
    fn query_binder(
        &self,
        original: Occurrence<'a>,
        query: &'a CheckedTerm,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<&'a CheckedNodeId>, ProofRefusal<'a>> {
        fsl_package_read::original_query_binder(original, query, bounds, storage)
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
/// The existing fixed-scale value-clause ABI draws coefficients at the checked
/// scale. General material retains the written representation of a Decimal.
#[implements("FR-060-AC-6", "FR-060-AC-7")]
pub fn function_scalar_inputs(
    original: Occurrence<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<ClauseInputs, ScalarInputFailure> {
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
    let material = KaniMaterial::admit_in_scope(&prepared, None, true)?;
    let plan = material.plan();
    let mut draws =
        PhysicalSlots::new(plan.draw_count(), bounds, storage).map_err(MaterialError::from)?;
    let decimal_count = plan
        .draws()
        .filter(|(_, layout, _)| decimal_scale(&layout.physical).is_some())
        .count();
    let (mut decimals, lease) =
        funded_capacity(decimal_count, storage).map_err(MaterialError::from)?;
    for (argument, (representation, layout, range)) in plan.draws().enumerate() {
        let layout = &layout.physical;
        bounds.poll().map_err(MaterialError::from)?;
        let Some(binding) = material
            .program()
            .site(representation.site())
            .and_then(|site| site.read().binding())
        else {
            return Err(ScalarInputFailure::Unsupported);
        };
        if binding.position() != argument || draws.lanes().len() != range.start {
            return Err(ScalarInputFailure::Unsupported);
        }
        match (layout.slots().lanes(), decimal_scale(layout)) {
            (
                [lane @ Lane {
                    domain: Domain::Boolean | Domain::Signed { .. },
                    activity: Activity::Always,
                }],
                None,
            ) => {
                draws.push(*lane, bounds).map_err(MaterialError::from)?;
            }
            (
                [low @ Lane {
                    domain:
                        Domain::Unsigned {
                            minimum: 0,
                            maximum: u64::MAX,
                        },
                    activity: Activity::Always,
                }, Lane {
                    domain:
                        Domain::SignedHigh {
                            low: 0,
                            minimum,
                            maximum,
                        },
                    activity: Activity::Always,
                }],
                Some(scale),
            ) => {
                draws.push(*low, bounds).map_err(MaterialError::from)?;
                draws
                    .push(
                        Lane {
                            domain: Domain::SignedHigh {
                                low: range.start,
                                minimum: *minimum,
                                maximum: *maximum,
                            },
                            activity: Activity::Always,
                        },
                        bounds,
                    )
                    .map_err(MaterialError::from)?;
                decimals.push(FixedScaleDecimalInput {
                    argument,
                    words: range.clone(),
                    scale,
                });
            }
            _ => return Err(ScalarInputFailure::Unsupported),
        }
    }
    Ok(ClauseInputs {
        slots: draws,
        decimals,
        _lease: lease,
    })
}

fn decimal_scale(layout: &FiniteLayout) -> Option<u32> {
    layout
        .nodes()
        .first()?
        .native
        .as_ref()?
        .fixed_decimal_scale()
}
