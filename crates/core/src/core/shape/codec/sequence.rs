// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{CardinalityBound, LimitKind, TextProfile, Value};

use super::{complete, Codec, Refusal, Sequence};

mod json;

impl<'s> Codec<'s, '_> {
    pub(super) fn encode_sequence(
        &mut self,
        len: CardinalityBound,
        kind: &Sequence<'s>,
        value: &Value,
    ) -> Result<(), Refusal<'s>> {
        match (kind, value) {
            (Sequence::Text(domain), Value::Text(value)) if value.text_type() == domain => {
                let text = value.payload().as_str();
                let count = domain
                    .profile()
                    .length(text, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                self.check_length(len, count as usize)?;
                if domain.profile() == TextProfile::BinaryUtf8 {
                    self.encode_octets(text.as_bytes())
                } else {
                    self.encode_scalars(text)
                }
            }
            (Sequence::String, Value::String(value)) => {
                self.check_length(len, value.as_str().chars().count())?;
                self.encode_scalars(value.as_str())
            }
            (Sequence::Bytes, Value::Bytes(value)) => {
                self.check_length(len, value.as_slice().len())?;
                self.encode_octets(value.as_slice())
            }
            (Sequence::Json, Value::JsonObject(value)) => {
                let text = value.canonical_text();
                self.check_length(len, text.len())?;
                self.encode_json(text)
            }
            (Sequence::Population(population), Value::Population(value))
                if *population == value =>
            {
                // This is the admitted handle. Object slots are read through the original state.
                self.push(0)
            }
            (
                Sequence::Collection(_)
                | Sequence::Text(_)
                | Sequence::String
                | Sequence::Bytes
                | Sequence::Json
                | Sequence::Population(_),
                _,
            ) => Err(self.invalid("sequence-shape")),
        }
    }

    pub(super) fn decode_sequence(
        &mut self,
        len: CardinalityBound,
        kind: &Sequence<'s>,
    ) -> Result<Value, Refusal<'s>> {
        match kind {
            Sequence::Collection(_) => Err(self.invalid("collection-layout")),
            Sequence::Text(domain) => {
                let text = if domain.profile() == TextProfile::BinaryUtf8 {
                    self.decode_text_bytes(len.maximum())?
                } else {
                    self.decode_scalars(len)?
                };
                let count = domain
                    .profile()
                    .length(&text, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                self.check_length(len, count as usize)?;
                let admitted = complete(filament_exact::text_from_str(
                    &text,
                    domain,
                    self.bounds,
                    self.storage,
                ))?;
                if admitted.payload().as_str() != text {
                    return Err(self.invalid("noncanonical-text-profile"));
                }
                Ok(Value::Text(admitted))
            }
            Sequence::String => {
                let text = self.decode_scalars(len)?;
                Value::string(&text, self.bounds, self.storage).map_err(Refusal::Stopped)
            }
            Sequence::Bytes => {
                let bytes = self.decode_octets(len.maximum())?;
                self.check_length(len, bytes.len())?;
                Value::bytes(&bytes, self.bounds, self.storage).map_err(Refusal::Stopped)
            }
            Sequence::Json => self.decode_json(len),
            Sequence::Population(population) => {
                self.index(1)?;
                Ok(Value::Population((*population).clone()))
            }
        }
    }

    fn encode_scalars(&mut self, text: &str) -> Result<(), Refusal<'s>> {
        self.push(text.chars().count() as i128)?;
        for ch in text.chars() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            self.push(i128::from(u32::from(ch)))?;
        }
        Ok(())
    }

    fn decode_scalars(&mut self, bound: CardinalityBound) -> Result<String, Refusal<'s>> {
        let count = self.length(bound)?;
        if count > self.input.len() {
            return Err(self.invalid("missing-text-scalars"));
        }
        self.reserve::<char>(count)?;
        let mut text = String::new();
        text.try_reserve_exact(count.saturating_mul(4))
            .map_err(|_| self.invalid("text-capacity"))?;
        for _ in 0..count {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            let ch = u32::try_from(self.take()?)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| self.invalid("unicode-scalar"))?;
            text.push(ch);
        }
        Ok(text)
    }

    pub(super) fn encode_octets(&mut self, bytes: &[u8]) -> Result<(), Refusal<'s>> {
        self.push(bytes.len() as i128)?;
        for &byte in bytes {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            self.push(i128::from(byte))?;
        }
        Ok(())
    }

    pub(super) fn decode_octets(&mut self, maximum: u64) -> Result<Vec<u8>, Refusal<'s>> {
        let limit = self.bounds.limits().text_input_bytes.min(maximum);
        let count = usize::try_from(self.take()?).map_err(|_| self.invalid("byte-length"))?;
        self.bounds
            .check(LimitKind::TextInputBytes, count as u64)
            .map_err(Refusal::Stopped)?;
        if count as u64 > limit || count > self.input.len() {
            return Err(self.invalid("byte-length"));
        }
        let mut bytes = self.vector(count)?;
        for _ in 0..count {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            let byte = u8::try_from(self.take()?).map_err(|_| self.invalid("byte"))?;
            bytes.push(byte);
        }
        Ok(bytes)
    }

    fn decode_text_bytes(&mut self, maximum: u64) -> Result<String, Refusal<'s>> {
        String::from_utf8(self.decode_octets(maximum)?).map_err(|_| self.invalid("utf8"))
    }
}
