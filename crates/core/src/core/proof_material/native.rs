// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exact native byte carriers with the caller's original finite input capacity.

use std::ops::Range;

use filament_exact::{
    admit_text, Bounds, Decimal, Integer, IntegerInterval, LimitKind, NativeIntegerInterval,
    ObjectId, ObjectReference, Outcome, Rational, Stop, StorageBudget, StorageLease, TextPayload,
    TextProfile, TextProvenance, Value, ValueType,
};
use fsl_package_read::ProofPopulationScope;
use fsl_proof_ir::{
    shape::{Extent, ScalarLaw, Shape},
    term::SiteId,
};

use super::{
    capacity_stop, clock::ClockWords, decode_integer, encode_integer, finite::Output,
    funded_capacity, json_arena::JsonArena, quantity::QuantityWords, signed_word, IntegerOffset,
    MaterialError,
};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Debug)]
pub(super) enum NativeLayout {
    Text {
        raw: ByteWords,
        is_literal: usize,
        spelling: ByteWords,
    },
    Json(JsonArena),
    String(ByteWords),
    Bytes(ByteWords),
    Integer(ByteWords),
    IntegerOffset(IntegerOffset),
    Rational(RationalWords),
    Quantity(QuantityWords),
    Clock(ClockWords),
    Decimal {
        coefficient: ByteWords,
        scale: usize,
    },
    FixedScaleDecimal {
        coefficient: Range<usize>,
        scale: u32,
    },
    Reference {
        identity: usize,
        object: Option<ByteWords>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct ByteWords {
    length: usize,
    capacity: u64,
    words: Range<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct RationalWords {
    numerator: ByteWords,
    denominator: ByteWords,
}

impl NativeLayout {
    pub(super) fn plan<'a>(
        shape: &Shape<'a>,
        site: SiteId,
        domain: Option<&ValueType>,
        scope: Option<ProofPopulationScope<'a>>,
        activity: Activity,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
    ) -> Result<Option<Self>, MaterialError<'a>> {
        let (bounds, storage) = execution;
        let byte_limit = bounds.limits().text_input_bytes;
        if let Shape::Ref(reference) = shape {
            let mut count = 0u64;
            let complete = reference.visit_concrete_members(bounds, storage, |_, _| {
                count = count.checked_add(1).ok_or_else(capacity_stop)?;
                Ok(())
            })?;
            if !complete {
                return Err(MaterialError::RequiresReferenceDomain(site));
            }
            let (identity, object) = if let Some(maximum) = count.checked_sub(1) {
                let identity = output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum,
                    },
                    activity,
                    bounds,
                )?;
                (
                    identity,
                    Some(ByteWords::plan(byte_limit, activity, bounds, output)?),
                )
            } else {
                (output.word(Domain::Never, activity, bounds)?, None)
            };
            return Ok(Some(Self::Reference { identity, object }));
        }
        match shape {
            Shape::Scalar(ScalarLaw::ClockReference) => {
                let scope = scope.ok_or(MaterialError::RequiresReferenceDomain(site))?;
                return Ok(Some(Self::Clock(ClockWords::plan(
                    scope, site, activity, execution, output,
                )?)));
            }
            Shape::Scalar(ScalarLaw::Quantity(quantity)) => {
                return QuantityWords::plan(*quantity, site, activity, execution, output)
                    .map(|plan| plan.map(Self::Quantity));
            }
            Shape::Scalar(ScalarLaw::Integral(Extent::Mathematical)) => {
                // An original constant has one possible value and needs no
                // draw, even when its checked type is the unbounded Integer.
                if let Some(value) = output.integer_constant() {
                    let interval = NativeIntegerInterval::new(value, value)
                        .map_err(|_| MaterialError::UnsupportedSite(site))?;
                    let offset = IntegerOffset::plan(interval, activity, bounds, output)?;
                    return Ok(Some(Self::IntegerOffset(offset)));
                }
            }
            Shape::Scalar(ScalarLaw::Integral(Extent::Finite(domain))) => {
                match NativeIntegerInterval::try_from(*domain) {
                    Ok(interval) if output.integer_offsets() => {
                        let offset = IntegerOffset::plan(interval, activity, bounds, output)?;
                        return Ok(Some(Self::IntegerOffset(offset)));
                    }
                    Ok(_) => {}
                    Err(_) => {
                        let capacity = interval_capacity(domain, bounds)?;
                        return Ok(Some(Self::Integer(ByteWords::plan(
                            capacity, activity, bounds, output,
                        )?)));
                    }
                }
            }
            Shape::Scalar(ScalarLaw::Fraction(domain))
                if [domain.numerator(), domain.denominator()]
                    .into_iter()
                    .any(|interval| NativeIntegerInterval::try_from(interval).is_err()) =>
            {
                let numerator = interval_capacity(domain.numerator(), bounds)?;
                let denominator = interval_capacity(domain.denominator(), bounds)?;
                return Ok(Some(Self::Rational(RationalWords::plan(
                    numerator,
                    denominator,
                    activity,
                    bounds,
                    output,
                )?)));
            }
            _ => {}
        }
        match domain {
            Some(ValueType::Decimal(domain)) if output.existing_clause() => {
                let unsupported = || MaterialError::UnsupportedSite(site);
                if domain.min_scale() != domain.max_scale() {
                    return Err(unsupported());
                }
                let minimum = signed_word(domain.lower()).ok_or_else(unsupported)?;
                let maximum = signed_word(domain.upper()).ok_or_else(unsupported)?;
                let low = output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum: u64::MAX,
                    },
                    activity,
                    bounds,
                )?;
                let high = output.word(
                    Domain::SignedHigh {
                        low,
                        minimum,
                        maximum,
                    },
                    activity,
                    bounds,
                )?;
                Ok(Some(Self::FixedScaleDecimal {
                    coefficient: low..high + 1,
                    scale: domain.max_scale(),
                }))
            }
            Some(ValueType::Decimal(_)) => {
                let capacity = coefficient_capacity(bounds)?;
                let coefficient = ByteWords::plan(capacity, activity, bounds, output)?;
                let scale = output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum: u64::from(u32::MAX),
                    },
                    activity,
                    bounds,
                )?;
                Ok(Some(Self::Decimal { coefficient, scale }))
            }
            Some(ValueType::Text(text)) => {
                let raw_scalar_bytes = bounds.limits().text_scalars.saturating_mul(4);
                let mut capacity = byte_limit.min(raw_scalar_bytes);
                capacity = match text.profile() {
                    TextProfile::BinaryUtf8 => capacity.min(text.max()),
                    TextProfile::UnicodeScalars => capacity.min(text.max().saturating_mul(4)),
                    TextProfile::Nfc | TextProfile::Nfd | TextProfile::Nfkc | TextProfile::Nfkd => {
                        capacity
                    }
                };
                let raw = ByteWords::plan(capacity, activity, bounds, output)?;
                let is_literal = output.word(Domain::Boolean, activity, bounds)?;
                let spelling = ByteWords::plan(
                    byte_limit,
                    Activity::When {
                        controller: is_literal,
                        minimum: 1,
                        maximum: 1,
                    },
                    bounds,
                    output,
                )?;
                Ok(Some(Self::Text {
                    raw,
                    is_literal,
                    spelling,
                }))
            }
            Some(ValueType::JsonObject) => {
                Ok(Some(Self::Json(JsonArena::plan(activity, bounds, output)?)))
            }
            Some(ValueType::String) => Ok(Some(Self::String(ByteWords::plan(
                byte_limit.min(bounds.limits().text_scalars.saturating_mul(4)),
                activity,
                bounds,
                output,
            )?))),
            Some(ValueType::Bytes) => Ok(Some(Self::Bytes(ByteWords::plan(
                byte_limit, activity, bounds, output,
            )?))),
            _ => Ok(None),
        }
    }

    pub(super) fn pack(
        &self,
        shape: &Shape<'_>,
        value: &Value,
        slots: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, filament_exact::Stop> {
        bounds.poll()?;
        match (self, value) {
            (
                Self::Text {
                    raw,
                    is_literal,
                    spelling,
                },
                Value::Text(text),
            ) => {
                let payload = text.payload();
                if raw.pack(payload.bytes(), slots, bounds)?.is_none() {
                    return Ok(None);
                }
                match payload.provenance() {
                    TextProvenance::Runtime => {
                        slots[*is_literal] = Word::Boolean(false);
                        Ok(Some(()))
                    }
                    TextProvenance::SourceLiteral(source) => {
                        bounds.check(
                            LimitKind::TextInputBytes,
                            filament_exact::length_amount(source.len()),
                        )?;
                        slots[*is_literal] = Word::Boolean(true);
                        spelling.pack(source.as_bytes(), slots, bounds)
                    }
                }
            }
            (Self::Json(physical), Value::JsonObject(original)) => {
                physical.pack(original, slots, bounds, storage)
            }
            (Self::String(physical), Value::String(original)) => {
                physical.pack_input(original.as_str().as_bytes(), slots, bounds)
            }
            (Self::Bytes(physical), Value::Bytes(original)) => {
                physical.pack_input(original.as_slice(), slots, bounds)
            }
            (Self::Integer(physical), Value::Integer(original)) => {
                physical.pack_coefficient(original, slots, bounds, storage)
            }
            (Self::IntegerOffset(physical), Value::Integer(original)) => {
                Ok(physical.pack(original, slots))
            }
            (Self::Rational(physical), Value::Rational(original)) => {
                physical.pack(original, slots, bounds, storage)
            }
            (Self::Quantity(physical), Value::Quantity(original)) => {
                let Shape::Scalar(ScalarLaw::Quantity(domain)) = shape else {
                    return Ok(None);
                };
                physical.pack(*domain, original, slots, bounds, storage)
            }
            (Self::Clock(physical), Value::ClockReference(reference)) => {
                physical.pack(reference, slots, bounds)
            }
            (Self::Decimal { coefficient, scale }, Value::Decimal(original)) => {
                let raw = original.representation();
                slots[*scale] = Word::I64(i64::from(raw.scale()));
                coefficient.pack_coefficient(raw.coefficient(), slots, bounds, storage)
            }
            (Self::FixedScaleDecimal { coefficient, scale }, Value::Decimal(original)) => {
                let representation = original.representation();
                if representation.scale() != *scale {
                    return Ok(None);
                }
                Ok(signed_word(representation.coefficient())
                    .and_then(|word| encode_integer(word, &mut slots[coefficient.clone()])))
            }
            (Self::Reference { .. }, Value::Reference(value)) => {
                self.pack_reference(shape, value, slots, bounds, storage)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn pack_reference(
        &self,
        shape: &Shape<'_>,
        value: &ObjectReference,
        slots: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, filament_exact::Stop> {
        let (
            Self::Reference {
                identity,
                object: Some(object),
            },
            Shape::Ref(reference),
        ) = (self, shape)
        else {
            return Ok(None);
        };
        let mut next = 0u64;
        let mut rank = None;
        let complete = reference.visit_concrete_members(bounds, storage, |actual, universe| {
            if value.object_type() == actual && value.universe() == universe {
                rank = Some(next);
            }
            next = next.checked_add(1).ok_or_else(capacity_stop)?;
            Ok(())
        })?;
        let Some(rank) = rank.filter(|_| complete) else {
            return Ok(None);
        };
        slots[*identity] = Word::I64(rank.cast_signed());
        object.pack_input(value.object().as_str().as_bytes(), slots, bounds)
    }

    pub(super) fn reify<'a>(
        &self,
        shape: &Shape<'a>,
        original: Option<&ValueType>,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Value, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        if let (
            Self::Reference {
                identity,
                object: Some(object),
            },
            Shape::Ref(reference),
        ) = (self, shape)
        {
            let Word::I64(rank) = slots[*identity] else {
                return Err(invalid());
            };
            let rank = rank.cast_unsigned();
            let mut next = 0u64;
            let mut selected = None;
            let complete =
                reference.visit_concrete_members(bounds, storage, |actual, universe| {
                    if rank == next {
                        selected = Some((actual.clone(), universe.clone()));
                    }
                    next = next.checked_add(1).ok_or_else(capacity_stop)?;
                    Ok(())
                })?;
            if !complete {
                return Err(MaterialError::RequiresReferenceDomain(site));
            }
            let (actual, universe) = selected.ok_or_else(invalid)?;
            let (bytes, _lease) = object.unpack(slots, site, bounds, storage)?;
            let key = String::from_utf8(bytes).map_err(|_| invalid())?;
            let object = ObjectId::construct(key, bounds, storage)?;
            return Ok(Value::Reference(ObjectReference::construct(
                universe, actual, object, bounds, storage,
            )?));
        }
        match (self, original) {
            (
                Self::Text {
                    raw,
                    is_literal,
                    spelling,
                },
                Some(ValueType::Text(text)),
            ) => {
                let (raw, _raw_lease) = raw.unpack(slots, site, bounds, storage)?;
                let (source, _source_lease) = match slots[*is_literal] {
                    Word::Boolean(true) => {
                        let (source, lease) = spelling.unpack(slots, site, bounds, storage)?;
                        (Some(source), Some(lease))
                    }
                    Word::Boolean(false) => (None, None),
                    _ => return Err(invalid()),
                };
                let raw = std::str::from_utf8(&raw).map_err(|_| invalid())?;
                let spelling = source
                    .as_deref()
                    .map(std::str::from_utf8)
                    .transpose()
                    .map_err(|_| invalid())?;
                let payload = TextPayload::construct(raw, spelling, bounds, storage)?;
                match admit_text(&payload, text, bounds, storage) {
                    Outcome::Completed(value) => Ok(Value::Text(value)),
                    Outcome::Stopped(stop) => Err(stop.into()),
                }
            }
            (Self::Json(physical), Some(ValueType::JsonObject)) => physical
                .reify(slots, site, bounds, storage)
                .map(Value::JsonObject),
            (Self::String(physical), Some(ValueType::String)) => {
                let (bytes, _lease) = physical.unpack(slots, site, bounds, storage)?;
                let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
                Value::string(text, bounds, storage).map_err(Into::into)
            }
            (Self::Bytes(physical), Some(ValueType::Bytes)) => {
                let (bytes, _lease) = physical.unpack(slots, site, bounds, storage)?;
                Value::bytes(&bytes, bounds, storage).map_err(Into::into)
            }
            (Self::Integer(physical), Some(ValueType::Int(_))) => Ok(Value::Integer(
                physical.reify_coefficient(slots, site, bounds, storage)?,
            )),
            (Self::IntegerOffset(physical), _)
                if matches!(shape, Shape::Scalar(ScalarLaw::Integral(_))) =>
            {
                Ok(Value::Integer(physical.reify(slots).ok_or_else(invalid)?))
            }
            (Self::Rational(physical), Some(ValueType::Rational(_))) => Ok(Value::Rational(
                physical.reify(slots, site, bounds, storage)?,
            )),
            (Self::Quantity(physical), _) => {
                let Shape::Scalar(ScalarLaw::Quantity(domain)) = shape else {
                    return Err(invalid());
                };
                Ok(Value::Quantity(
                    physical.reify(*domain, slots, site, bounds, storage)?,
                ))
            }
            (Self::Clock(physical), Some(ValueType::ClockReference)) => Ok(Value::ClockReference(
                physical.reify(slots, site, bounds, storage)?,
            )),
            (Self::Decimal { coefficient, scale }, Some(ValueType::Decimal(_))) => {
                let coefficient = coefficient.reify_coefficient(slots, site, bounds, storage)?;
                let Word::I64(scale) = slots[*scale] else {
                    return Err(invalid());
                };
                let scale = u32::try_from(scale).map_err(|_| invalid())?;
                Ok(Value::Decimal(Decimal::from_coefficient(
                    coefficient,
                    scale,
                    bounds,
                    storage,
                )?))
            }
            (Self::FixedScaleDecimal { coefficient, scale }, Some(ValueType::Decimal(_))) => {
                let coefficient =
                    decode_integer(&slots[coefficient.clone()]).ok_or_else(invalid)?;
                Ok(Value::Decimal(Decimal::from_coefficient(
                    Integer::from(coefficient),
                    *scale,
                    bounds,
                    storage,
                )?))
            }
            _ => Err(invalid()),
        }
    }

    pub(super) fn fixed_decimal_scale(&self) -> Option<u32> {
        match self {
            Self::FixedScaleDecimal { scale, .. } => Some(*scale),
            _ => None,
        }
    }
}

pub(super) fn coefficient_capacity(bounds: &Bounds) -> Result<u64, Stop> {
    let limits = bounds.limits();
    limits
        .decimal_digits
        .min(limits.integer_bits)
        .checked_add(1)
        .ok_or_else(capacity_stop)
}

pub(super) fn interval_capacity(domain: &IntegerInterval, bounds: &Bounds) -> Result<u64, Stop> {
    let bits = domain
        .lower()
        .magnitude_bits()
        .max(domain.upper().magnitude_bits());
    let digits = coefficient_capacity(bounds)?;
    Ok(digits.min(bits.saturating_add(1)))
}

fn coefficient_bounds(original: &Bounds, output_bytes: u64) -> Bounds {
    // Exact's canonical number carrier takes a byte ceiling for its temporary spelling.
    // The original numeric limits determine that capacity, while cancellation and storage stay shared.
    let mut limits = *original.limits();
    limits.text_input_bytes = output_bytes;
    Bounds::new(limits, original.cancel().clone())
}

impl RationalWords {
    pub(super) fn plan<'a>(
        numerator: u64,
        denominator: u64,
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        Ok(Self {
            numerator: ByteWords::plan(numerator, activity, bounds, output)?,
            denominator: ByteWords::plan(denominator, activity, bounds, output)?,
        })
    }

    pub(super) fn pack(
        &self,
        rational: &Rational,
        slots: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        if self
            .numerator
            .pack_coefficient(rational.numerator(), slots, bounds, storage)?
            .is_none()
        {
            return Ok(None);
        }
        self.denominator
            .pack_coefficient(rational.denominator(), slots, bounds, storage)
    }

    pub(super) fn reify<'a>(
        &self,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Rational, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let numerator = self
            .numerator
            .reify_coefficient(slots, site, bounds, storage)?;
        let denominator = self
            .denominator
            .reify_coefficient(slots, site, bounds, storage)?;
        let rational = match Rational::from_parts(&numerator, &denominator, bounds, storage) {
            Ok(rational) => rational,
            Err(Stop::Semantic(_)) => return Err(invalid()),
            Err(stop) => return Err(stop.into()),
        };
        if rational.numerator() != &numerator || rational.denominator() != &denominator {
            return Err(invalid());
        }
        Ok(rational)
    }
}

impl ByteWords {
    /// Admit just the active String spelling, over the existing packed byte draws.
    pub(super) fn write_string_admission<'a>(
        &self,
        writer: &mut impl std::fmt::Write,
        start: usize,
        site: SiteId,
        bounds: &Bounds,
    ) -> Result<(), MaterialError<'a>> {
        let refuse = |_| MaterialError::EmitSite(site);
        let length = super::draw_binding(start + self.length);
        writeln!(
            writer,
            "if cg_active_{} {{\nlet mut cg_string_utf8 = CgStringUtf8::new();",
            start + self.length,
        )
        .map_err(refuse)?;
        for (index, word) in self.words.clone().enumerate() {
            bounds.poll()?;
            let offset = index as u64 * 8;
            let word = super::draw_binding(start + word);
            writeln!(
                writer,
                "cg_string_utf8.word({word}, ({length} as u64).saturating_sub({offset}_u64));",
            )
            .map_err(refuse)?;
        }
        writeln!(
            writer,
            "kani::assume(cg_string_utf8.admits({}_u64));\n}}",
            bounds.limits().text_scalars,
        )
        .map_err(refuse)
    }

    pub(super) fn word_range(&self) -> Range<usize> {
        self.length..self.words.end
    }

    pub(super) fn pack_input(
        &self,
        bytes: &[u8],
        slots: &mut [Word],
        bounds: &Bounds,
    ) -> Result<Option<()>, Stop> {
        bounds.check(
            LimitKind::TextInputBytes,
            filament_exact::length_amount(bytes.len()),
        )?;
        self.pack(bytes, slots, bounds)
    }

    pub(super) fn pack_coefficient(
        &self,
        integer: &Integer,
        slots: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        let spelling =
            integer.to_decimal_text(&coefficient_bounds(bounds, self.capacity), storage)?;
        self.pack(spelling.as_str().as_bytes(), slots, bounds)
    }

    pub(super) fn reify_coefficient<'a>(
        &self,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Integer, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let (bytes, _lease) = self.unpack(slots, site, bounds, storage)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        match Integer::parse_canonical(text, &coefficient_bounds(bounds, self.capacity), storage) {
            Ok(coefficient) => Ok(coefficient),
            Err(Stop::Semantic(_)) => Err(invalid()),
            Err(stop) => Err(stop.into()),
        }
    }

    pub(super) fn plan<'a>(
        capacity: u64,
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        let word_count = usize::try_from(capacity.div_ceil(8)).map_err(|_| capacity_stop())?;
        output.preflight_words(word_count.checked_add(1).ok_or_else(capacity_stop)?)?;
        let length = output.word(
            Domain::Unsigned {
                minimum: 0,
                maximum: capacity,
            },
            activity,
            bounds,
        )?;
        let start = length.checked_add(1).ok_or_else(capacity_stop)?;
        let end = start.checked_add(word_count).ok_or_else(capacity_stop)?;
        for offset in (0..capacity).step_by(8) {
            bounds.poll()?;
            output.word(
                Domain::PackedBytes { length, offset },
                Activity::When {
                    controller: length,
                    minimum: offset + 1,
                    maximum: capacity,
                },
                bounds,
            )?;
        }
        Ok(Self {
            length,
            capacity,
            words: start..end,
        })
    }

    pub(super) fn pack(
        &self,
        bytes: &[u8],
        slots: &mut [Word],
        bounds: &Bounds,
    ) -> Result<Option<()>, filament_exact::Stop> {
        let length = filament_exact::length_amount(bytes.len());
        if length > self.capacity {
            return Ok(None);
        }
        slots[self.length] = Word::I64(length.cast_signed());
        for (word, chunk) in slots[self.words.clone()].iter_mut().zip(bytes.chunks(8)) {
            bounds.poll()?;
            let mut padded = [0; 8];
            padded[..chunk.len()].copy_from_slice(chunk);
            *word = Word::I64(i64::from_le_bytes(padded));
        }
        Ok(Some(()))
    }

    pub(super) fn append(
        &self,
        bytes: &[u8],
        slots: &mut [Word],
        bounds: &Bounds,
    ) -> Result<Option<u64>, filament_exact::Stop> {
        let Some(Word::I64(current)) = slots.get(self.length) else {
            return Ok(None);
        };
        let start = current.cast_unsigned();
        let added = filament_exact::length_amount(bytes.len());
        let Some(end) = start.checked_add(added).filter(|end| *end <= self.capacity) else {
            return Ok(None);
        };
        let mut position = usize::try_from(start).map_err(|_| capacity_stop())?;
        let mut remaining = bytes;
        while !remaining.is_empty() {
            bounds.poll()?;
            let Some(Word::I64(word)) = slots.get_mut(self.words.start + position / 8) else {
                return Ok(None);
            };
            let offset = position % 8;
            let count = (8 - offset).min(remaining.len());
            let mut packed = word.to_le_bytes();
            packed[offset..offset + count].copy_from_slice(&remaining[..count]);
            *word = i64::from_le_bytes(packed);
            position += count;
            remaining = &remaining[count..];
        }
        slots[self.length] = Word::I64(end.cast_signed());
        Ok(Some(start))
    }

    pub(super) fn unpack<'a>(
        &self,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<(Vec<u8>, StorageLease), MaterialError<'a>> {
        let Word::I64(length) = slots[self.length] else {
            return Err(MaterialError::NoncanonicalSite(site));
        };
        let length = usize::try_from(length.cast_unsigned()).map_err(|_| capacity_stop())?;
        let (mut bytes, lease) = funded_capacity(length, storage)?;
        for word in slots[self.words.clone()].iter().take(length.div_ceil(8)) {
            bounds.poll()?;
            let Word::I64(word) = word else {
                return Err(MaterialError::NoncanonicalSite(site));
            };
            let count = (length - bytes.len()).min(8);
            bytes.extend_from_slice(&word.to_le_bytes()[..count]);
        }
        Ok((bytes, lease))
    }
}

