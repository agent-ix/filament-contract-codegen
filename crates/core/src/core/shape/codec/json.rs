// SPDX-License-Identifier: AGPL-3.0-or-later
//! Recursive JSON words with an Exact-owned canonical transport boundary.

use filament_exact::{length_amount, CardinalityBound, JsonObject, LimitKind, Value};

use crate::core::shape::traversal::{enter, one, root, Edge, WorkStack};
use crate::core::shape::{JsonArm, Part, Refusal};

use super::Codec;

#[derive(Clone, Copy)]
enum Container {
    Array,
    Object,
}

impl Container {
    fn close(self) -> u8 {
        match self {
            Self::Array => b']',
            Self::Object => b'}',
        }
    }

    fn part(self) -> Part<'static> {
        match self {
            Self::Array => Part::Element,
            Self::Object => Part::Value,
        }
    }
}

enum Encode<'a> {
    Value(Edge<'a>),
    Next {
        kind: Container,
        count_word: usize,
        count: usize,
    },
    Leave(usize),
}

enum Decode<'a> {
    Value(Edge<'a>),
    Next {
        kind: Container,
        remaining: usize,
        first: bool,
    },
    Leave(usize),
}

impl<'s> Codec<'s, '_> {
    pub(super) fn encode_json(
        &mut self,
        len: CardinalityBound,
        source: &str,
    ) -> Result<(), Refusal<'s>> {
        self.check_json_transport(len, source.len())?;
        let mut pending = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        pending
            .push(Encode::Value(root()))
            .map_err(Refusal::Stopped)?;
        let mut cursor = 0;
        let mut nodes = 0;
        while let Some(task) = pending.pop() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            match task {
                Encode::Leave(begin) => self.path.truncate(begin),
                Encode::Next {
                    kind,
                    count_word,
                    count,
                } => {
                    if source.as_bytes().get(cursor) == Some(&kind.close()) {
                        cursor += 1;
                        self.output.as_mut_slice()[count_word] = count as i128;
                        continue;
                    }
                    if count > 0 {
                        self.json_prefix(source, &mut cursor, ",")?;
                    }
                    if matches!(kind, Container::Object) {
                        self.at(Part::Key, |ctx| {
                            let key = ctx.json_string(source, &mut cursor)?;
                            ctx.encode_scalars(&key)
                        })?;
                        self.json_prefix(source, &mut cursor, ":")?;
                    }
                    pending
                        .push(Encode::Next {
                            kind,
                            count_word,
                            count: count + 1,
                        })
                        .map_err(Refusal::Stopped)?;
                    pending
                        .push(Encode::Value(one(kind.part())))
                        .map_err(Refusal::Stopped)?;
                }
                Encode::Value(edge) => {
                    let begin = enter(&mut self.path, edge)?;
                    pending
                        .push(Encode::Leave(begin))
                        .map_err(Refusal::Stopped)?;
                    self.json_node(&mut nodes)?;
                    match source.as_bytes().get(cursor).copied() {
                        Some(b'n') => {
                            self.json_prefix(source, &mut cursor, "null")?;
                            self.push(JsonArm::Null.rank() as i128)?;
                        }
                        Some(b'f') => {
                            self.json_prefix(source, &mut cursor, "false")?;
                            self.push(JsonArm::False.rank() as i128)?;
                        }
                        Some(b't') => {
                            self.json_prefix(source, &mut cursor, "true")?;
                            self.push(JsonArm::True.rank() as i128)?;
                        }
                        Some(b'-' | b'0'..=b'9') => {
                            let begin = cursor;
                            while source.as_bytes().get(cursor).is_some_and(|byte| {
                                matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                            }) {
                                self.bounds.poll().map_err(Refusal::Stopped)?;
                                cursor += 1;
                            }
                            self.push(JsonArm::Number.rank() as i128)?;
                            self.encode_octets(&source.as_bytes()[begin..cursor])?;
                        }
                        Some(b'"') => {
                            let text = self.json_string(source, &mut cursor)?;
                            self.push(JsonArm::String.rank() as i128)?;
                            self.encode_scalars(&text)?;
                        }
                        Some(open @ (b'[' | b'{')) => {
                            cursor += 1;
                            let (tag, kind) = if open == b'[' {
                                (JsonArm::Array, Container::Array)
                            } else {
                                (JsonArm::Object, Container::Object)
                            };
                            self.push(tag.rank() as i128)?;
                            let count_word = self.output.len();
                            self.push(0)?;
                            pending
                                .push(Encode::Next {
                                    kind,
                                    count_word,
                                    count: 0,
                                })
                                .map_err(Refusal::Stopped)?;
                        }
                        _ => return Err(self.invalid("json-canonical-value")),
                    }
                }
            }
        }
        if cursor != source.len() {
            return Err(self.invalid("json-canonical-value"));
        }
        Ok(())
    }

    pub(super) fn decode_json(&mut self, len: CardinalityBound) -> Result<Value, Refusal<'s>> {
        let mut pending = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        let mut text = WorkStack::new(self.storage).map_err(Refusal::Stopped)?;
        pending
            .push(Decode::Value(root()))
            .map_err(Refusal::Stopped)?;
        let mut nodes = 0;
        while let Some(task) = pending.pop() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            match task {
                Decode::Leave(begin) => self.path.truncate(begin),
                Decode::Next {
                    kind, remaining: 0, ..
                } => {
                    self.json_output(&mut text, &[kind.close()])?;
                }
                Decode::Next {
                    kind,
                    remaining,
                    first,
                } => {
                    if !first {
                        self.json_output(&mut text, b",")?;
                    }
                    if matches!(kind, Container::Object) {
                        self.at(Part::Key, |ctx| ctx.json_quoted(&mut text, len.maximum()))?;
                        self.json_output(&mut text, b":")?;
                    }
                    pending
                        .push(Decode::Next {
                            kind,
                            remaining: remaining - 1,
                            first: false,
                        })
                        .map_err(Refusal::Stopped)?;
                    pending
                        .push(Decode::Value(one(kind.part())))
                        .map_err(Refusal::Stopped)?;
                }
                Decode::Value(edge) => {
                    let begin = enter(&mut self.path, edge)?;
                    pending
                        .push(Decode::Leave(begin))
                        .map_err(Refusal::Stopped)?;
                    self.json_node(&mut nodes)?;
                    match JsonArm::ALL[self.index(JsonArm::ALL.len())?] {
                        JsonArm::Null => self.json_output(&mut text, b"null")?,
                        JsonArm::False => self.json_output(&mut text, b"false")?,
                        JsonArm::True => self.json_output(&mut text, b"true")?,
                        JsonArm::Number => {
                            let number = self.decode_text_bytes(len.maximum())?;
                            let canonical =
                                JsonObject::from_json_text(&number, self.bounds, self.storage)
                                    .map_err(Refusal::Stopped)?;
                            if !matches!(number.as_bytes().first(), Some(b'-' | b'0'..=b'9'))
                                || canonical.canonical_text() != number
                            {
                                return Err(self.invalid("json-number-spelling"));
                            }
                            self.json_output(&mut text, number.as_bytes())?;
                        }
                        JsonArm::String => self.json_quoted(&mut text, len.maximum())?,
                        tag @ (JsonArm::Array | JsonArm::Object) => {
                            let count = self.length(CardinalityBound::at_most(len.maximum()))?;
                            let (open, kind) = if tag == JsonArm::Array {
                                (b'[', Container::Array)
                            } else {
                                (b'{', Container::Object)
                            };
                            self.json_output(&mut text, &[open])?;
                            pending
                                .push(Decode::Next {
                                    kind,
                                    remaining: count,
                                    first: true,
                                })
                                .map_err(Refusal::Stopped)?;
                        }
                    }
                }
            }
        }
        let text = std::str::from_utf8(text.as_slice()).map_err(|_| self.invalid("utf8"))?;
        let value = JsonObject::from_json_text(text, self.bounds, self.storage)
            .map_err(Refusal::Stopped)?;
        if value.canonical_text() != text {
            return Err(self.invalid("json-canonical-value"));
        }
        self.check_json_transport(len, value.canonical_text().len())?;
        Ok(Value::JsonObject(value))
    }

    fn check_json_transport(&self, len: CardinalityBound, bytes: usize) -> Result<(), Refusal<'s>> {
        let amount = length_amount(bytes);
        if !(len.minimum()..=len.maximum()).contains(&amount) {
            return Err(self.invalid("json-transport-length"));
        }
        self.bounds
            .check(LimitKind::TextInputBytes, amount)
            .map_err(Refusal::Stopped)
    }

    fn json_prefix(
        &self,
        source: &str,
        cursor: &mut usize,
        prefix: &str,
    ) -> Result<(), Refusal<'s>> {
        if !source
            .get(*cursor..)
            .is_some_and(|remaining| remaining.starts_with(prefix))
        {
            return Err(self.invalid("json-canonical-value"));
        }
        *cursor += prefix.len();
        Ok(())
    }

    fn json_string(&mut self, source: &str, cursor: &mut usize) -> Result<String, Refusal<'s>> {
        let begin = *cursor;
        self.json_prefix(source, cursor, "\"")?;
        let mut escaped = false;
        while let Some(byte) = source.as_bytes().get(*cursor).copied() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            *cursor += 1;
            if !escaped && byte == b'"' {
                let token = &source[begin..*cursor];
                self.reserve::<u8>(token.len())?;
                return serde_json::from_str(token).map_err(|_| self.invalid("json-string"));
            }
            escaped = !escaped && byte == b'\\';
        }
        Err(self.invalid("json-string"))
    }

    fn json_quoted(&mut self, text: &mut WorkStack<u8>, maximum: u64) -> Result<(), Refusal<'s>> {
        let decoded = self.decode_scalars(CardinalityBound::at_most(maximum))?;
        let capacity = decoded
            .len()
            .checked_mul(6)
            .and_then(|bytes| bytes.checked_add(2))
            .ok_or_else(|| self.invalid("json-string-capacity"))?;
        self.reserve::<u8>(capacity)?;
        let quoted = serde_json::to_string(&decoded).map_err(|_| self.invalid("json-string"))?;
        self.json_output(text, quoted.as_bytes())
    }

    fn json_output(&self, text: &mut WorkStack<u8>, bytes: &[u8]) -> Result<(), Refusal<'s>> {
        let length = text
            .len()
            .checked_add(bytes.len())
            .ok_or_else(|| self.invalid("json-length"))?;
        self.bounds
            .check(LimitKind::TextInputBytes, length_amount(length))
            .map_err(Refusal::Stopped)?;
        for &byte in bytes {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            text.push(byte).map_err(Refusal::Stopped)?;
        }
        Ok(())
    }

    fn json_node(&self, count: &mut u64) -> Result<(), Refusal<'s>> {
        *count = count
            .checked_add(1)
            .ok_or_else(|| self.invalid("json-node-count"))?;
        self.bounds
            .check(LimitKind::ValueOccurrences, *count)
            .map_err(Refusal::Stopped)
    }
}
