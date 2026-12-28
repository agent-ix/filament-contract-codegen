// SPDX-License-Identifier: AGPL-3.0-or-later
//! Read concrete playback at the original shared material's positions.

use std::mem::size_of;

use filament_codegen_core::core::{
    physical_layout::{Primitive, Word},
    proof_material::{draw_binding, KaniMaterial, Material, MaterialError, MemberSource, SiteId},
};
use filament_exact::{Needed, PhysicalStop, Stop, StorageBudget, StorageLease, Value};
use fsl_replay_base::witness::WitnessValue;

use super::{check_bytes, check_values_and_harness, read_entry, DecodeFailure};
use crate::kani::{
    abi::KaniPrimitiveType,
    output::playback::{Playback, WitnessDecodeLimits},
};

#[derive(Debug)]
pub(crate) enum SharedPlaybackError<'a> {
    Decode(DecodeFailure),
    Material(MaterialError<'a>),
    Stopped(Stop),
}

/// Reified inputs retained under the original material's storage owner.
pub(crate) struct SharedWitness {
    values: Vec<(SiteId, Value)>,
    _lease: StorageLease,
}

impl SharedWitness {
    pub(crate) fn values(&self) -> &[(SiteId, Value)] {
        &self.values
    }
}

/// The selected assertion of the authenticated generated artifact.
pub(crate) struct SelectedPlayback<'a> {
    pub harness: &'a str,
    pub module: &'a str,
    pub assertion: &'a str,
    pub transcript: &'a Playback<'a>,
    pub limits: WitnessDecodeLimits,
}

/// Decode and reify the original sites before passing any observation to the evaluator.
/// The artifact owner calls this with its authenticated assertion identity.
pub(crate) fn decode_shared<'program, 'source, Job, Snapshot, Abi>(
    material: &Material<'program, 'source, KaniMaterial<'program, 'source, Job, Snapshot, Abi>>,
    selected: SelectedPlayback<'_>,
) -> Result<SharedWitness, SharedPlaybackError<'source>>
where
    Job: MemberSource<'source, Snapshot, Abi>,
{
    let plan = material.plan();
    let transcript = selected.transcript;
    check_bytes(
        selected.harness,
        selected.module,
        transcript,
        selected.limits,
    )
    .map_err(SharedPlaybackError::Decode)?;
    check_values_and_harness(
        selected.harness,
        selected.module,
        transcript,
        selected.limits,
    )
    .map_err(SharedPlaybackError::Decode)?;
    if !transcript.matches_generated_assertion_message(selected.assertion) {
        return Err(SharedPlaybackError::Decode(DecodeFailure::new(
            "cg_witness_assertion_mismatch",
            selected.harness,
            transcript.check_clause,
        )));
    }
    if transcript.entries.len() != plan.draw_count() {
        return Err(SharedPlaybackError::Decode(DecodeFailure::new(
            "kani_witness_arity_mismatch",
            selected.harness,
            transcript.check_text,
        )));
    }
    let (bounds, storage) = plan.execution_scope();
    bounds.poll().map_err(SharedPlaybackError::Stopped)?;
    let (mut words, _word_lease) =
        reserve(plan.draw_count(), storage).map_err(SharedPlaybackError::Stopped)?;
    for (_, site) in plan.manifest() {
        let Some(draws) = &site.draw else { continue };
        for (position, lane) in draws.clone().zip(site.physical.slots().lanes()) {
            bounds.poll().map_err(SharedPlaybackError::Stopped)?;
            let (comment, bytes) = &transcript.entries[position];
            let name = draw_binding(position);
            let primitive = match lane.domain.primitive() {
                Primitive::Boolean => KaniPrimitiveType::Boolean,
                Primitive::I64 => KaniPrimitiveType::I64,
            };
            let word = match read_entry(transcript.harness, &name, primitive, comment, bytes)
                .map_err(SharedPlaybackError::Decode)?
            {
                WitnessValue::Boolean(value) => Some(Word::Boolean(value)),
                WitnessValue::Integer(value) => i64::try_from(value).ok().map(Word::I64),
                _ => None,
            }
            .ok_or_else(|| {
                SharedPlaybackError::Decode(DecodeFailure::new(
                    "kani_witness_unsupported_value",
                    transcript.harness,
                    &name,
                ))
            })?;
            words.push(word);
        }
    }
    let playback = plan
        .validate_playback(&words)
        .map_err(SharedPlaybackError::Material)?;
    let count = plan
        .manifest()
        .filter(|(_, site)| site.draw.is_some())
        .count();
    let (mut values, lease) = reserve(count, storage).map_err(SharedPlaybackError::Stopped)?;
    for (representation, site) in plan.manifest() {
        if site.draw.is_some() {
            let original = representation.site();
            let value = plan
                .reify_draw(material.program(), original, playback)
                .map_err(SharedPlaybackError::Material)?;
            values.push((original, value));
        }
    }
    Ok(SharedWitness {
        values,
        _lease: lease,
    })
}

fn reserve<T>(count: usize, storage: &StorageBudget) -> Result<(Vec<T>, StorageLease), Stop> {
    let bytes =
        count
            .checked_mul(size_of::<T>())
            .ok_or(Stop::Physical(PhysicalStop::Capacity {
                requested: Needed::Unrepresentable,
            }))?;
    let lease = storage.reserve(filament_exact::length_amount(bytes))?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| {
        Stop::Physical(PhysicalStop::Allocation {
            requested_bytes: bytes,
        })
    })?;
    Ok((values, lease))
}
