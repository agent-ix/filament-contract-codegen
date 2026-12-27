// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shared Shape playback representation and Exact conversion.

use filament_exact::{Bounds, CardinalityBound, Outcome, StorageBudget, StorageLease, Value};
use fsl_foundation::identity_text::WireLimits;
use ix_trace_rs::implements;

use super::traversal::{enter, WorkStack};
use super::{
    AdmittedShape, Extent, IntegerDomain, Interval, Part, Presence, Refusal, Scalar, Sequence,
    Shape, Site,
};

mod decode;
mod encode;
mod json;
mod scalar;
mod sequence;

/// Ordered symbolic words retained under the original proof budget.
#[derive(Debug)]
pub struct Words(WorkStack<i128>);

impl Words {
    /// Physical evidence ordered by Shape, including tags and active lengths.
    pub fn values(&self) -> &[i128] {
        self.0.as_slice()
    }
}

impl<'a> AdmittedShape<'a> {
    /// Encode a value using the established shape and no separate domain.
    #[implements("FR-022-AC-46")]
    pub fn encode(
        &self,
        value: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Words, Refusal<'a>> {
        let mut codec = Codec::new(bounds, storage, &[])?;
        codec.encode_value(self, Site(0), value)?;
        Ok(Words(codec.output))
    }

    /// Decode one complete shape report using the same checked encoding.
    #[implements("FR-022-AC-46")]
    pub fn decode(
        &self,
        words: &[i128],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Value, Refusal<'a>> {
        let mut codec = Codec::new(bounds, storage, words)?;
        let value = codec.decode_value(self)?;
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
        let mut compare = |site, values: &mut dyn Iterator<Item = &Value>| {
            codec.encode_value(self, site, needle)?;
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
            ) => compare(*elem, &mut values.elements().iter()),
            (
                Shape::Map {
                    key,
                    declared: Some(_),
                    ..
                },
                Value::Map(values),
            ) => compare(*key, &mut values.entries().iter().map(|(key, _)| key)),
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
            ) => Err(codec.invalid("collection-membership")),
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
    output: WorkStack<i128>,
    path: WorkStack<Part<'s>>,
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
            output: WorkStack::new(storage).map_err(Refusal::Stopped)?,
            path: WorkStack::new(storage).map_err(Refusal::Stopped)?,
        })
    }

    fn at<T>(
        &mut self,
        part: Part<'s>,
        f: impl FnOnce(&mut Self) -> Result<T, Refusal<'s>>,
    ) -> Result<T, Refusal<'s>> {
        let start = enter(&mut self.path, super::traversal::one(part))?;
        let result = f(self);
        self.path.truncate(start);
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
        self.output.push(word).map_err(Refusal::Stopped)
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
            path: self.path.as_slice().to_vec(),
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
