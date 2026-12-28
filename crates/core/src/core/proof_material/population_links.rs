// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded relationship rows in the original model's endpoint rank order.

use std::ops::Range;

use filament_exact::{
    Bounds, EffectiveId, LimitKind, ObjectReference, Stop, StorageBudget, StorageLease,
};
use fsl_package_read::{ProofObservation, ProofPopulationScope};
use fsl_proof_ir::{
    shape::{RelationshipDeclaration, RelationshipLink},
    term::SiteId,
};

use super::{capacity_stop, finite::Output, funded_capacity, native::ByteWords, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Debug)]
pub(super) struct CandidateLinks {
    count: usize,
    maximum: usize,
    keys: Option<ByteWords>,
    first: Option<LinkLanes>,
}

/// An original endpoint alias and a borrowed key range in the canonical byte image.
struct ReifiedEnd<'a> {
    population: &'a str,
    key: Range<usize>,
    position: Option<u64>,
}

/// The relationship rows reconstructed in their original instance order.
pub(super) struct ReifiedLinks<'a> {
    key_bytes: Vec<u8>,
    rows: Vec<[ReifiedEnd<'a>; 2]>,
    _keys_lease: StorageLease,
    _rows_lease: StorageLease,
}

impl<'a> ReifiedLinks<'a> {
    pub(super) fn rows(&self) -> impl ExactSizeIterator<Item = [(&'a str, &str, Option<u64>); 2]> {
        self.rows.iter().map(|[source, target]| {
            [source, target].map(|end| {
                let key = std::str::from_utf8(&self.key_bytes[end.key.clone()])
                    .expect("every endpoint key was independently checked as UTF-8");
                (end.population, key, end.position)
            })
        })
    }
}

#[derive(Debug)]
struct LinkLanes {
    ends: [Endpoint; 2],
    positions: [usize; 2],
}

#[derive(Debug)]
struct Endpoint {
    rank: usize,
    start: usize,
    length: usize,
}

// Each end carries a rank, byte range, and optional declared position.
const LINK_WORDS: usize = 10;

impl CandidateLinks {
    pub(super) fn plan<'a>(
        scope: ProofPopulationScope<'a>,
        declaration: RelationshipDeclaration<'a>,
        extent: usize,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
        site: SiteId,
    ) -> Result<Self, MaterialError<'a>> {
        let (bounds, storage) = execution;
        let observation = scope.observation();
        let limits = observation
            .original()
            .snapshot_limits()
            .ok_or(MaterialError::RequiresPopulationCandidate(site))?;
        let [source, target] = declaration.ends;
        let counts = [source.object, target.object].map(|object| {
            let mut count = 0u64;
            let complete =
                observation.visit_endpoint_references(object, bounds, storage, |_, _, _| {
                    count = count.checked_add(1).ok_or_else(capacity_stop)?;
                    Ok(())
                })?;
            if !complete {
                return Err(MaterialError::RequiresReferenceDomain(site));
            }
            Ok(count)
        });
        let [source_count, target_count] = counts;
        let ranks = [source_count?, target_count?];
        let key_bytes = bounds.limits().text_input_bytes.min(limits.document_bytes);
        let maximum = if ranks.contains(&0) || key_bytes == 0 {
            0
        } else {
            limits.values_per_document
        };
        let count = output.word(
            Domain::Unsigned {
                minimum: 0,
                maximum,
            },
            Activity::When {
                controller: extent,
                minimum: 1,
                maximum: 2,
            },
            bounds,
        )?;
        if maximum == 0 {
            return Ok(Self {
                count,
                maximum: 0,
                keys: None,
                first: None,
            });
        }
        let maximum_usize = usize::try_from(maximum).map_err(|_| capacity_stop())?;
        let words = LINK_WORDS
            .checked_mul(maximum_usize)
            .ok_or_else(capacity_stop)?;
        let key_words = usize::try_from(limits.document_bytes.div_ceil(8))
            .ok()
            .and_then(|packed| packed.checked_add(1))
            .ok_or_else(capacity_stop)?;
        output.preflight_words(words.checked_add(key_words).ok_or_else(capacity_stop)?)?;
        let keys = ByteWords::plan(
            limits.document_bytes,
            Activity::When {
                controller: count,
                minimum: 1,
                maximum,
            },
            bounds,
            output,
        )?;
        let mut first = None;
        for position in 0..maximum {
            let activity = Activity::When {
                controller: count,
                minimum: position + 1,
                maximum,
            };
            let ends = [
                Endpoint::plan(
                    ranks[0] - 1,
                    limits.document_bytes,
                    key_bytes,
                    activity,
                    bounds,
                    output,
                )?,
                Endpoint::plan(
                    ranks[1] - 1,
                    limits.document_bytes,
                    key_bytes,
                    activity,
                    bounds,
                    output,
                )?,
            ];
            let positions = [
                position_lane(activity, bounds, output)?,
                position_lane(activity, bounds, output)?,
            ];
            if first.is_none() {
                first = Some(LinkLanes { ends, positions });
            }
        }
        Ok(Self {
            count,
            maximum: maximum_usize,
            keys: Some(keys),
            first,
        })
    }

    pub(super) fn pack(
        &self,
        scope: ProofPopulationScope<'_>,
        declaration: RelationshipDeclaration<'_>,
        position: usize,
        link: RelationshipLink<'_>,
        words: &mut [Word],
        execution: (&Bounds, &StorageBudget),
    ) -> Result<Option<()>, Stop> {
        let (Some(lanes), Some(keys), Some(populations)) =
            (&self.first, &self.keys, link.authored_populations)
        else {
            return Ok(None);
        };
        let count = u64::try_from(position).map_err(|_| capacity_stop())?;
        if position >= self.maximum
            || words.get(self.count) != Some(&Word::I64(count.cast_signed()))
        {
            return Ok(None);
        }
        let offset = position.checked_mul(LINK_WORDS).ok_or_else(capacity_stop)?;
        for (index, end) in declaration.ends.into_iter().enumerate() {
            if lanes.ends[index]
                .pack(
                    scope.observation(),
                    end.object,
                    populations[index],
                    link.ends[index],
                    words,
                    keys,
                    offset,
                    execution,
                )?
                .is_none()
            {
                return Ok(None);
            }
            let lane = lanes.positions[index]
                .checked_add(offset)
                .ok_or_else(capacity_stop)?;
            if pack_position(lane, link.positions[index], words).is_none() {
                return Ok(None);
            }
        }
        words[self.count] = Word::I64(
            count
                .checked_add(1)
                .ok_or_else(capacity_stop)?
                .cast_signed(),
        );
        Ok(Some(()))
    }

    pub(super) fn reify<'a>(
        &self,
        scope: ProofPopulationScope<'a>,
        declaration: RelationshipDeclaration<'a>,
        words: &[Word],
        site: SiteId,
        execution: (&Bounds, &StorageBudget),
    ) -> Result<ReifiedLinks<'a>, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let (bounds, storage) = execution;
        let count = usize::try_from(unsigned_at(words, self.count).ok_or_else(invalid)?)
            .map_err(|_| capacity_stop())?;
        if count > self.maximum {
            return Err(invalid());
        }
        let (key_bytes, keys_lease) = match &self.keys {
            Some(keys) => keys.unpack(words, site, bounds, storage)?,
            None if count == 0 => funded_capacity(0, storage)?,
            None => return Err(invalid()),
        };
        let (mut rows, rows_lease) = funded_capacity(count, storage)?;
        let mut next_key = 0usize;
        for row in 0..count {
            bounds.poll()?;
            let lanes = self.first.as_ref().ok_or_else(invalid)?;
            let offset = row.checked_mul(LINK_WORDS).ok_or_else(capacity_stop)?;
            let mut end = |index: usize| {
                let target = declaration.ends[index].object;
                let endpoint = &lanes.ends[index];
                let rank = unsigned_at(words, endpoint.rank + offset).ok_or_else(invalid)?;
                let population = endpoint_population(scope.observation(), target, rank, execution)?
                    .ok_or_else(invalid)?;
                let first = unsigned_at(words, endpoint.start + offset).ok_or_else(invalid)?;
                let length = unsigned_at(words, endpoint.length + offset).ok_or_else(invalid)?;
                let key = take_key(&key_bytes, &mut next_key, first, length).ok_or_else(invalid)?;
                let position =
                    read_position(words, lanes.positions[index] + offset).ok_or_else(invalid)?;
                Ok::<_, MaterialError<'a>>(ReifiedEnd {
                    population,
                    key,
                    position,
                })
            };
            rows.push([end(0)?, end(1)?]);
        }
        if next_key != key_bytes.len() {
            return Err(invalid());
        }
        Ok(ReifiedLinks {
            key_bytes,
            rows,
            _keys_lease: keys_lease,
            _rows_lease: rows_lease,
        })
    }
}

