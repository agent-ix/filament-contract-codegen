//! Retained draw schema for typed frame playback.

use super::*;
use crate::kani::generate::typed_value::{TypedValueKindIdentity, TypedValueSlot};

pub(super) struct Draw {
    pub name: String,
    pub parameter: bool,
    pub value: WitnessValue,
    enum_type: Option<Box<str>>,
}

fn check_slots(
    harness: &StateFrameIdentity,
    package: &CheckedPackageV2,
    work_limit: u64,
) -> Result<(), FrameReplayError> {
    use filament_contract_model::CheckedMemberType;

    let mismatch = || FrameReplayError::TypedValueIdentityMismatch;
    let fields = package
        .model_object_fields(&harness.scope.object)
        .map_err(|_| mismatch())?;
    let census = package
        .model_operations(&harness.scope.object, work_limit)
        .map_err(|_| mismatch())?;
    let operation = census
        .operations()
        .iter()
        .find(|operation| operation.name() == harness.scope.operation)
        .ok_or_else(mismatch)?;
    for (index, value) in harness.typed_values.iter().enumerate() {
        if value.selection.package != harness.package
            || value.selection.package.name.as_ref() != package.name()
            || &value.selection.package.lock != package.lock()
            || harness.typed_values[..index]
                .iter()
                .any(|seen| seen.selection.slot == value.selection.slot)
        {
            return Err(mismatch());
        }
        let member = match &value.selection.slot {
            TypedValueSlot::Field { declaration, name } if harness.state_fields.contains(name) => {
                fields
                    .field(name)
                    .filter(|field| field.declaring_node_id() == declaration)
                    .and_then(|field| field.member_type())
            }
            TypedValueSlot::Parameter {
                operation: frame,
                position,
                name,
            } if frame == &harness.scope.frame => operation
                .parameters()
                .get(*position as usize)
                .filter(|parameter| parameter.name() == name)
                .and_then(|parameter| parameter.member_type()),
            _ => None,
        };
        let consistent = match (&value.kind, member) {
            (TypedValueKindIdentity::Boolean, Some(CheckedMemberType::Boolean)) => true,
            (
                TypedValueKindIdentity::Integer { minimum, maximum },
                Some(CheckedMemberType::IntRange { lower, upper }),
            ) => (minimum, maximum) == (lower, upper),
            (
                TypedValueKindIdentity::Enum(domain),
                Some(CheckedMemberType::Variant(declaration)),
            ) => &domain.declaration == declaration,
            _ => false,
        };
        if !consistent {
            return Err(mismatch());
        }
    }
    Ok(())
}

