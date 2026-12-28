// SPDX-License-Identifier: AGPL-3.0-or-later
//! Physical observations of a population borrowed from the checked owner.

use std::mem::size_of;

use filament_exact::{Bounds, Stop, StorageBudget, StorageLease};
use fsl_package_read::ProofPopulationScope;
use fsl_proof_ir::shape::{
    PopulationObject, PopulationRelationship, ReferenceDomain, RelationshipDeclaration,
    RelationshipLink,
};
use fsl_proof_ir::term::SiteId;

use super::population_links::{pack_position, position_lane, CandidateLinks, ReifiedLinks};
use super::{capacity_stop, finite::Output, funded_capacity, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Word};

#[derive(Debug)]
pub(super) struct PopulationLayout {
    complete: usize,
    live: usize,
    relations: Vec<RelationLayout>,
    _lease: StorageLease,
}

pub(super) struct ReifiedRelationship<'a> {
    pub(super) declaration: RelationshipDeclaration<'a>,
    pub(super) complete: bool,
    pub(super) links: ReifiedLinks<'a>,
}

#[derive(Debug)]
struct RelationLayout {
    extent: usize,
    rows: RelationRows,
}

#[derive(Debug)]
enum RelationRows {
    Original { first: usize },
    Candidate(CandidateLinks),
}

impl PopulationLayout {
    pub(super) fn plan<'a>(
        extent: (u64, u64),
        relationships: &[PopulationRelationship<'a>],
        scope: Option<ProofPopulationScope<'a>>,
        activity: Activity,
        execution: (&Bounds, &StorageBudget),
        output: &mut Output<'_>,
        site: SiteId,
    ) -> Result<Option<Self>, MaterialError<'a>> {
        let (bounds, storage) = execution;
        let complete = output.word(Domain::Boolean, activity, bounds)?;
        let live = output.word(
            Domain::Unsigned {
                minimum: extent.0,
                maximum: extent.1,
            },
            activity,
            bounds,
        )?;
        let geometry_bytes = relationships
            .len()
            .checked_mul(size_of::<RelationLayout>())
            .ok_or_else(capacity_stop)?;
        let mut relations = if output.retaining_nodes() {
            Some(funded_capacity(relationships.len(), storage)?)
        } else {
            // Hold the metadata charge while sizing every slot in this pass.
            None
        };
        let _sizing = if relations.is_none() {
            Some(storage.reserve(filament_exact::length_amount(geometry_bytes))?)
        } else {
            None
        };
        for relationship in relationships {
            bounds.poll()?;
            let extent = output.word(
                Domain::Unsigned {
                    minimum: 0,
                    maximum: 2,
                },
                activity,
                bounds,
            )?;
            let rows = match scope.filter(|scope| scope.relationship_rows().is_some()) {
                Some(scope) => {
                    for link in relationship.links() {
                        bounds.poll()?;
                        if link.authored_populations.is_none() {
                            return Err(MaterialError::RequiresPopulationCandidate(site));
                        }
                    }
                    RelationRows::Candidate(CandidateLinks::plan(
                        scope,
                        relationship.declaration(),
                        extent,
                        execution,
                        output,
                        site,
                    )?)
                }
                None => {
                    let first = extent.checked_add(1).ok_or_else(capacity_stop)?;
                    let words = relationship
                        .links()
                        .len()
                        .checked_mul(4)
                        .ok_or_else(capacity_stop)?;
                    output.preflight_words(words)?;
                    for _ in relationship.links() {
                        position_lane(activity, bounds, output)?;
                        position_lane(activity, bounds, output)?;
                    }
                    RelationRows::Original { first }
                }
            };
            if let Some((relations, _)) = &mut relations {
                relations.push(RelationLayout { extent, rows });
            }
        }
        Ok(relations.map(|(relations, lease)| Self {
            complete,
            live,
            relations,
            _lease: lease,
        }))
    }

    pub(super) fn complete(&self, value: bool, words: &mut [Word]) -> Option<()> {
        *words.get_mut(self.complete)? = Word::Boolean(value);
        Some(())
    }

    pub(super) fn live(&self, count: usize, words: &mut [Word]) -> Option<()> {
        *words.get_mut(self.live)? = Word::I64(u64::try_from(count).ok()?.cast_signed());
        Some(())
    }

    pub(super) fn read_header(&self, words: &[Word]) -> Option<(bool, usize)> {
        let (Word::Boolean(complete), Word::I64(live)) =
            (words.get(self.complete)?, words.get(self.live)?)
        else {
            return None;
        };
        Some((*complete, usize::try_from(live.cast_unsigned()).ok()?))
    }

    pub(super) fn reify_relationships<'a>(
        &self,
        original: &[PopulationRelationship<'a>],
        scope: ProofPopulationScope<'a>,
        words: &[Word],
        site: SiteId,
        execution: (&Bounds, &StorageBudget),
    ) -> Result<(Vec<ReifiedRelationship<'a>>, StorageLease), MaterialError<'a>> {
        let (bounds, storage) = execution;
        let (mut decoded, lease) = funded_capacity(self.relations.len(), storage)?;
        for (layout, original) in self.relations.iter().zip(original) {
            bounds.poll()?;
            let complete = match words.get(layout.extent) {
                Some(Word::I64(0)) => continue,
                Some(Word::I64(1)) => false,
                Some(Word::I64(2)) => true,
                _ => return Err(MaterialError::NoncanonicalSite(site)),
            };
            let RelationRows::Candidate(rows) = &layout.rows else {
                return Err(MaterialError::RequiresPopulationCandidate(site));
            };
            let declaration = original.declaration();
            let links = rows.reify(scope, declaration, words, site, execution)?;
            decoded.push(ReifiedRelationship {
                declaration,
                complete,
                links,
            });
        }
        Ok((decoded, lease))
    }

    pub(super) fn relationship(
        &self,
        index: usize,
        declaration: RelationshipDeclaration<'_>,
        complete: Option<bool>,
        original: &PopulationRelationship<'_>,
        words: &mut [Word],
    ) -> Option<()> {
        let retained = original.declaration();
        let layout = self.relations.get(index)?;
        if retained.package != declaration.package
            || retained.node != declaration.node
            || matches!(layout.rows, RelationRows::Original { .. })
                && original.complete() != complete
        {
            return None;
        }
        *words.get_mut(layout.extent)? = Word::I64(match complete {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        });
        Some(())
    }

    pub(super) fn link(
        &self,
        index: usize,
        position: usize,
        link: RelationshipLink<'_>,
        original: &PopulationRelationship<'_>,
        scope: Option<ProofPopulationScope<'_>>,
        words: &mut [Word],
        execution: (&Bounds, &StorageBudget),
    ) -> Result<Option<()>, Stop> {
        let Some(layout) = self.relations.get(index) else {
            return Ok(None);
        };
        match &layout.rows {
            RelationRows::Original { first } => {
                Ok(Self::original_link(*first, position, link, original, words))
            }
            RelationRows::Candidate(rows) => {
                let Some(scope) = scope else { return Ok(None) };
                rows.pack(
                    scope,
                    original.declaration(),
                    position,
                    link,
                    words,
                    execution,
                )
            }
        }
    }

    fn original_link(
        first: usize,
        position: usize,
        link: RelationshipLink<'_>,
        original: &PopulationRelationship<'_>,
        words: &mut [Word],
    ) -> Option<()> {
        // The sealed relationship row retains the ordered, whole source and target keys.
        // Their original position is the immutable endpoint binding for this layout.
        if &link != original.links().get(position)? {
            return None;
        }
        let first = first.checked_add(position.checked_mul(4)?)?;
        for (end, ordinal) in link.positions.into_iter().enumerate() {
            pack_position(first.checked_add(2 * end)?, ordinal, words)?;
        }
        Some(())
    }
}

