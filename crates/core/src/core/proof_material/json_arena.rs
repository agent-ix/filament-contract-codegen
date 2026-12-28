// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finite preorder rows and the original canonical Exact JSON byte image.

use std::ops::Range;

use filament_exact::{
    Bounds, CheckedInvariantCause, JsonEvent, JsonObject, Refusal, SemanticStop, Stop,
    StorageBudget,
};
use fsl_foundation::{
    eval_storage::{LeasedVec, BUILDER_BYTES_SETTING},
    exec::StorageOwner,
};
use fsl_proof_ir::term::SiteId;
use ix_trace_rs::implements;

use super::{capacity_stop, finite::Output, native::ByteWords, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

const ROW_WORDS: usize = 3;

#[derive(Clone, Copy)]
#[repr(u64)]
pub enum JsonTag {
    /// JSON null.
    Null,
    /// JSON Boolean false.
    False,
    /// JSON Boolean true.
    True,
    /// A JSON number in the canonical byte image.
    Number,
    /// A JSON string value.
    String,
    /// A JSON object property name.
    Key,
    /// A JSON array whose immediate children are its elements.
    Array,
    /// A JSON object whose immediate children alternate name and value.
    Object,
}

/// The ordered rows index both immediate children and their contiguous subtrees.
/// For a container, the first child is the next row and each sibling starts
/// at the preceding child's exclusive subtree end. Objects alternate key/value rows.
#[derive(Debug)]
pub struct JsonArena {
    payload: Option<ByteWords>,
    count: usize,
    first: usize,
    capacity: usize,
}

impl JsonArena {
    /// The canonical JCS byte pool, starting with its byte count.
    pub fn canonical_words(&self) -> Option<Range<usize>> {
        self.payload.as_ref().map(ByteWords::word_range)
    }

    /// The active preorder node count, including object keys.
    pub fn count_position(&self) -> usize {
        self.count
    }

    /// The tag, exclusive subtree end and immediate arity lanes of each row.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = Range<usize>> + '_ {
        (0..self.capacity).map(|position| self.row(position))
    }

    fn row(&self, position: usize) -> Range<usize> {
        let start = self.first + position * ROW_WORDS;
        start..start + ROW_WORDS
    }

    #[implements("FR-060-AC-2", "FR-060-AC-4", "FR-060-AC-5")]
    pub(super) fn plan<'a>(
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        let limits = bounds.limits();
        // Each value and property in canonical JSON occupies at least one byte.
        let maximum = limits.text_input_bytes.min(limits.value_occurrences);
        if maximum == 0 {
            return Ok(Self {
                payload: None,
                count: output.word(Domain::Never, activity, bounds)?,
                first: 0,
                capacity: 0,
            });
        }
        let capacity = usize::try_from(maximum).map_err(|_| capacity_stop())?;
        let geometry = capacity.checked_mul(ROW_WORDS).ok_or_else(capacity_stop)?;
        let payload = ByteWords::plan(limits.text_input_bytes, activity, bounds, output)?;
        let count = output.word(
            Domain::Unsigned {
                minimum: 1,
                maximum,
            },
            activity,
            bounds,
        )?;
        let first = count.checked_add(1).ok_or_else(capacity_stop)?;
        output.preflight_words(geometry)?;
        for ordinal in 1..=maximum {
            let live = Activity::When {
                controller: count,
                minimum: ordinal,
                maximum,
            };
            let tag = output.word(
                Domain::Unsigned {
                    minimum: JsonTag::Null as u64,
                    maximum: JsonTag::Object as u64,
                },
                live,
                bounds,
            )?;
            output.word(
                Domain::Unsigned {
                    minimum: ordinal,
                    maximum,
                },
                live,
                bounds,
            )?;
            output.word(
                Domain::Unsigned {
                    minimum: 0,
                    maximum,
                },
                Activity::When {
                    controller: tag,
                    minimum: JsonTag::Array as u64,
                    maximum: JsonTag::Object as u64,
                },
                bounds,
            )?;
        }
        Ok(Self {
            payload: Some(payload),
            count,
            first,
            capacity,
        })
    }

    pub(super) fn pack(
        &self,
        json: &JsonObject,
        words: &mut [Word],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        let Some(payload) = &self.payload else {
            return Ok(None);
        };
        if payload
            .pack_input(json.canonical_text().as_bytes(), words, bounds)?
            .is_none()
        {
            return Ok(None);
        }
        let count = self.walk(json, bounds, storage, |row, actual| {
            words[row].copy_from_slice(&actual);
            true
        })?;
        Ok(count.map(|count| words[self.count] = count))
    }

    pub(super) fn reify<'a>(
        &self,
        words: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<JsonObject, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let payload = self.payload.as_ref().ok_or_else(invalid)?;
        let (bytes, _lease) = payload.unpack(words, site, bounds, storage)?;
        let source = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        let json = JsonObject::from_json_text(source, bounds, storage)?;
        let canonical = filament_exact::compare_bytes(
            json.canonical_text().as_bytes(),
            &bytes,
            bounds,
            storage,
        )?;
        if !canonical.is_eq() {
            return Err(invalid());
        }
        let count = self.walk(&json, bounds, storage, |row, actual| words[row] == actual)?;
        if count != Some(words[self.count]) {
            return Err(invalid());
        }
        Ok(json)
    }

    fn walk(
        &self,
        json: &JsonObject,
        bounds: &Bounds,
        storage: &StorageBudget,
        mut visit: impl FnMut(Range<usize>, [Word; ROW_WORDS]) -> bool,
    ) -> Result<Option<Word>, Stop> {
        let owner = StorageOwner::new(storage.clone(), BUILDER_BYTES_SETTING);
        let mut containers = LeasedVec::new(&owner)?;
        let mut next = 0usize;
        let mut disagreed = false;
        let walked = json.walk_canonical(bounds, storage, |event| {
            let (row, tag, arity) = match event {
                JsonEvent::ArrayEnd(count) | JsonEvent::ObjectEnd(count) => {
                    let (row, tag) = containers.pop().ok_or_else(cursor_refusal)?;
                    let width = if matches!(tag, JsonTag::Object) { 2 } else { 1 };
                    (
                        row,
                        tag,
                        count.checked_mul(width).ok_or_else(capacity_stop)?,
                    )
                }
                JsonEvent::Scalar(_) | JsonEvent::StringEnd(_) => return Ok(()),
                start => {
                    let tag = match start {
                        JsonEvent::Null => JsonTag::Null,
                        JsonEvent::Boolean(false) => JsonTag::False,
                        JsonEvent::Boolean(true) => JsonTag::True,
                        JsonEvent::Number(_) => JsonTag::Number,
                        JsonEvent::StringStart => JsonTag::String,
                        JsonEvent::KeyStart => JsonTag::Key,
                        JsonEvent::ArrayStart => JsonTag::Array,
                        JsonEvent::ObjectStart => JsonTag::Object,
                        _ => return Err(cursor_refusal()),
                    };
                    let row = next;
                    if row == self.capacity {
                        return Err(capacity_stop());
                    }
                    next += 1;
                    if matches!(tag, JsonTag::Array | JsonTag::Object) {
                        containers.push((row, tag))?;
                        return Ok(());
                    }
                    (row, tag, 0)
                }
            };
            let words = [
                Word::I64((tag as u64).cast_signed()),
                word(next),
                word(arity),
            ];
            if visit(self.row(row), words) {
                Ok(())
            } else {
                disagreed = true;
                Err(cursor_refusal())
            }
        });
        if disagreed {
            return Ok(None);
        }
        walked?;
        Ok(Some(word(next)))
    }
}

