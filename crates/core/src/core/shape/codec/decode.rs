// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    CollectionType, EnumMember, FieldValue, MapType, NodeKey, ObjectReference, OptionValue,
    UnionMember, UnionValue, Value, ValueType, VariantId,
};

use crate::core::shape::traversal::{enter, one, root, two, Edge, WorkStack};
use crate::core::shape::{AdmittedShape, Part, Presence, Refusal, Sequence, Shape, Site, Sum};

use super::{complete, Codec};

enum Pending<'a> {
    Node {
        site: Site,
        edge: Edge<'a>,
    },
    Field {
        site: Site,
        presence: Presence,
        edge: Edge<'a>,
    },
    Present,
    Product {
        declaration: &'a NodeKey,
        count: usize,
    },
    Option {
        declared: &'a ValueType,
        present: bool,
    },
    Union {
        declaration: &'a NodeKey,
        variant: &'a VariantId,
        count: usize,
    },
    Collection {
        declared: &'a CollectionType,
        count: usize,
    },
    Map {
        declared: &'a MapType,
        count: usize,
    },
    Leave(usize),
}

enum Decoded {
    Value(Value),
    Slot(FieldValue),
}

impl<'s> Codec<'s, '_> {
    pub(super) fn decode_value(&mut self, shape: &AdmittedShape<'s>) -> Result<Value, Refusal<'s>> {
        let mut pending = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        let mut decoded = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        pending
            .push(Pending::Node {
                site: Site(0),
                edge: root(),
            })
            .map_err(Refusal::Stopped)?;
        while let Some(task) = pending.pop() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            let value = match task {
                Pending::Leave(length) => {
                    self.path.truncate(length);
                    continue;
                }
                Pending::Node { site, edge } => {
                    let start = enter(&mut self.path, edge)?;
                    pending
                        .push(Pending::Leave(start))
                        .map_err(Refusal::Stopped)?;
                    let Some(value) = self.decode_node(shape.node(site), &mut pending)? else {
                        continue;
                    };
                    value
                }
                Pending::Field {
                    site,
                    presence,
                    edge,
                } => {
                    let start = enter(&mut self.path, edge)?;
                    let tag = if presence == Presence::Required {
                        0
                    } else {
                        self.take()?
                    };
                    match tag {
                        0 => {
                            pending
                                .push(Pending::Leave(start))
                                .map_err(Refusal::Stopped)?;
                            pending.push(Pending::Present).map_err(Refusal::Stopped)?;
                            pending
                                .push(Pending::Node { site, edge: root() })
                                .map_err(Refusal::Stopped)?;
                        }
                        1 if presence.allows_absent() => {
                            decoded
                                .push(Decoded::Slot(FieldValue::Absent))
                                .map_err(Refusal::Stopped)?;
                            self.path.truncate(start);
                        }
                        2 if presence.allows_null() => {
                            decoded
                                .push(Decoded::Slot(FieldValue::Null))
                                .map_err(Refusal::Stopped)?;
                            self.path.truncate(start);
                        }
                        _ => return Err(self.invalid("field-presence")),
                    }
                    continue;
                }
                Pending::Present => {
                    let value = self.pop_value(&mut decoded)?;
                    decoded
                        .push(Decoded::Slot(FieldValue::Present(value)))
                        .map_err(Refusal::Stopped)?;
                    continue;
                }
                Pending::Product { declaration, count } => {
                    let mut slots = self.vector(count)?;
                    for _ in 0..count {
                        self.bounds.poll().map_err(Refusal::Stopped)?;
                        let Some(Decoded::Slot(value)) = decoded.pop() else {
                            return Err(self.invalid("product-slot"));
                        };
                        slots.push(value);
                    }
                    slots.reverse();
                    complete(filament_exact::from_admitted_slots(
                        declaration.clone(),
                        slots.into_boxed_slice(),
                        self.bounds,
                        self.storage,
                    ))?
                }
                Pending::Option { declared, present } => {
                    let payload = if present {
                        Some(self.pop_value(&mut decoded)?)
                    } else {
                        None
                    };
                    let declared = declared
                        .checked_copy(self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?;
                    complete(OptionValue::construct_admitted(
                        declared,
                        payload,
                        self.bounds,
                        self.storage,
                    ))?
                }
                Pending::Union {
                    declaration,
                    variant,
                    count,
                } => {
                    let values = self.pop_values(&mut decoded, count)?;
                    let member = UnionMember::construct(
                        declaration.clone(),
                        variant.case().to_owned(),
                        self.bounds,
                        self.storage,
                    )
                    .map_err(Refusal::Stopped)?;
                    complete(UnionValue::construct_admitted(
                        member,
                        values,
                        self.bounds,
                        self.storage,
                    ))?
                }
                Pending::Collection { declared, count } => {
                    let values = self.pop_values(&mut decoded, count)?;
                    // Shape has admitted every element, including any original concrete subtype.
                    let value = complete(filament_exact::form(
                        declared,
                        values,
                        self.bounds,
                        self.storage,
                    ))?;
                    if !matches!(&value, Value::Collection(value) if value.elements().len() == count)
                    {
                        return Err(self.invalid("collection-membership"));
                    }
                    value
                }
                Pending::Map { declared, count } => {
                    let mut entries = self.vector(count)?;
                    for _ in 0..count {
                        self.bounds.poll().map_err(Refusal::Stopped)?;
                        let value = self.pop_value(&mut decoded)?;
                        let key = self.pop_value(&mut decoded)?;
                        entries.push((key, value));
                    }
                    entries.reverse();
                    let declared = declared
                        .checked_copy(self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?;
                    filament_exact::from_admitted_map(declared, entries, self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?
                }
            };
            decoded
                .push(Decoded::Value(value))
                .map_err(Refusal::Stopped)?;
        }
        if decoded.len() != 1 {
            return Err(self.invalid("playback-value-count"));
        }
        self.pop_value(&mut decoded)
    }

    fn decode_node(
        &mut self,
        shape: &Shape<'s>,
        pending: &mut WorkStack<Pending<'s>>,
    ) -> Result<Option<Value>, Refusal<'s>> {
        let mut push = |task| pending.push(task).map_err(Refusal::Stopped);
        let value = match shape {
            Shape::Bool => match self.take()? {
                0 => Value::Boolean(false),
                1 => Value::Boolean(true),
                _ => return Err(self.invalid("boolean")),
            },
            Shape::Scalar(scalar) => self.decode_scalar(scalar)?,
            Shape::Tag(declaration) => {
                let rank = self.index(declaration.variants().count())?;
                let variant = declaration
                    .variants()
                    .nth(rank)
                    .ok_or_else(|| self.invalid("enum-rank"))?;
                Value::Enum(
                    EnumMember::construct(variant.clone(), rank as u32, self.bounds, self.storage)
                        .map_err(Refusal::Stopped)?,
                )
            }
            Shape::Product {
                declaration,
                fields,
                conforming,
            } => {
                let rank = if conforming.is_empty() {
                    0
                } else {
                    self.index(conforming.len() + 1)?
                };
                let (declaration, fields, outer) = if rank == 0 {
                    (*declaration, fields, None)
                } else {
                    let concrete = &conforming[rank - 1];
                    (
                        concrete.declaration,
                        &concrete.fields,
                        Some(Part::Subtype(concrete.declaration)),
                    )
                };
                let scope = enter(&mut self.path, [outer, None])?;
                push(Pending::Leave(scope))?;
                push(Pending::Product {
                    declaration,
                    count: fields.len(),
                })?;
                for field in fields.iter().rev() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    push(Pending::Field {
                        site: field.shape,
                        presence: field.presence,
                        edge: one(field.member.part()),
                    })?;
                }
                return Ok(None);
            }
            Shape::Sum {
                kind: Sum::Json(len),
                ..
            } => self.decode_json(Self::playback_length(*len))?,
            Shape::Sum { kind, arms } => {
                let rank = self.index(arms.len())?;
                let arm = &arms[rank];
                match (kind, arm.variant) {
                    (Sum::Option(declared), None) => push(Pending::Option {
                        declared,
                        present: rank != 0,
                    })?,
                    (Sum::Union(declaration), Some(variant)) => push(Pending::Union {
                        declaration,
                        variant,
                        count: arm.payload.len(),
                    })?,
                    _ => return Err(self.invalid("sum-declaration")),
                }
                for (position, site) in arm.payload.iter().enumerate().rev() {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    push(Pending::Node {
                        site: *site,
                        edge: two(Part::Arm(rank as u32), Part::Position(position as u32)),
                    })?;
                }
                return Ok(None);
            }
            Shape::Seq {
                elem,
                len,
                kind: Sequence::Collection(declared),
                ..
            } => {
                let count = self.length(Self::playback_length(*len))?;
                push(Pending::Collection { declared, count })?;
                for _ in 0..count {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    push(Pending::Node {
                        site: *elem,
                        edge: one(Part::Element),
                    })?;
                }
                return Ok(None);
            }
            Shape::Seq { len, kind, .. } => {
                self.decode_sequence(Self::playback_length(*len), kind)?
            }
            Shape::Map {
                key,
                value,
                len,
                declared: Some(declared),
            } => {
                let count = self.length(Self::playback_length(*len))?;
                push(Pending::Map { declared, count })?;
                for _ in 0..count {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    push(Pending::Node {
                        site: *value,
                        edge: one(Part::Value),
                    })?;
                    push(Pending::Node {
                        site: *key,
                        edge: one(Part::Key),
                    })?;
                }
                return Ok(None);
            }
            Shape::Map { declared: None, .. } => return Err(self.invalid("json-object-layout")),
            Shape::Ref { slots, .. } => {
                let rank = self.index(slots.len())?;
                let slot = &slots[rank];
                Value::Reference(
                    ObjectReference::construct(
                        slot.universe().clone(),
                        slot.object_type().clone(),
                        slot.object().clone(),
                        self.bounds,
                        self.storage,
                    )
                    .map_err(Refusal::Stopped)?,
                )
            }
        };
        Ok(Some(value))
    }

    fn pop_value(&self, decoded: &mut WorkStack<Decoded>) -> Result<Value, Refusal<'s>> {
        match decoded.pop() {
            Some(Decoded::Value(value)) => Ok(value),
            Some(Decoded::Slot(_)) | None => Err(self.invalid("playback-value")),
        }
    }

    fn pop_values(
        &mut self,
        decoded: &mut WorkStack<Decoded>,
        count: usize,
    ) -> Result<Vec<Value>, Refusal<'s>> {
        let mut values = self.vector(count)?;
        for _ in 0..count {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            values.push(self.pop_value(decoded)?);
        }
        values.reverse();
        Ok(values)
    }
}
