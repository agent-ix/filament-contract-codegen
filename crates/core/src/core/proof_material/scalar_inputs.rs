// SPDX-License-Identifier: AGPL-3.0-or-later
//! Join the source callable's original input sites to the existing scalar Kani ABI.

use filament_contract_model::SelectedExactIdentities;
#[cfg(test)]
use filament_contract_model::{CheckedNodeId, CheckedTerm};
use filament_exact::{NativeIntegerInterval, NodeKey, PopulationId, ValueType};
use fsl_proof_ir::shape::{DomainSite, Nominal, ReferenceDomain};
use ix_trace_rs::implements;

use super::{native::FixedDecimalLanes, *};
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

/// Admit the original bound argument draws from the checked input census.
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
    let arguments = || {
        types.types.iter().filter_map(|read| match &read.origin {
            ReadOrigin::Binding(binding) => Some((*binding, read.domain.value_type())),
            ReadOrigin::Condition(_) => None,
        })
    };
    let mut word_count = 0usize;
    let mut decimal_count = 0usize;
    for (_, domain) in arguments() {
        bounds.poll().map_err(ScalarInputFailure::Stopped)?;
        let decimal = usize::from(matches!(domain, ValueType::Decimal(_)));
        decimal_count += decimal;
        word_count = word_count
            .checked_add(1 + decimal)
            .ok_or_else(|| ScalarInputFailure::Stopped(capacity_stop()))?;
    }
    let mut draws = PhysicalSlots::new(word_count, bounds, storage).map_err(MaterialError::from)?;
    let (mut decimals, lease) =
        funded_capacity(decimal_count, storage).map_err(ScalarInputFailure::Stopped)?;
    for (argument, (binding, domain)) in arguments().enumerate() {
        bounds.poll().map_err(ScalarInputFailure::Stopped)?;
        if binding.position() != argument {
            return Err(ScalarInputFailure::Unsupported);
        }
        let draw = |draws: &mut PhysicalSlots, domain| {
            draws
                .push(
                    Lane {
                        domain,
                        activity: Activity::Always,
                    },
                    bounds,
                )
                .map_err(MaterialError::from)
                .map_err(ScalarInputFailure::from)
        };
        match binding
            .project(domain)
            .map_err(MaterialError::from)?
            .domain()
        {
            ValueType::Boolean => {
                draw(&mut draws, Domain::Boolean)?;
            }
            ValueType::Int(interval) => {
                let interval = NativeIntegerInterval::try_from(interval)
                    .map_err(|_| ScalarInputFailure::Unsupported)?;
                let minimum =
                    i64::try_from(interval.lower()).map_err(|_| ScalarInputFailure::Unsupported)?;
                let maximum =
                    i64::try_from(interval.upper()).map_err(|_| ScalarInputFailure::Unsupported)?;
                draw(&mut draws, Domain::Signed { minimum, maximum })?;
            }
            ValueType::Decimal(domain) => {
                let lanes = FixedDecimalLanes::from_checked(domain)
                    .ok_or(ScalarInputFailure::Unsupported)?;
                let low = draw(&mut draws, FixedDecimalLanes::LOW)?;
                let high = draw(&mut draws, lanes.high(low))?;
                decimals.push(FixedScaleDecimalInput {
                    argument,
                    words: low..high + 1,
                    scale: lanes.scale,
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