/// A single occurrence of each original concrete type's field layout.
/// The group's guard selects its consecutive ranks in FSL's reference order.
pub(super) struct PopulationRanks {
    ranks: Vec<Option<(u64, u64)>>,
    _lease: StorageLease,
}

impl PopulationRanks {
    pub(super) fn plan<'a>(
        reference: &ReferenceDomain<'a>,
        objects: &[PopulationObject<'a>],
        site: SiteId,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, MaterialError<'a>> {
        let (mut ranks, lease) = funded_capacity::<Option<(u64, u64)>>(objects.len(), storage)?;
        ranks.resize(objects.len(), None);
        let mut next = 0u64;
        let mut contiguous = true;
        let complete = reference.visit_concrete_members(bounds, storage, |actual, _| {
            for (position, object) in objects.iter().enumerate() {
                bounds.poll()?;
                if object.concrete() == actual {
                    let entry = &mut ranks[position];
                    if let Some((_, last)) = entry {
                        contiguous &= last.checked_add(1) == Some(next);
                        *last = next;
                    } else {
                        *entry = Some((next, next));
                    }
                    break;
                }
            }
            next = next.checked_add(1).ok_or_else(capacity_stop)?;
            Ok(())
        })?;
        if !complete || !contiguous {
            return Err(MaterialError::RequiresReferenceDomain(site));
        }
        Ok(Self {
            ranks,
            _lease: lease,
        })
    }

    pub(super) fn of(&self, object: usize) -> Option<(u64, u64)> {
        self.ranks.get(object).copied().flatten()
    }
}
