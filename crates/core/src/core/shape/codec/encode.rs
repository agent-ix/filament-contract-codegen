// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{FieldValue, Value};

use crate::core::shape::traversal::{enter, one, root, two, Edge, WorkStack};
use crate::core::shape::{
    AdmittedShape, Field, Part, Presence, Refusal, Sequence, Shape, Site, Sum,
};

use super::Codec;

enum Pending<'s, 'v> {
    Node {
        site: Site,
        value: &'v Value,
        edge: Edge<'s>,
    },
    Field {
        field: &'v Field<'s>,
        value: &'v FieldValue,
        edge: Edge<'s>,
    },
    Leave(usize),
}

impl<'s> Codec<'s, '_> {
    pub(super) fn encode_value<'v>(
        &mut self,
        shape: &'v AdmittedShape<'s>,
        site: Site,
        value: &'v Value,
    ) -> Result<(), Refusal<'s>> {
        let mut pending = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        pending
            .push(Pending::Node {
                site,
                value,
                edge: root(),
            })
            .map_err(Refusal::Stopped)?;
        while let Some(task) = pending.pop() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            match task {
                Pending::Leave(length) => self.path.truncate(length),
                Pending::Node { site, value, edge } => {
                    let start = enter(&mut self.path, edge)?;
                    pending
                        .push(Pending::Leave(start))
                        .map_err(Refusal::Stopped)?;
                    let first_child = pending.len();
                    self.encode_node(shape.node(site), value, &mut pending)?;
                    pending.as_mut_slice()[first_child..].reverse();
                }
                Pending::Field { field, value, edge } => {
                    let start = enter(&mut self.path, edge)?;
                    match value {
                        FieldValue::Present(value) => {
                            if field.presence != Presence::Required {
                                self.push(0)?;
                            }
                            pending
                                .push(Pending::Leave(start))
                                .map_err(Refusal::Stopped)?;
                            pending
                                .push(Pending::Node {
                                    site: field.shape,
                                    value,
                                    edge: root(),
                                })
                                .map_err(Refusal::Stopped)?;
                        }
                        FieldValue::Absent if field.presence.allows_absent() => {
                            self.push(1)?;
                            self.path.truncate(start);
                        }
                        FieldValue::Null if field.presence.allows_null() => {
                            self.push(2)?;
                            self.path.truncate(start);
                        }
                        FieldValue::Absent | FieldValue::Null => {
                            return Err(self.invalid("field-presence"))
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn encode_node<'v>(
        &mut self,
        shape: &'v Shape<'s>,
        value: &'v Value,
        pending: &mut WorkStack<Pending<'s, 'v>>,
    ) -> Result<(), Refusal<'s>> {
        let mut child = |site, value, edge| {
            pending
                .push(Pending::Node { site, value, edge })
                .map_err(Refusal::Stopped)
        };
        match (shape, value) {
            (Shape::Bool, Value::Boolean(value)) => self.push(i128::from(u8::from(*value))),
            (Shape::Scalar(scalar), value) => self.encode_scalar(scalar, value),
            (Shape::Tag(declaration), Value::Enum(value)) => {
                let rank = declaration
                    .checked_rank(value.variant(), self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?
                    .ok_or_else(|| self.invalid("enum-variant"))?;
                if value.rank() != rank {
                    return Err(self.invalid("enum-rank"));
                }
                self.push(i128::from(rank))
            }
            (
                Shape::Product {
                    declaration,
                    fields,
                    conforming,
                },
                Value::Composite(value),
            ) => {
                let (fields, outer) = if value.declaration() == *declaration {
                    if !conforming.is_empty() {
                        self.push(0)?;
                    }
                    (fields, None)
                } else {
                    let (rank, concrete) = conforming
                        .iter()
                        .enumerate()
                        .find(|(_, candidate)| candidate.declaration == value.declaration())
                        .ok_or_else(|| self.invalid("product-declaration"))?;
                    self.push(rank as i128 + 1)?;
                    (&concrete.fields, Some(Part::Subtype(concrete.declaration)))
                };
                if fields.len() != value.slots().len() {
                    return Err(self.invalid("product-arity"));
                }
                for (field, value) in fields.iter().zip(value.slots()) {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    pending
                        .push(Pending::Field {
                            field,
                            value,
                            edge: [outer, Some(field.member.part())],
                        })
                        .map_err(Refusal::Stopped)?;
                }
                Ok(())
            }
            (
                Shape::Sum {
                    kind: Sum::Json(len),
                    ..
                },
                Value::JsonObject(value),
            ) => self.encode_json(Self::playback_length(*len), value.canonical_text()),
            (Shape::Sum { kind, arms }, value) => {
                let (rank, payload) = match (kind, value) {
                    (Sum::Option(declared), Value::Option(value))
                        if value.payload_type() == *declared =>
                    {
                        (
                            usize::from(value.payload().is_some()),
                            value
                                .payload()
                                .map(std::slice::from_ref)
                                .unwrap_or_default(),
                        )
                    }
                    (Sum::Union(declared), Value::Union(value))
                        if value.declaration() == *declared =>
                    {
                        let rank = arms
                            .iter()
                            .position(|arm| arm.variant == Some(value.variant()))
                            .ok_or_else(|| self.invalid("union-variant"))?;
                        (rank, value.payload())
                    }
                    _ => return Err(self.invalid("sum-declaration")),
                };
                let arm = arms.get(rank).ok_or_else(|| self.invalid("sum-tag"))?;
                if arm.payload.len() != payload.len() {
                    return Err(self.invalid("sum-arity"));
                }
                self.push(rank as i128)?;
                for (position, (site, value)) in arm.payload.iter().zip(payload).enumerate() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    child(
                        *site,
                        value,
                        two(Part::Arm(rank as u32), Part::Position(position as u32)),
                    )?;
                }
                Ok(())
            }
            (
                Shape::Seq {
                    elem,
                    len,
                    kind: Sequence::Collection(declared),
                    ..
                },
                Value::Collection(value),
            ) => {
                if value.collection_type() != *declared {
                    return Err(self.invalid("collection-declaration"));
                }
                self.push_length(Self::playback_length(*len), value.elements().len())?;
                for value in value.elements() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    child(*elem, value, one(Part::Element))?;
                }
                Ok(())
            }
            (Shape::Seq { len, kind, .. }, value) => {
                self.encode_sequence(Self::playback_length(*len), kind, value)
            }
            (
                Shape::Map {
                    key,
                    value: result,
                    len,
                    declared: Some(declared),
                },
                Value::Map(value),
            ) => {
                if value.map_type() != *declared {
                    return Err(self.invalid("map-declaration"));
                }
                self.push_length(Self::playback_length(*len), value.entries().len())?;
                for (k, v) in value.entries() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    child(*key, k, one(Part::Key))?;
                    child(*result, v, one(Part::Value))?;
                }
                Ok(())
            }
            (Shape::Ref { slots, .. }, Value::Reference(value)) => {
                for (rank, slot) in slots.iter().enumerate() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    if slot == value {
                        return self.push(rank as i128);
                    }
                }
                Err(self.invalid("reference-identity"))
            }
            (
                Shape::Bool
                | Shape::Tag(_)
                | Shape::Product { .. }
                | Shape::Map { .. }
                | Shape::Ref { .. },
                _,
            ) => Err(self.invalid("value-shape")),
        }
    }
}
