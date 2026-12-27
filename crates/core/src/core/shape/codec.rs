// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shared Shape playback representation and Exact conversion.

use filament_exact::{
    Bounds, CardinalityBound, EnumMember, FieldValue, OptionValue, Outcome, StorageBudget,
    StorageLease, UnionMember, UnionValue, Value,
};
use fsl_foundation::identity_text::WireLimits;

use super::{
    AdmittedShape, Extent, Field, IntegerDomain, Interval, Part, Presence, Refusal, Scalar,
    Sequence, Shape,
};

mod scalar;
mod sequence;

/// Ordered symbolic words retained under the original proof budget.
#[derive(Debug)]
pub struct Words {
    values: Vec<i128>,
    _storage: StorageLease,
}

impl Words {
    /// Physical evidence ordered by Shape, including tags and active lengths.
    pub fn values(&self) -> &[i128] {
        &self.values
    }
}

impl<'a> AdmittedShape<'a> {
    /// Encode a value using the established shape and no separate domain.
    pub fn encode(
        &self,
        value: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Words, Refusal<'a>> {
        let mut codec = Codec::new(bounds, storage, &[])?;
        codec.encode(self.shape(), value)?;
        Ok(Words {
            values: codec.output,
            _storage: codec.lease,
        })
    }

    /// Decode one complete shape report using the same checked encoding.
    pub fn decode(
        &self,
        words: &[i128],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Value, Refusal<'a>> {
        let mut codec = Codec::new(bounds, storage, words)?;
        let value = codec.decode(self.shape())?;
        if !codec.input.is_empty() {
            return Err(codec.invalid("extra-playback-words"));
        }
        Ok(value)
    }

    /// Apply the Exact equality law at this admitted shape.
    pub fn equal(
        &self,
        left: &Value,
        right: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<bool, Refusal<'a>> {
        self.encode(left, bounds, storage)?;
        self.encode(right, bounds, storage)?;
        complete(filament_exact::planned_equality(
            left, right, bounds, storage,
        ))
    }

