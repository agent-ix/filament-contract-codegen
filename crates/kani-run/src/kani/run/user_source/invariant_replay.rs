// SPDX-License-Identifier: AGPL-3.0-or-later
//! Prepare a retained invariant operation witness for the shared user-function runner.

use filament_codegen_core::core::typed_value::{TypedValueIdentity, TypedValueKindIdentity};
use filament_codegen_kani_gen::kani::{
    abi::KaniPrimitiveType,
    generate::{checked_rule::CheckedRuleHarness, outcome::KaniObligationOutcome},
    identity::{
        InvariantPreservationConstraint, InvariantPreservationLink, InvariantPreservationObject,
        InvariantPreservationOperation, KaniV2ClauseObligationHarness,
    },
};
use filament_codegen_user_source::UserSourceSnapshot;
use filament_contract_model::CheckedNodeId;
use fsl_package::ObligationIdentity;
use ix_trace_rs::implements;
use serde::Serialize;

use super::KaniInvariantProofEvidence;
use crate::kani::output::playback::{
    parse_assertion_playback, PlaybackRefusal, WitnessDecodeLimits,
};

#[derive(Debug)]
pub(super) struct RetainedPreservationFailure {
    pub(super) item_index: usize,
    pub(super) harness: KaniV2ClauseObligationHarness,
    pub(super) playback: String,
}

/// Concrete scalar input for the resolved user-function runner.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum KaniPreservationInputValue {
    /// Boolean input.
    Boolean(bool),
    /// An integer widened exactly from its machine draw.
    Integer(i128),
    /// One selected enum member and its linked Rust unit variant.
    Enum {
        /// Exact checked enum declaration.
        declaration: CheckedNodeId,
        /// FSL member name in that declaration.
        member: String,
        /// The linked public Rust unit variant used for this member.
        rust_variant: String,
    },
}

/// The concrete value of one retained draw, in the originating rule's names.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct KaniPreservationNamedInput {
    /// Model receiver field or argument name.
    pub name: String,
    /// The projected field when an argument is a record.
    pub field: Option<String>,
    /// Whether the value belongs to the receiver.
    pub receiver: bool,
    /// Which model object the value belongs to, when it is a state-field draw.
    pub object: Option<InvariantPreservationObject>,
    /// Concrete scalar value.
    pub value: KaniPreservationInputValue,
}

/// Item-bound inputs to the one shared user-function runner.
#[derive(Debug)]
pub struct PreparedInvariantPlayback<'a> {
    /// Retained invariant obligation identity.
    pub obligation: &'a ObligationIdentity,
    /// Exact selected operation, including its structural anchor.
    pub operation: &'a InvariantPreservationOperation,
    /// Whether the retained failure is an operation refutation or an undefined pre-call constraint.
    pub failure: KaniPreservationFailure,
    /// Resolved call and its per-draw layout.
    pub link: &'a InvariantPreservationLink,
    /// The same sealed user-source snapshot the proof used.
    pub user_source: &'a UserSourceSnapshot,
    /// Named concrete values, in the generated harness's draw order.
    pub inputs: Vec<KaniPreservationNamedInput>,
}

