//! Rebuild the logical arguments owned by a sealed clause harness.

use std::collections::BTreeMap;

use fsl_replay_base::witness::{WitnessField, WitnessSlot, WitnessValue};
use ix_trace_rs::implements;

use super::DecodeFailure;
use crate::core::typed_value::{TypedValueKindIdentity, TypedValueSlot};
use crate::kani::identity::{SymbolicBounds, V2ClauseArgumentGroup, V2ClauseObligationIdentity};

#[implements("FR-054-AC-19", "FR-054-AC-20", "FR-025-AC-19", "FR-025-AC-22")]
pub(super) fn group(
    identity: &V2ClauseObligationIdentity,
    decoded: Vec<(String, WitnessValue)>,
    package: Option<&filament_contract_model::CheckedPackageV2>,
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    if identity.argument_groups.is_empty() {
        return Ok(decoded);
    }
    let mut values = decoded
        .into_iter()
        .enumerate()
        .map(|(index, (name, value))| (name, (index, value)))
        .collect::<BTreeMap<_, _>>();
    let mut groups = Vec::new();
    for group in &identity.argument_groups {
        let invalid = |name: &str| {
            DecodeFailure::new(
                "cg_witness_type_mismatch",
                name,
                identity.module_symbol.as_str(),
            )
        };
        let out_of_domain = |name: &str| {
            DecodeFailure::new(
                "cg_witness_out_of_domain",
                name,
                identity.module_symbol.as_str(),
            )
        };
        match group {
            V2ClauseArgumentGroup::Option {
                parameter,
                presence,
                record,
                tuple,
                payload,
                canonical_absent,
            } => {
                let Some((index, WitnessValue::Boolean(present))) = values.remove(presence) else {
                    return Err(invalid(parameter));
                };
                let mut leaves = Vec::new();
                for leaf in payload {
                    let (_, value) = values
                        .remove(&leaf.draw)
                        .ok_or_else(|| invalid(&leaf.draw))?;
                    let accepted = match (&value, &leaf.domain) {
                        (WitnessValue::Boolean(value), SymbolicBounds::Boolean) => {
                            present || !*canonical_absent || !value
                        }
                        (
                            WitnessValue::Integer(value),
                            SymbolicBounds::Integer { minimum, maximum },
                        ) => {
                            if present {
                                (i128::from(*minimum)..=i128::from(*maximum)).contains(value)
                            } else {
                                !*canonical_absent || *value == 0
                            }
                        }
                        _ => return Err(invalid(&leaf.draw)),
                    };
                    if !accepted {
                        return Err(out_of_domain(&leaf.draw));
                    }
                    if present {
                        leaves.push((leaf.path.clone(), value));
                    }
                }
                let value = if !present {
                    None
                } else if let Some(tuple) = tuple {
                    let declaration = fsl_package::wire_id::structural_key(tuple)
                        .map_err(|_| invalid(parameter))?;
                    Some(Box::new(WitnessValue::Tuple {
                        declaration,
                        components: leaves.into_iter().map(|(_, value)| value).collect(),
                    }))
                } else if let Some(record) = record {
                    let declaration = fsl_package::wire_id::structural_key(record)
                        .map_err(|_| invalid(parameter))?;
                    Some(Box::new(WitnessValue::Record {
                        declaration,
                        fields: leaves
                            .into_iter()
                            .map(|(name, value)| WitnessField {
                                name,
                                slot: WitnessSlot::Present(value),
                            })
                            .collect(),
                    }))
                } else {
                    let [(path, value)] =
                        <[_; 1]>::try_from(leaves).map_err(|_| invalid(parameter))?;
                    if !path.is_empty() {
                        return Err(invalid(parameter));
                    }
                    Some(Box::new(value))
                };
                groups.push((index, (parameter.clone(), WitnessValue::Option(value))));
            }
            V2ClauseArgumentGroup::Union {
                parameter,
                draw,
                declaration,
                members,
                payloads,
                ..
            } => {
                let Some((index, WitnessValue::Integer(value))) = values.remove(draw) else {
                    return Err(invalid(parameter));
                };
                let member = usize::try_from(value)
                    .ok()
                    .and_then(|value| members.get(value))
                    .ok_or_else(|| out_of_domain(draw))?;
                let mut active_components = Vec::new();
                if let Some(payloads) = payloads {
                    if payloads.len() != members.len()
                        || payloads
                            .iter()
                            .zip(members)
                            .any(|(payload, member)| &payload.member != member)
                    {
                        return Err(invalid(parameter));
                    }
                    for payload in payloads {
                        let active = &payload.member == member;
                        if payload
                            .components
                            .iter()
                            .enumerate()
                            .any(|(component, slot)| component != slot.component)
                        {
                            return Err(invalid(parameter));
                        }
                        let mut components = Vec::new();
                        for slot in &payload.components {
                            let (_, value) = values
                                .remove(&slot.draw)
                                .ok_or_else(|| invalid(&slot.draw))?;
                            let accepted = match (&value, &slot.domain) {
                                (WitnessValue::Boolean(value), SymbolicBounds::Boolean) => {
                                    active || !*value
                                }
                                (
                                    WitnessValue::Integer(value),
                                    SymbolicBounds::Integer { minimum, maximum },
                                ) => {
                                    if active {
                                        (i128::from(*minimum)..=i128::from(*maximum))
                                            .contains(value)
                                    } else {
                                        *value == 0
                                    }
                                }
                                _ => return Err(invalid(&slot.draw)),
                            };
                            if !accepted {
                                return Err(out_of_domain(&slot.draw));
                            }
                            if active {
                                components.push(value);
                            }
                        }
                        if active {
                            active_components = components;
                        }
                    }
                }
                let declaration = fsl_package::wire_id::structural_key(declaration)
                    .map_err(|_| invalid(parameter))?;
                groups.push((
                    index,
                    (
                        parameter.clone(),
                        WitnessValue::Union {
                            declaration,
                            member: member.clone(),
                            components: active_components,
                        },
                    ),
                ));
            }
            V2ClauseArgumentGroup::Enum { slot, draw } => {
                let Some((index, WitnessValue::Integer(rank))) = values.remove(draw) else {
                    return Err(invalid(draw));
                };
                let Some(TypedValueKindIdentity::Enum(domain)) = identity
                    .typed_values
                    .iter()
                    .find(|typed| &typed.selection.slot == slot)
                    .map(|typed| &typed.kind)
                else {
                    return Err(invalid(draw));
                };
                let member = usize::try_from(rank)
                    .ok()
                    .and_then(|rank| domain.member_map.get(rank))
                    .ok_or_else(|| out_of_domain(draw))?;
                let declaration = package
                    .and_then(|package| package.structural_key(&domain.declaration))
                    .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
                    .ok_or_else(|| invalid(draw))?;
                let name = match slot {
                    TypedValueSlot::Parameter { name, .. }
                    | TypedValueSlot::Field { name, .. }
                    | TypedValueSlot::InvariantField { name, .. } => name,
                    TypedValueSlot::Result { .. } => return Err(invalid(draw)),
                };
                groups.push((
                    index,
                    (
                        name.clone(),
                        WitnessValue::Enum {
                            declaration,
                            member: member.member_key.clone(),
                        },
                    ),
                ));
            }
        }
    }
    groups.extend(
        values
            .into_iter()
            .map(|(name, (index, value))| (index, (name, value))),
    );
    groups.sort_by_key(|(index, _)| *index);
    Ok(groups.into_iter().map(|(_, value)| value).collect())
}