    /// Test membership using Exact's collection and map key identity law.
    pub fn contains(
        &self,
        needle: &Value,
        collection: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<bool, Refusal<'a>> {
        self.encode(collection, bounds, storage)?;
        let mut codec = Codec::new(bounds, storage, &[])?;
        let mut compare = |shape, values: &mut dyn Iterator<Item = &Value>| {
            codec.encode(shape, needle)?;
            for value in values {
                if complete(filament_exact::member_equal(needle, value, bounds, storage))? {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        match (self.shape(), collection) {
            (
                Shape::Seq {
                    elem,
                    kind: Sequence::Collection(_),
                    ..
                },
                Value::Collection(values),
            ) => compare(elem, &mut values.elements().iter()),
            (Shape::Map { key, .. }, Value::Map(values)) => {
                compare(key, &mut values.entries().iter().map(|(key, _)| key))
            }
            (
                Shape::Bool
                | Shape::Scalar(_)
                | Shape::Tag(_)
                | Shape::Product { .. }
                | Shape::Sum { .. }
                | Shape::Seq { .. }
                | Shape::Map { .. }
                | Shape::Ref { .. },
                _,
            ) => Err(Refusal::Unsupported {
                path: Vec::new(),
                kind: "collection-membership",
            }),
        }
    }
}

pub(super) fn complete<'a, T>(outcome: Outcome<T>) -> Result<T, Refusal<'a>> {
    match outcome {
        Outcome::Completed(value) => Ok(value),
        Outcome::Stopped(stop) => Err(Refusal::Stopped(stop)),
    }
}

struct Codec<'s, 'c> {
    bounds: &'c Bounds,
    storage: &'c StorageBudget,
    lease: StorageLease,
    input: &'c [i128],
    output: Vec<i128>,
    path: Vec<Part<'s>>,
}

impl<'s, 'c> Codec<'s, 'c> {
    fn new(
        bounds: &'c Bounds,
        storage: &'c StorageBudget,
        input: &'c [i128],
    ) -> Result<Self, Refusal<'s>> {
        Ok(Self {
            bounds,
            storage,
            lease: storage.reserve(0).map_err(Refusal::Stopped)?,
            input,
            output: Vec::new(),
            path: Vec::new(),
        })
    }

    fn encode(&mut self, shape: &Shape<'s>, value: &Value) -> Result<(), Refusal<'s>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        match shape {
            Shape::Bool => match value {
                Value::Boolean(value) => self.push(i128::from(u8::from(*value))),
                _ => Err(self.invalid("boolean")),
            },
            Shape::Scalar(scalar) => self.encode_scalar(scalar, value),
            Shape::Tag(declaration) => {
                let Value::Enum(value) = value else {
                    return Err(self.invalid("enum"));
                };
                let rank = declaration
                    .checked_rank(value.variant(), self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?
                    .ok_or_else(|| self.invalid("enum-variant"))?;
                if value.rank() != rank {
                    return Err(self.invalid("enum-rank"));
                }
                self.push(i128::from(rank))
            }
            Shape::Product {
                declaration,
                fields,
                conforming,
            } => {
                let Value::Composite(value) = value else {
                    return Err(self.invalid("product"));
                };
                if value.declaration() == *declaration {
                    if !conforming.is_empty() {
                        self.push(0)?;
                    }
                    return self.encode_slots(fields, value.slots());
                }
                let (rank, concrete) = conforming
                    .iter()
                    .enumerate()
                    .find(|(_, candidate)| candidate.declaration == value.declaration())
                    .ok_or_else(|| self.invalid("product-declaration"))?;
                self.push(rank as i128 + 1)?;
                self.at(Part::Subtype(concrete.declaration), |ctx| {
                    ctx.encode_slots(&concrete.fields, value.slots())
                })
            }
            Shape::Sum {
                declaration,
                option_payload,
                arms,
            } => {
                let (tag, payload) = match (declaration, option_payload, value) {
                    (None, Some(_), Value::Option(value)) => (
                        usize::from(value.payload().is_some()),
                        value
                            .payload()
                            .map(std::slice::from_ref)
                            .unwrap_or_default(),
                    ),
                    (Some(declaration), None, Value::Union(value))
                        if value.declaration() == *declaration =>
                    {
                        let tag = arms
                            .iter()
                            .position(|arm| arm.variant == Some(value.variant()))
                            .ok_or_else(|| self.invalid("union-variant"))?;
                        (tag, value.payload())
                    }
                    _ => return Err(self.invalid("sum-declaration")),
                };
                let arm = arms.get(tag).ok_or_else(|| self.invalid("sum-tag"))?;
                if arm.payload.len() != payload.len() {
                    return Err(self.invalid("sum-arity"));
                }
                self.push(tag as i128)?;
                self.at(Part::Arm(tag as u32), |ctx| {
                    for (position, (shape, value)) in arm.payload.iter().zip(payload).enumerate() {
                        ctx.at(Part::Position(position as u32), |ctx| {
                            ctx.encode(shape, value)
                        })?;
                    }
                    Ok(())
                })
            }
            Shape::Seq {
                elem, len, kind, ..
            } => self.encode_sequence(elem, Self::playback_length(*len), kind, value),
            Shape::Map {
                key,
                value: result,
                len,
                declared,
            } => {
                let Value::Map(value) = value else {
                    return Err(self.invalid("map"));
                };
                if value.map_type() != *declared {
                    return Err(self.invalid("map-declaration"));
                }
                self.push_length(Self::playback_length(*len), value.entries().len())?;
                for (k, v) in value.entries() {
                    self.at(Part::Key, |ctx| ctx.encode(key, k))?;
                    self.at(Part::Value, |ctx| ctx.encode(result, v))?;
                }
                Ok(())
            }
            Shape::Ref { slots, .. } => {
                let Value::Reference(value) = value else {
                    return Err(self.invalid("reference"));
                };
                let rank = slots
                    .iter()
                    .position(|slot| slot == value)
                    .ok_or_else(|| self.invalid("reference-identity"))?;
                self.push(rank as i128)
            }
        }
    }

    fn decode(&mut self, shape: &Shape<'s>) -> Result<Value, Refusal<'s>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        match shape {
            Shape::Bool => match self.take()? {
                0 => Ok(Value::Boolean(false)),
                1 => Ok(Value::Boolean(true)),
                _ => Err(self.invalid("boolean")),
            },
            Shape::Scalar(scalar) => self.decode_scalar(scalar),
            Shape::Tag(declaration) => {
                let rank = self.index(declaration.variants().count())?;
                let variant = declaration
                    .variants()
                    .nth(rank)
                    .ok_or_else(|| self.invalid("enum-rank"))?;
                EnumMember::construct(variant.clone(), rank as u32, self.bounds, self.storage)
                    .map(Value::Enum)
                    .map_err(Refusal::Stopped)
            }
            Shape::Product {
                declaration,
                fields,
                conforming,
            } => {
                if conforming.is_empty() {
                    return self.decode_slots(declaration, fields);
                }
                let rank = self.index(conforming.len() + 1)?;
                if rank == 0 {
                    return self.decode_slots(declaration, fields);
                }
                let concrete = &conforming[rank - 1];
                self.at(Part::Subtype(concrete.declaration), |ctx| {
                    ctx.decode_slots(concrete.declaration, &concrete.fields)
                })
            }
            Shape::Sum {
                declaration,
                option_payload,
                arms,
            } => {
                let tag = self.index(arms.len())?;
                let arm = &arms[tag];
                let mut payload = self.vector(arm.payload.len())?;
                self.at(Part::Arm(tag as u32), |ctx| {
                    for (position, shape) in arm.payload.iter().enumerate() {
                        payload.push(
                            ctx.at(Part::Position(position as u32), |ctx| ctx.decode(shape))?,
                        );
                    }
                    Ok(())
                })?;
                complete(match (declaration, option_payload, arm.variant) {
                    (None, Some(value_type), None) => {
                        let value_type = value_type
                            .checked_copy(self.bounds, self.storage)
                            .map_err(Refusal::Stopped)?;
                        OptionValue::construct_admitted(
                            value_type,
                            payload.pop(),
                            self.bounds,
                            self.storage,
                        )
                    }
                    (Some(declaration), None, Some(variant)) => {
                        let member = UnionMember::construct(
                            (*declaration).clone(),
                            variant.case().to_owned(),
                            self.bounds,
                            self.storage,
                        )
                        .map_err(Refusal::Stopped)?;
                        UnionValue::construct_admitted(member, payload, self.bounds, self.storage)
                    }
                    _ => return Err(self.invalid("sum-declaration")),
                })
            }
            Shape::Seq {
                elem, len, kind, ..
            } => self.decode_sequence(elem, Self::playback_length(*len), kind),
            Shape::Map {
                key,
                value,
                len,
                declared,
            } => {
                let count = self.length(Self::playback_length(*len))?;
                let mut entries = self.vector(count)?;
                for _ in 0..count {
                    let k = self.at(Part::Key, |ctx| ctx.decode(key))?;
                    let v = self.at(Part::Value, |ctx| ctx.decode(value))?;
                    entries.push((k, v));
                }
                let declared = declared
                    .checked_copy(self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                filament_exact::from_admitted_map(declared, entries, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)
            }
            Shape::Ref { slots, .. } => {
                let rank = self.index(slots.len())?;
                let slot = &slots[rank];
                filament_exact::ObjectReference::construct(
                    slot.universe().clone(),
                    slot.object_type().clone(),
                    slot.object().clone(),
                    self.bounds,
                    self.storage,
                )
                .map(Value::Reference)
                .map_err(Refusal::Stopped)
            }
        }
    }

    fn encode_slots(
        &mut self,
        fields: &[Field<'s>],
        slots: &[FieldValue],
    ) -> Result<(), Refusal<'s>> {
        if fields.len() != slots.len() {
            return Err(self.invalid("product-arity"));
        }
        for (field, slot) in fields.iter().zip(slots) {
            self.at(field.member.part(), |ctx| match slot {
                FieldValue::Present(value) => {
                    if field.presence != Presence::Required {
                        ctx.push(0)?;
                    }
                    ctx.encode(&field.shape, value)
                }
                FieldValue::Absent if field.presence.allows_absent() => ctx.push(1),
                FieldValue::Null if field.presence.allows_null() => ctx.push(2),
                FieldValue::Absent | FieldValue::Null => Err(ctx.invalid("field-presence")),
            })?;
        }
        Ok(())
    }

    fn decode_slots(
        &mut self,
        declaration: &filament_exact::NodeKey,
        fields: &[Field<'s>],
    ) -> Result<Value, Refusal<'s>> {
        let mut slots = self.vector(fields.len())?;
        for field in fields {
            let slot = self.at(field.member.part(), |ctx| {
                let tag = if field.presence == Presence::Required {
                    0
                } else {
                    ctx.take()?
                };
                match tag {
                    0 => ctx.decode(&field.shape).map(FieldValue::Present),
                    1 if field.presence.allows_absent() => Ok(FieldValue::Absent),
                    2 if field.presence.allows_null() => Ok(FieldValue::Null),
                    _ => Err(ctx.invalid("field-presence")),
                }
            })?;
            slots.push(slot);
        }
        complete(filament_exact::from_admitted_slots(
            declaration.clone(),
            slots.into_boxed_slice(),
            self.bounds,
            self.storage,
        ))
    }

    fn at<T>(
        &mut self,
        part: Part<'s>,
        f: impl FnOnce(&mut Self) -> Result<T, Refusal<'s>>,
    ) -> Result<T, Refusal<'s>> {
        self.path.push(part);
        let result = f(self);
        self.path.pop();
        result
    }

    fn check_length(&self, bound: CardinalityBound, length: usize) -> Result<(), Refusal<'s>> {
        let length = u64::try_from(length).map_err(|_| self.invalid("length"))?;
        if !(bound.minimum()..=bound.maximum()).contains(&length) {
            return Err(self.invalid("length"));
        }
        self.bounds
            .check(filament_exact::LimitKind::ValueOccurrences, length)
            .map_err(Refusal::Stopped)
    }

    fn playback_length(extent: Extent) -> CardinalityBound {
        match extent {
            Extent::Bounded(bound) => bound,
            Extent::Unbounded => CardinalityBound::at_most(u64::MAX),
        }
    }

    fn push_length(&mut self, bound: CardinalityBound, length: usize) -> Result<(), Refusal<'s>> {
        self.check_length(bound, length)?;
        self.push(length as i128)
    }

    fn index(&mut self, exclusive: usize) -> Result<usize, Refusal<'s>> {
        let index = usize::try_from(self.take()?).map_err(|_| self.invalid("word-index"))?;
        (index < exclusive)
            .then_some(index)
            .ok_or_else(|| self.invalid("word-index"))
    }