/// A retained preservation failure and whether package replay should invoke the operation.
#[derive(Clone, Debug, Eq, PartialEq)]
#[implements("FR-196-AC-8")]
pub enum KaniPreservationFailure {
    /// The operation ran and failed to preserve the invariant.
    OperationRefutation,
    /// The selected constraint was undefined before invocation; replay must not call the operation.
    UndefinedConstraint(InvariantPreservationConstraint),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PreservationFailureKind {
    OperationRefutation,
    UndefinedConstraint,
}

fn classify_preservation_failure(
    playback: &crate::kani::output::playback::Playback<'_>,
    operation: &InvariantPreservationOperation,
    constraint: Option<&InvariantPreservationConstraint>,
) -> Option<PreservationFailureKind> {
    if playback.matches_generated_assertion_message(&operation.assertion)
        || playback.matches_generated_postcondition(&operation.assertion)
    {
        Some(PreservationFailureKind::OperationRefutation)
    } else if constraint.is_some_and(|constraint| {
        playback.matches_generated_assertion_message(&constraint.undefined_assertion)
    }) {
        Some(PreservationFailureKind::UndefinedConstraint)
    } else {
        None
    }
}

/// Why a preservation failure cannot provide inputs for owner replay.
#[derive(Debug, thiserror::Error)]
pub enum KaniInvariantReplayError {
    /// The index, obligation identity, or operation differs from the retained failure.
    #[error("invariant playback does not belong to the selected retained item")]
    ItemMismatch,
    /// The proof did not retain a failure of the selected invariant.
    #[error("no retained failure of the selected invariant")]
    NotPreservationFailure,
    /// Kani's output reader refused the concrete witness.
    #[error("invariant playback was refused: {0:?}")]
    Playback(PlaybackRefusal),
    /// The recorded arguments do not fit the exact bounded operation input layout.
    #[error("invariant playback does not match the generated input layout")]
    InputLayout,
    /// The selected typed views differ from the retained proof.
    #[error("invariant playback does not match the selected typed value views")]
    TypedValueIdentityMismatch,
}

/// Prepare the failed preservation witness from the original item and obligation.
///
/// The caller uses the shared user-function runner for the actual execution and submits its
/// result and post-state to FSL for settlement.
#[implements("FR-196-AC-8")]
pub fn prepare_kani_invariant_playback<'a>(
    generated: &KaniObligationOutcome,
    item_index: usize,
    obligation: &ObligationIdentity,
    proof: &'a KaniInvariantProofEvidence,
    limits: WitnessDecodeLimits,
) -> Result<PreparedInvariantPlayback<'a>, KaniInvariantReplayError> {
    prepare_kani_invariant_playback_with_typed_values(
        generated,
        item_index,
        obligation,
        proof,
        limits,
        &[],
    )
}