fn word(value: usize) -> Word {
    Word::I64(filament_exact::length_amount(value).cast_signed())
}

fn cursor_refusal() -> Stop {
    Stop::Semantic(SemanticStop::Refused(Refusal::CheckedInvariant {
        cause: CheckedInvariantCause::ValueKindMismatch,
    }))
}

#[cfg(test)]
mod tests {
    use filament_exact::{Cancel, StorageClass, Value};
    use ix_trace_rs::trace;

    use super::*;
    use crate::core::physical_layout::LayoutError;
    use crate::core::proof_material::tests::native_tests::{limits, with_native_reads};

    #[test]
    #[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
    fn original_json_arena_orders_keys_and_checks_every_active_and_spare_row() {
        let bounds = Bounds::new(limits(64), Cancel::default());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
        with_native_reads("doc: JsonObject", &bounds, &storage, |program, plan| {
            let site = program.read_site_ids()[0];
            let (_, layout) = plan.manifest().next().unwrap();
            let arena = layout.physical.nodes()[0]
                .json_arena()
                .expect("the original JsonObject selects its tagged arena");
            assert_eq!(arena.canonical_words(), Some(0..arena.count_position()));
            let value = Value::JsonObject(
                JsonObject::from_json_text(r#"{"b":{"n":2},"a":[true,null]}"#, &bounds, &storage)
                    .unwrap(),
            );
            let mut words = vec![Word::I64(0); plan.draw_count()];
            plan.observe(program, site, &value, &mut words).unwrap();
            assert_eq!(words[arena.count_position()], word(9));
            let rows = [
                (JsonTag::Object, 9, 4),
                (JsonTag::Key, 2, 0),
                (JsonTag::Array, 5, 2),
                (JsonTag::True, 4, 0),
                (JsonTag::Null, 5, 0),
                (JsonTag::Key, 6, 0),
                (JsonTag::Object, 9, 2),
                (JsonTag::Key, 8, 0),
                (JsonTag::Number, 9, 0),
            ];
            for (row, (tag, end, arity)) in arena.rows().zip(rows) {
                assert_eq!(words[row], [word(tag as usize), word(end), word(arity)]);
            }
            let playback = plan.validate_playback(&words).unwrap();
            let Value::JsonObject(rebuilt) = plan.reify_draw(program, site, playback).unwrap()
            else {
                panic!("rebuild the original native JsonObject");
            };
            assert_eq!(rebuilt.canonical_text(), r#"{"a":[true,null],"b":{"n":2}}"#);

            for (position, changed) in [
                (arena.first, word(JsonTag::Array as usize)),
                (arena.first + 1, word(8)),
                (arena.first + 2, word(5)),
                (arena.first + 3 * ROW_WORDS, word(JsonTag::False as usize)),
            ] {
                let original = std::mem::replace(&mut words[position], changed);
                let playback = plan.validate_playback(&words).unwrap();
                assert!(matches!(plan.reify_draw(program, site, playback),
                    Err(MaterialError::NoncanonicalSite(refused)) if refused == site));
                words[position] = original;
            }
            for position in [arena.first + ROW_WORDS + 2, arena.first + 9 * ROW_WORDS] {
                words[position] = word(1);
                assert!(
                    matches!(plan.validate_playback(&words), Err(MaterialError::SiteLayout {
                    site: refused, cause: LayoutError::Padding { position: offending },
                }) if refused == site && offending == position)
                );
                words[position] = word(0);
            }
        });
    }
}
