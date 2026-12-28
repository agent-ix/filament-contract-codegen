// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded relationship rows in the original model's endpoint rank order.

use filament_exact::{Bounds, EffectiveId, ObjectReference, Stop, StorageBudget};
use fsl_package_read::ProofObservation;
use fsl_proof_ir::{
    shape::{RelationshipDeclaration, RelationshipLink},
    term::SiteId,
};

use super::{capacity_stop, finite::Output, native::ByteWords, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

/// The exact original observation and the declared FR-106 document limit.
#[derive(Clone, Copy, Debug)]
pub(super) struct PopulationScope<'a> {
    pub(super) original: ProofObservation<'a>,
    pub(super) rows: u64,
    pub(super) document_bytes: u64,
}

#[derive(Debug)]
pub(super) struct CandidateLinks {
    count: usize,
    maximum: usize,
    keys: Option<ByteWords>,
    first: Option<LinkLanes>,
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
        scope: PopulationScope<'a>,
        declaration: RelationshipDeclaration<'a>,
        extent: usize,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
        site: SiteId,
    ) -> Result<Self, MaterialError<'a>> {
        let (bounds, storage) = execution;
        let [source, target] = declaration.ends;
        let limits = [source.object, target.object].map(|object| {
            let mut count = 0u64;
            let complete =
                scope
                    .original
                    .visit_endpoint_references(object, bounds, storage, |_, _, _| {
                        count = count.checked_add(1).ok_or_else(capacity_stop)?;
                        Ok(())
                    })?;
            if !complete {
                return Err(MaterialError::RequiresReferenceDomain(site));
            }
            Ok(count)
        });
        let [source_count, target_count] = limits;
        let ranks = [source_count?, target_count?];
        let key_bytes = bounds.limits().text_input_bytes.min(scope.document_bytes);
        let maximum = if ranks.contains(&0) || key_bytes == 0 {
            0
        } else {
            scope.rows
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
        let key_words = usize::try_from(scope.document_bytes.div_ceil(8))
            .ok()
            .and_then(|packed| packed.checked_add(1))
            .ok_or_else(capacity_stop)?;
        output.preflight_words(words.checked_add(key_words).ok_or_else(capacity_stop)?)?;
        let keys = ByteWords::plan(
            scope.document_bytes,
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
                    scope.document_bytes,
                    key_bytes,
                    activity,
                    bounds,
                    output,
                )?,
                Endpoint::plan(
                    ranks[1] - 1,
                    scope.document_bytes,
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
        scope: PopulationScope<'_>,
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
                    scope.original,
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
        let Some(start) = keys.append(bytes, words, bounds)? else {
            return Ok(None);
        };
        let length = filament_exact::length_amount(bytes.len());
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