pub(super) fn decode(
    harness: &StateFrameIdentity,
    package: &CheckedPackageV2,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
    work_limit: u64,
) -> Result<(String, Vec<Draw>), FrameReplayError> {
    check_slots(harness, package, work_limit)?;
    let fields = harness.state_fields.iter().map(|name| {
        let kind = harness
            .typed_values
            .iter()
            .find_map(|value| match &value.selection.slot {
                TypedValueSlot::Field { name: field, .. } if field == name => Some(&value.kind),
                _ => None,
            });
        (name, false, kind)
    });
    let parameters = harness
        .typed_values
        .iter()
        .filter_map(|value| match &value.selection.slot {
            TypedValueSlot::Parameter { name, .. } => Some((name, true, Some(&value.kind))),
            _ => None,
        });
    let draws = fields.chain(parameters).collect::<Vec<_>>();
    let bindings = draws
        .iter()
        .enumerate()
        .map(|(index, (_, parameter, kind))| ObligationBinding {
            identifier: format!("frame_draw_{index}"),
            role: KaniBindingRole::Argument,
            primitive_type: if *parameter && matches!(kind, Some(TypedValueKindIdentity::Boolean)) {
                KaniPrimitiveType::Boolean
            } else {
                KaniPrimitiveType::I64
            },
            integer_bounds: None,
            dependencies: Vec::new(),
        })
        .collect::<Vec<_>>();
    let decoded = decode_playback(
        harness.harness_symbol.as_str(),
        harness.module_symbol.as_str(),
        &bindings,
        playback,
        limits,
    )
    .map_err(FrameReplayError::Decode)?;
    let values = decoded
        .values
        .into_iter()
        .zip(draws)
        .map(|((_, value), (name, parameter, kind))| {
            let outside_domain = || {
                FrameReplayError::Decode(DecodeFailure::new(
                    "cg_witness_out_of_domain",
                    name,
                    harness.harness_symbol.as_str(),
                ))
            };
            let mut enum_type = None;
            let value = match (value, kind) {
                (WitnessValue::Integer(rank), Some(TypedValueKindIdentity::Enum(domain))) => {
                    let member = usize::try_from(rank)
                        .ok()
                        .and_then(|rank| domain.member_map.get(rank))
                        .ok_or_else(outside_domain)?;
                    let declaration = package
                        .structural_key(&domain.declaration)
                        .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
                        .ok_or(FrameReplayError::TypedValueIdentityMismatch)?;
                    let Some(filament_contract_model::CheckedNodeOwner::Model { node, .. }) =
                        package
                            .resolved_graph()
                            .nodes
                            .iter()
                            .find(|node| node.node_id == domain.declaration)
                            .and_then(|node| node.owner.as_ref())
                    else {
                        return Err(FrameReplayError::TypedValueIdentityMismatch);
                    };
                    enum_type = Some(node.clone());
                    WitnessValue::Enum {
                        declaration,
                        member: member.member_key.clone(),
                    }
                }
                (
                    WitnessValue::Integer(integer),
                    Some(TypedValueKindIdentity::Integer { minimum, maximum }),
                ) if parameter && !(*minimum..=*maximum).contains(&integer) => {
                    return Err(outside_domain());
                }
                (WitnessValue::Integer(integer), _) if !parameter => {
                    if harness
                        .domains
                        .iter()
                        .find(|domain| domain.field == *name)
                        .is_some_and(|domain| {
                            !(i128::from(domain.minimum)..=i128::from(domain.maximum))
                                .contains(&integer)
                        })
                    {
                        return Err(outside_domain());
                    }
                    WitnessValue::Integer(integer)
                }
                (value, _) => value,
            };
            Ok(Draw {
                name: name.clone(),
                parameter,
                value,
                enum_type,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((decoded.check_text, values))
}

#[derive(Deserialize)]
struct Invocation {
    #[serde(rename = "self")]
    object: ObjectRef,
    pre: SnapshotLink,
    #[serde(default)]
    parameters: BTreeMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct Snapshot {
    populations: Vec<Population>,
}

#[derive(Deserialize)]
struct Population {
    population: String,
    objects: Vec<Object>,
}

#[derive(Deserialize)]
struct Object {
    key: String,
    fields: BTreeMap<String, serde_json::Value>,
}

pub(super) fn tie(
    invocation: &DocumentRef,
    documents: &[ProvidedDocument],
    values: &[Draw],
) -> Result<(), FrameReplayError> {
    let invocation: Invocation = serde_json::from_slice(
        provided(documents, invocation)
            .ok_or(PreStateFault::InvocationNotProvided)
            .map_err(FrameReplayError::PreState)?,
    )
    .map_err(|_| FrameReplayError::PreState(PreStateFault::InvocationUnreadable))?;
    let reference = invocation.pre.reference();
    let snapshot = provided(documents, &reference)
        .ok_or_else(|| FrameReplayError::PreState(PreStateFault::PreNotProvided { reference }))?;
    let snapshot: Snapshot = serde_json::from_slice(snapshot)
        .map_err(|_| FrameReplayError::PreState(PreStateFault::PreUnreadable))?;
    let ObjectRef { population, key } = invocation.object;
    let fields = snapshot
        .populations
        .into_iter()
        .filter(|candidate| candidate.population == population)
        .flat_map(|candidate| candidate.objects)
        .find(|object| object.key == key)
        .ok_or_else(|| {
            FrameReplayError::PreState(PreStateFault::ObjectMissing { population, key })
        })?
        .fields;
    for draw in values {
        let slots = if draw.parameter {
            &invocation.parameters
        } else {
            &fields
        };
        if !slots
            .get(&draw.name)
            .is_some_and(|value| matches_value(value, draw))
        {
            return Err(FrameReplayError::TypedObservationMismatch {
                name: draw.name.clone(),
                parameter: draw.parameter,
            });
        }
    }
    Ok(())
}

fn matches_value(wire: &serde_json::Value, draw: &Draw) -> bool {
    match &draw.value {
        WitnessValue::Integer(expected) => {
            wire["integer"]
                .as_str()
                .and_then(|integer| integer.parse::<i128>().ok())
                == Some(*expected)
        }
        WitnessValue::Boolean(expected) => wire["boolean"].as_bool() == Some(*expected),
        WitnessValue::Enum { member, .. } => {
            wire["variant"]["case"].as_str() == Some(member)
                && wire["variant"]["type"].as_str() == draw.enum_type.as_deref()
                && wire["variant"].get("components").is_none()
        }
        _ => false,
    }
}