#[cfg(test)]
mod tests {
    use filament_exact::{Cancel, StorageClass};
    use ix_trace_rs::trace;

    use super::*;
    use crate::core::proof_material::tests::native_tests::{limits, with_native_reads};

    #[trace("FR-060-AC-2", "FR-060-AC-4")]
    #[test]
    fn raw_rational_words_preserve_a_numerator_wider_than_authored_bounds() {
        let bounds = Bounds::new(limits(64), Cancel::default());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
        let numerator =
            Integer::parse_canonical("340282366920938463463374607431768211457", &bounds, &storage)
                .unwrap();
        let rational =
            Rational::from_parts(&numerator, &Integer::from(2_i64), &bounds, &storage).unwrap();
        assert_eq!(rational.numerator().magnitude_bits(), 129);

        // The checked Boolean site supplies diagnostic provenance for this codec control.
        // The native declaration grammar limits authored integer endpoints to i128.
        with_native_reads("flag: Boolean", &bounds, &storage, |program, _| {
            let site = program.read_site_ids()[0];
            let carrier = RationalWords {
                numerator: ByteWords {
                    length: 0,
                    capacity: 40,
                    words: 1..6,
                },
                denominator: ByteWords {
                    length: 6,
                    capacity: 8,
                    words: 7..8,
                },
            };
            let mut words = [Word::I64(0); 8];
            assert_eq!(
                carrier
                    .pack(&rational, &mut words, &bounds, &storage)
                    .unwrap(),
                Some(())
            );
            let rebuilt = carrier.reify(&words, site, &bounds, &storage).unwrap();
            assert_eq!(rebuilt.numerator(), &numerator);
            assert_eq!(rebuilt.denominator(), &Integer::from(2_i64));

            carrier
                .denominator
                .pack(b"02", &mut words, &bounds)
                .unwrap()
                .unwrap();
            assert!(matches!(carrier.reify(&words, site, &bounds, &storage),
                Err(MaterialError::NoncanonicalSite(refused)) if refused == site));
        });
    }
}