    fn length(&mut self, bound: CardinalityBound) -> Result<usize, Refusal<'s>> {
        let length = usize::try_from(self.take()?).map_err(|_| self.invalid("length"))?;
        self.check_length(bound, length)?;
        Ok(length)
    }

    fn push(&mut self, word: i128) -> Result<(), Refusal<'s>> {
        self.reserve::<i128>(1)?;
        self.output
            .try_reserve_exact(1)
            .map_err(|_| self.invalid("word-capacity"))?;
        self.output.push(word);
        Ok(())
    }

    fn take(&mut self) -> Result<i128, Refusal<'s>> {
        let (&word, rest) = self
            .input
            .split_first()
            .ok_or_else(|| self.invalid("missing-word"))?;
        self.input = rest;
        Ok(word)
    }

    fn vector<T>(&mut self, count: usize) -> Result<Vec<T>, Refusal<'s>> {
        self.reserve::<T>(count)?;
        let mut result = Vec::new();
        result
            .try_reserve_exact(count)
            .map_err(|_| self.invalid("word-capacity"))?;
        Ok(result)
    }

    fn reserve<T>(&mut self, count: usize) -> Result<(), Refusal<'s>> {
        let bytes = count
            .checked_mul(std::mem::size_of::<T>())
            .and_then(|bytes| u64::try_from(bytes).ok())
            .and_then(|bytes| self.lease.bytes().checked_add(bytes))
            .ok_or_else(|| self.invalid("word-capacity"))?;
        self.lease.resize(bytes).map_err(Refusal::Stopped)
    }

    fn invalid(&self, kind: &'static str) -> Refusal<'s> {
        Refusal::Unsupported {
            path: self.path.clone(),
            kind,
        }
    }
}

impl Presence {
    fn allows_absent(self) -> bool {
        matches!(self, Self::Optional | Self::OptionalNullable)
    }

    fn allows_null(self) -> bool {
        matches!(self, Self::Nullable | Self::OptionalNullable)
    }
}
