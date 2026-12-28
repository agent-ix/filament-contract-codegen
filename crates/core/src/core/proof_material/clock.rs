// SPDX-License-Identifier: AGPL-3.0-or-later
//! A clock place's original model universe and exact canonical place spelling.

use filament_exact::{Bounds, ClockPlaceReference, Stop, StorageBudget, StorageLease, UniverseId};
use fsl_package_read::ProofPopulationScope;
use fsl_proof_ir::term::SiteId;

use super::{capacity_stop, finite::Output, funded_capacity, native::ByteWords, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Debug)]
pub(super) struct ClockWords {
    universe: usize,
    universes: Vec<UniverseId>,
    place: Option<ByteWords>,
    _lease: StorageLease,
}

impl ClockWords {
    pub(super) fn plan<'a>(
        scope: ProofPopulationScope<'a>,
        site: SiteId,
        activity: Activity,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
    ) -> Result<Self, MaterialError<'a>> {
        let (bounds, storage) = execution;
        let observation = scope.observation();
        let mut count = 0usize;
        observation.visit_clock_universes(bounds, storage, |_| {
            count = count.checked_add(1).ok_or_else(capacity_stop)?;
            Ok(())
        })?;
        let (mut universes, lease) = funded_capacity(count, storage)?;
        observation.visit_clock_universes(bounds, storage, |universe| {
            if universes.len() == count {
                return Err(capacity_stop());
            }
            universes.push(universe.clone());
            Ok(())
        })?;
        if universes.len() != count {
            return Err(MaterialError::RequiresReferenceDomain(site));
        }
        let (universe, place) = match count.checked_sub(1) {
            Some(maximum) => (
                output.word(
                    Domain::Unsigned {
                        minimum: 0,
                        maximum: u64::try_from(maximum).map_err(|_| capacity_stop())?,
                    },
                    activity,
                    bounds,
                )?,
                Some(ByteWords::plan(
                    bounds.limits().text_input_bytes,
                    activity,
                    bounds,
                    output,
                )?),
            ),
            None => (output.word(Domain::Never, activity, bounds)?, None),
        };
        Ok(Self {
            universe,
            universes,
            place,
            _lease: lease,
        })
    }

    pub(super) fn pack(
        &self,
        value: &ClockPlaceReference,
        slots: &mut [Word],
        bounds: &Bounds,
    ) -> Result<Option<()>, Stop> {
        let Some(place) = &self.place else {
            return Ok(None);
        };
        for (rank, universe) in self.universes.iter().enumerate() {
            bounds.poll()?;
            if universe == value.universe() {
                slots[self.universe] = Word::I64(
                    u64::try_from(rank)
                        .map_err(|_| capacity_stop())?
                        .cast_signed(),
                );
                return place.pack_input(value.text().as_bytes(), slots, bounds);
            }
        }
        Ok(None)
    }

    pub(super) fn reify<'a>(
        &self,
        slots: &[Word],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<ClockPlaceReference, MaterialError<'a>> {
        let invalid = || MaterialError::NoncanonicalSite(site);
        let Word::I64(rank) = slots[self.universe] else {
            return Err(invalid());
        };
        let rank = usize::try_from(rank.cast_unsigned()).map_err(|_| invalid())?;
        let universe = self.universes.get(rank).ok_or_else(invalid)?;
        let place = self.place.as_ref().ok_or_else(invalid)?;
        let (bytes, _lease) = place.unpack(slots, site, bounds, storage)?;
        let place = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        match ClockPlaceReference::new(universe.clone(), place, bounds, storage) {
            Ok(reference) => Ok(reference),
            Err(Stop::Semantic(_)) => Err(invalid()),
            Err(stop) => Err(stop.into()),
        }
    }
}
