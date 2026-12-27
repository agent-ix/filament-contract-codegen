// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{CardinalityBound, JsonObject, LimitKind, TextProfile, Value};
use serde_json::{Map, Value as Json};

use super::{complete, Codec, Part, Refusal, Sequence, Shape};

impl<'s> Codec<'s, '_> {
    pub(super) fn encode_sequence(
        &mut self,
        elem: &Shape<'s>,
        len: CardinalityBound,
        kind: &Sequence<'s>,
        value: &Value,
    ) -> Result<(), Refusal<'s>> {
        match (kind, value) {
            (Sequence::Collection(declared), Value::Collection(value))
                if value.collection_type() == *declared =>
            {
                self.push_length(len, value.elements().len())?;
                for value in value.elements() {
                    self.at(Part::Element, |ctx| ctx.encode(elem, value))?;
                }
                Ok(())
            }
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
                self.reserve::<u8>(text.len().saturating_mul(2))?;
                let value =
                    serde_json::from_str(text).map_err(|_| self.invalid("json-canonical-value"))?;
                self.encode_json(&value, 0)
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
        elem: &Shape<'s>,
        len: CardinalityBound,
        kind: &Sequence<'s>,
    ) -> Result<Value, Refusal<'s>> {
        match kind {
            Sequence::Collection(declared) => {
                let count = self.length(len)?;
                let mut values = self.vector(count)?;
                for _ in 0..count {
                    values.push(self.at(Part::Element, |ctx| ctx.decode(elem))?);
                }
                // Recursive Shape decoding has already checked every element,
                // including nominal conformance at a wider declaration.
                let value = complete(filament_exact::form(
                    declared,
                    values,
                    self.bounds,
                    self.storage,
                ))?;
                if !matches!(&value, Value::Collection(value) if value.elements().len() == count) {
                    return Err(self.invalid("collection-membership"));
                }
                Ok(value)
            }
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
            Sequence::Json => {
                let value = self.decode_json(len.maximum(), 0)?;
                let text = serde_json::to_string(&value)
                    .map_err(|_| self.invalid("json-canonical-value"))?;
                let canonical = JsonObject::from_json_text(&text, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?;
                self.check_length(len, canonical.canonical_text().len())?;
                Ok(Value::JsonObject(canonical))
            }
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

    fn encode_json(&mut self, value: &Json, depth: usize) -> Result<(), Refusal<'s>> {
        self.json_node(depth)?;
        match value {
            Json::Null => self.push(0),
            Json::Bool(false) => self.push(1),
            Json::Bool(true) => self.push(2),
            Json::Number(number) => {
                self.push(3)?;
                self.encode_octets(number.to_string().as_bytes())
            }
            Json::String(text) => {
                self.push(4)?;
                self.encode_octets(text.as_bytes())
            }
            Json::Array(values) => {
                self.push(5)?;
                self.push(values.len() as i128)?;
                for value in values {
                    self.at(Part::Element, |ctx| ctx.encode_json(value, depth + 1))?;
                }
                Ok(())
            }
            Json::Object(entries) => {
                self.push(6)?;
                self.push(entries.len() as i128)?;
                for (key, value) in entries {
                    self.at(Part::Key, |ctx| ctx.encode_octets(key.as_bytes()))?;
                    self.at(Part::Value, |ctx| ctx.encode_json(value, depth + 1))?;
                }
                Ok(())
            }
        }
    }

    fn decode_json(&mut self, maximum: u64, depth: usize) -> Result<Json, Refusal<'s>> {
        self.json_node(depth)?;
        match self.take()? {
            0 => Ok(Json::Null),
            1 => Ok(Json::Bool(false)),
            2 => Ok(Json::Bool(true)),
            3 => {
                let text = self.decode_text_bytes(maximum)?;
                let number = text
                    .parse::<serde_json::Number>()
                    .map_err(|_| self.invalid("json-number"))?;
                if number.to_string() != text {
                    return Err(self.invalid("json-number-spelling"));
                }
                Ok(Json::Number(number))
            }
            4 => self.decode_text_bytes(maximum).map(Json::String),
            5 => {
                let count = self.length(CardinalityBound::at_most(maximum))?;
                if count > self.input.len() {
                    return Err(self.invalid("json-array-length"));
                }
                let mut values = self.vector(count)?;
                for _ in 0..count {
                    values.push(self.at(Part::Element, |ctx| ctx.decode_json(maximum, depth + 1))?);
                }
                Ok(Json::Array(values))
            }
            6 => {
                let count = self.length(CardinalityBound::at_most(maximum))?;
                if count > self.input.len() / 2 {
                    return Err(self.invalid("json-object-length"));
                }
                self.reserve::<(String, Json)>(count)?;
                let mut entries = Map::new();
                for _ in 0..count {
                    let key = self.at(Part::Key, |ctx| ctx.decode_text_bytes(maximum))?;
                    let value = self.at(Part::Value, |ctx| ctx.decode_json(maximum, depth + 1))?;
                    if entries.insert(key, value).is_some() {
                        return Err(self.invalid("duplicate-json-key"));
                    }
                }
                Ok(Json::Object(entries))
            }
            _ => Err(self.invalid("json-tag")),
        }
    }

    fn json_node(&mut self, depth: usize) -> Result<(), Refusal<'s>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        if depth >= 128 {
            return Err(Refusal::TooWide {
                path: self.path.clone(),
            });
        }
        self.reserve::<Json>(1)
    }
}