/// Prepare invariant playback with the exact independently selected typed value views.
pub fn prepare_kani_invariant_playback_with_typed_values<'a>(
    generated: &KaniObligationOutcome,
    item_index: usize,
    obligation: &ObligationIdentity,
    proof: &'a KaniInvariantProofEvidence,
    limits: WitnessDecodeLimits,
    selected_values: &[TypedValueIdentity],
) -> Result<PreparedInvariantPlayback<'a>, KaniInvariantReplayError> {
    let retained = proof
        .retained_failure
        .as_ref()
        .ok_or(KaniInvariantReplayError::NotPreservationFailure)?;
    let Some(CheckedRuleHarness::Invariant(harnesses)) = generated.checked_rule_harness(item_index)
    else {
        return Err(KaniInvariantReplayError::ItemMismatch);
    };
    if retained.item_index != item_index
        || &retained.harness.obligation != obligation
        || !harnesses
            .iter()
            .any(|harness| harness == &retained.harness && harness.has_valid_provenance())
    {
        return Err(KaniInvariantReplayError::ItemMismatch);
    }
    let identity = &retained.harness.identity;
    if selected_values != identity.typed_values {
        return Err(KaniInvariantReplayError::TypedValueIdentityMismatch);
    }
    let operation = identity
        .preservation_operation
        .as_ref()
        .ok_or(KaniInvariantReplayError::ItemMismatch)?;
    let link = retained
        .harness
        .preservation_link()
        .ok_or(KaniInvariantReplayError::ItemMismatch)?;
    let playback = parse_assertion_playback(
        &retained.playback,
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .map_err(KaniInvariantReplayError::Playback)?;
    if playback.harness != format!("{}::{}", identity.module_symbol, identity.harness_symbol) {
        return Err(KaniInvariantReplayError::ItemMismatch);
    }
    let constraint = identity.preservation_constraint.as_ref();
    let failure = match classify_preservation_failure(&playback, operation, constraint) {
        Some(PreservationFailureKind::OperationRefutation) => {
            KaniPreservationFailure::OperationRefutation
        }
        Some(PreservationFailureKind::UndefinedConstraint) => {
            KaniPreservationFailure::UndefinedConstraint(
                constraint
                    .expect("undefined constraint classification requires its identity")
                    .clone(),
            )
        }
        None => return Err(KaniInvariantReplayError::NotPreservationFailure),
    };
    let entries = match &failure {
        KaniPreservationFailure::OperationRefutation => {
            let Some(((marker, bytes), entries)) = playback.entries.split_last() else {
                return Err(KaniInvariantReplayError::InputLayout);
            };
            if marker.boolean != Some(true) || bytes.as_slice() != [1] {
                return Err(KaniInvariantReplayError::InputLayout);
            }
            entries
        }
        KaniPreservationFailure::UndefinedConstraint(_) => playback.entries.as_slice(),
    };
    if entries.len() != link.inputs.len() {
        return Err(KaniInvariantReplayError::InputLayout);
    }
    let inputs = entries
        .iter()
        .zip(&link.inputs)
        .map(|((display, bytes), slot)| {
            let invalid = KaniInvariantReplayError::InputLayout;
            let value = match slot.primitive {
                KaniPrimitiveType::Boolean => match bytes.as_slice() {
                    [0] if display.boolean == Some(false) => 0,
                    [1] if display.boolean == Some(true) => 1,
                    _ => return Err(invalid),
                },
                KaniPrimitiveType::I64 => {
                    let bytes: [u8; 8] = bytes
                        .as_slice()
                        .try_into()
                        .map_err(|_| KaniInvariantReplayError::InputLayout)?;
                    let value = i64::from_le_bytes(bytes);
                    if display.integer != Some(value) {
                        return Err(invalid);
                    }
                    value
                }
            };
            if !(slot.bounds.0..=slot.bounds.1).contains(&value) {
                return Err(invalid);
            }
            Ok(KaniPreservationNamedInput {
                name: slot.name.clone(),
                field: slot.field.clone(),
                receiver: slot.receiver,
                object: slot.object,
                value: match &slot.enum_slot {
                    Some(selection) => {
                        let Some(TypedValueKindIdentity::Enum(domain)) = selected_values
                            .iter()
                            .find(|value| &value.selection.slot == selection)
                            .map(|value| &value.kind)
                        else {
                            return Err(invalid);
                        };
                        let member = usize::try_from(value)
                            .ok()
                            .and_then(|rank| domain.member_map.get(rank))
                            .ok_or(invalid)?;
                        KaniPreservationInputValue::Enum {
                            declaration: domain.declaration.clone(),
                            member: member.member_key.clone(),
                            rust_variant: member.rust_variant.clone(),
                        }
                    }
                    None if slot.boolean => KaniPreservationInputValue::Boolean(value != 0),
                    None => KaniPreservationInputValue::Integer(value.into()),
                },
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PreparedInvariantPlayback {
        obligation: &retained.harness.obligation,
        operation,
        failure,
        link,
        user_source: &proof.user_source,
        inputs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undefined_constraint_assertion_is_classified_before_invocation() {
        let operation = InvariantPreservationOperation {
            name: "deposit".to_owned(),
            frame: filament_contract_model::CheckedNodeId {
                package: "bank".into(),
                path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                    "frame".into(),
                )],
                ordinal: 0,
            },
            anchor: fsl_foundation::node_wire::WireNodeId(
                filament_exact::NodeKey::new(
                    "bank",
                    vec![filament_exact::PathSegment::Text("anchor".to_owned())],
                    0,
                )
                .expect("a node key"),
            ),
            assertion: "generated-preservation-failure".to_owned(),
        };
        let constraint = InvariantPreservationConstraint {
            node: filament_contract_model::CheckedNodeId {
                package: "bank".into(),
                path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                    "constraint".into(),
                )],
                ordinal: 0,
            },
            occurrence: filament_contract_model::CheckedOccurrence {
                role: filament_contract_model::CheckedOccurrenceRole::Claim,
                ordinal: 0,
            },
            undefined_assertion: "generated-constraint-undefined".to_owned(),
        };
        let playback = crate::kani::output::playback::Playback {
            source_len: 0,
            harness: "module::proof",
            check_text: "",
            check_clause: ": \"\"generated-constraint-undefined\"\"\n",
            entries: Vec::new(),
        };
        assert_eq!(
            classify_preservation_failure(&playback, &operation, Some(&constraint)),
            Some(PreservationFailureKind::UndefinedConstraint)
        );
        assert_eq!(
            classify_preservation_failure(&playback, &operation, None),
            None
        );
    }
}