fn endpoint_population<'a>(
    original: ProofObservation<'a>,
    target: &'a EffectiveId,
    rank: u64,
    execution: (&Bounds, &StorageBudget),
) -> Result<Option<&'a str>, Stop> {
    let (bounds, storage) = execution;
    let mut next = 0u64;
    let mut population = None;
    let complete = original.visit_endpoint_references(target, bounds, storage, |key, _, _| {
        if next == rank {
            population = Some(key.node.as_str());
        }
        next = next.checked_add(1).ok_or_else(capacity_stop)?;
        Ok(())
    })?;
    Ok(population.filter(|_| complete))
}

fn take_key(bytes: &[u8], next: &mut usize, first: u64, length: u64) -> Option<Range<usize>> {
    let start = usize::try_from(first).ok()?;
    let count = usize::try_from(length).ok()?;
    let end = start.checked_add(count)?;
    if start != *next || count == 0 || std::str::from_utf8(bytes.get(start..end)?).is_err() {
        return None;
    }
    *next = end;
    Some(start..end)
}

fn unsigned_at(words: &[Word], index: usize) -> Option<u64> {
    match words.get(index)? {
        Word::I64(value) => Some(value.cast_unsigned()),
        Word::Boolean(_) => None,
    }
}

fn read_position(words: &[Word], index: usize) -> Option<Option<u64>> {
    match (
        words.get(index)?,
        unsigned_at(words, index.checked_add(1)?)?,
    ) {
        (Word::Boolean(false), 0) => Some(None),
        (Word::Boolean(true), ordinal) => Some(Some(ordinal)),
        _ => None,
    }
}

