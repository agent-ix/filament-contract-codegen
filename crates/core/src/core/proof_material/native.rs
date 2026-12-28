// SPDX-License-Identifier: AGPL-3.0-or-later
//! Exact native byte carriers with the caller's original finite input capacity.

use std::ops::Range;

use filament_exact::{
    admit_text, Bounds, JsonObject, LimitKind, Outcome, StorageBudget, StorageLease, TextPayload,
    TextProfile, TextProvenance, Value, ValueType,
};
use fsl_proof_ir::term::SiteId;

use super::{capacity_stop, funded_capacity, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Clone, Debug)]
pub(super) enum NativeLayout {
    Text {
        raw: ByteWords,
        is_literal: usize,
        spelling: ByteWords,
    },
    Json(ByteWords),
}

#[derive(Clone, Debug)]
pub(super) struct ByteWords {
    length: usize,
    capacity: u64,
    words: Range<usize>,
}

impl NativeLayout {
    pub(super) fn plan<'a>(
        domain: Option<&ValueType>,
        activity: Activity,
        bounds: &Bounds,
        mut emit: impl FnMut(Domain, Activity) -> Result<usize, MaterialError<'a>>,
    ) -> Result<Option<Self>, MaterialError<'a>> {
        let byte_limit = bounds.limits().text_input_bytes;
        match domain {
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
                let raw = ByteWords::plan(capacity, activity, &mut emit)?;
                let is_literal = emit(Domain::Boolean, activity)?;
                let spelling = ByteWords::plan(
                    byte_limit,
                    Activity::When {
                        controller: is_literal,
                        minimum: 1,
                        maximum: 1,
                    },
                    &mut emit,
                )?;
                Ok(Some(Self::Text {
                    raw,
                    is_literal,
                    spelling,
                }))
            }
            Some(ValueType::JsonObject) => Ok(Some(Self::Json(ByteWords::plan(
                byte_limit, activity, &mut emit,
            )?))),
            _ => Ok(None),
        }
    }

    pub(super) fn pack(
        &self,
        value: &Value,
        slots: &mut [Word],
        bounds: &Bounds,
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
                physical.pack(original.canonical_text().as_bytes(), slots, bounds)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn reify<'a>(
        &self,
        original: Option<&ValueType>,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Value, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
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
            (Self::Json(physical), Some(ValueType::JsonObject)) => {
                let (bytes, _lease) = physical.unpack(slots, site, bounds, storage)?;
                let source = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
                let exact = JsonObject::from_json_text(source, bounds, storage)?;
                let canonical = filament_exact::compare_bytes(
                    exact.canonical_text().as_bytes(),
                    &bytes,
                    bounds,
                    storage,
                )?;
                if !canonical.is_eq() {
                    return Err(invalid());
                }
                Ok(Value::JsonObject(exact))
            }
            _ => Err(invalid()),
        }
    }
}

impl ByteWords {
    fn plan<'a>(
        capacity: u64,
        activity: Activity,
        emit: &mut impl FnMut(Domain, Activity) -> Result<usize, MaterialError<'a>>,
    ) -> Result<Self, MaterialError<'a>> {
        let length = emit(
            Domain::Unsigned {
                minimum: 0,
                maximum: capacity,
            },
            activity,
        )?;
        let start = length.checked_add(1).ok_or_else(capacity_stop)?;
        let word_count = usize::try_from(capacity.div_ceil(8)).map_err(|_| capacity_stop())?;
        let end = start.checked_add(word_count).ok_or_else(capacity_stop)?;
        for offset in (0..capacity).step_by(8) {
            emit(
                Domain::PackedBytes { length, offset },
                Activity::When {
                    controller: length,
                    minimum: offset + 1,
                    maximum: capacity,
                },
            )?;
        }
        Ok(Self {
            length,
            capacity,
            words: start..end,
        })
    }

    fn pack(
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

    fn unpack<'a>(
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