impl Endpoint {
    fn plan<'a>(
        maximum: u64,
        document_bytes: u64,
        key_bytes: u64,
        activity: Activity,
        bounds: &Bounds,
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        let rank = output.word(
            Domain::Unsigned {
                minimum: 0,
                maximum,
            },
            activity,
            bounds,
        )?;
        let start = output.word(
            Domain::Unsigned {
                minimum: 0,
                maximum: document_bytes - 1,
            },
            activity,
            bounds,
        )?;
        let length = output.word(
            Domain::Unsigned {
                minimum: 1,
                maximum: key_bytes,
            },
            activity,
            bounds,
        )?;
        Ok(Self {
            rank,
            start,
            length,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn pack(
        &self,
        original: ProofObservation<'_>,
        target: &EffectiveId,
        population: &str,
        value: &ObjectReference,
        words: &mut [Word],
        keys: &ByteWords,
        offset: usize,
        execution: (&Bounds, &StorageBudget),
    ) -> Result<Option<()>, Stop> {
        let (bounds, storage) = execution;
        let mut next = 0u64;
        let mut selected = None;
        let mut ambiguous = false;
        let complete = original.visit_endpoint_references(
            target,
            bounds,
            storage,
            |key, concrete, universe| {
                if key.node == population
                    && value.object_type() == concrete
                    && value.universe() == universe
                {
                    ambiguous |= selected.replace(next).is_some();
                }
                next = next.checked_add(1).ok_or_else(capacity_stop)?;
                Ok(())
            },
        )?;
        let Some(rank) = selected.filter(|_| complete && !ambiguous) else {
            return Ok(None);
        };
        let bytes = value.object().as_str().as_bytes();
        let length = filament_exact::length_amount(bytes.len());
        bounds.check(LimitKind::TextInputBytes, length)?;
        let Some(start) = keys.append(bytes, words, bounds)? else {
            return Ok(None);
        };
        for (lane, number) in [
            (self.rank, rank),
            (self.start, start),
            (self.length, length),
        ] {
            let position = lane.checked_add(offset).ok_or_else(capacity_stop)?;
            let Some(word) = words.get_mut(position) else {
                return Ok(None);
            };
            *word = Word::I64(number.cast_signed());
        }
        Ok(Some(()))
    }
}

pub(super) fn position_lane<'a>(
    activity: Activity,
    bounds: &Bounds,
    output: &mut Output<'_>,
) -> Result<usize, MaterialError<'a>> {
    let present = output.word(Domain::Boolean, activity, bounds)?;
    output.word(
        Domain::Unsigned {
            minimum: 0,
            maximum: u64::MAX,
        },
        Activity::When {
            controller: present,
            minimum: 1,
            maximum: 1,
        },
        bounds,
    )?;
    Ok(present)
}

pub(super) fn pack_position(
    position: usize,
    ordinal: Option<u64>,
    words: &mut [Word],
) -> Option<()> {
    *words.get_mut(position)? = Word::Boolean(ordinal.is_some());
    if let Some(value) = ordinal {
        *words.get_mut(position.checked_add(1)?)? = Word::I64(value.cast_signed());
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::{read_position, take_key, Word};

    #[test]
    #[trace("FR-060-AC-3", "FR-060-AC-4")]
    fn endpoint_pool_rejects_aliasing_gaps_and_partial_scalars() {
        let bytes = "xé原".as_bytes();
        let mut next = 0;
        assert_eq!(take_key(bytes, &mut next, 0, 1), Some(0..1));
        assert_eq!(take_key(bytes, &mut next, 0, 1), None);
        assert_eq!(take_key(bytes, &mut next, 3, 3), None);
        assert_eq!(take_key(bytes, &mut next, 1, 1), None);
        assert_eq!(take_key(bytes, &mut next, 1, 2), Some(1..3));
        assert_eq!(take_key(bytes, &mut next, 3, 3), Some(3..6));
        assert_eq!(take_key(bytes, &mut next, 6, 0), None);
        assert_eq!(next, bytes.len());
        assert_eq!(
            read_position(&[Word::Boolean(false), Word::I64(0)], 0),
            Some(None)
        );
        assert_eq!(
            read_position(&[Word::Boolean(false), Word::I64(7)], 0),
            None
        );
        assert_eq!(
            read_position(&[Word::Boolean(true), Word::I64(29)], 0),
            Some(Some(29))
        );
    }
}
