//! Read checked union discriminants and payloads from the original Kani material.

use filament_codegen_core::core::{
    physical_layout::{Activity, Domain},
    proof_material::{FiniteLayout, SiteLayout},
};
use filament_exact::{length_amount, Bounds, Stop, StorageBudget, StorageLease};
use fsl_proof_ir::{
    shape::{Arm, Field, Presence, Shape, SumDeclaration, Tag},
    term::{Diagnostic, Program, ProofRefusal, Representation, Slot},
    visit::Edge,
};

use super::{allocation, capacity};

#[derive(Clone, Copy)]
pub(super) struct Packed<'plan> {
    pub(super) layout: &'plan FiniteLayout,
    // The original Rust binding stays in scope across checked captures.
    pub(super) binding: Slot,
}

impl Packed<'_> {
    pub(super) fn name(self, position: usize) -> String {
        format!("cg_proof_{}_{}", self.binding.ordinal(), position)
    }

    pub(super) fn has_shape(self, program: &Program<'_>, slot: Slot) -> bool {
        program.slot_shape(slot) == Some(self.layout.nodes()[0].shape)
    }

    pub(super) fn field_position(
        self,
        tag: Tag,
        field: &Field,
        bounds: &Bounds,
    ) -> Result<Option<usize>, Stop> {
        for (_, child) in self.layout.children(0) {
            bounds.poll()?;
            if child.edge == Some(Edge::Payload(tag, field.name())) {
                return Ok(Some(child.words.start));
            }
        }
        Ok(None)
    }
}

pub(super) struct Bindings<'plan> {
    slots: Vec<(Slot, Packed<'plan>)>,
    lease: StorageLease,
}

impl<'plan> Bindings<'plan> {
    pub(super) fn new(storage: &StorageBudget) -> Result<Self, Stop> {
        Ok(Self {
            slots: Vec::new(),
            lease: storage.reserve(0)?,
        })
    }

    pub(super) fn get(&self, slot: Slot, bounds: &Bounds) -> Result<Option<Packed<'plan>>, Stop> {
        for (id, packed) in self.slots.iter().copied().rev() {
            bounds.poll()?;
            if id == slot {
                return Ok(Some(packed));
            }
        }
        Ok(None)
    }

    pub(super) fn bind(
        &mut self,
        slot: Slot,
        packed: Packed<'plan>,
        storage: &StorageBudget,
    ) -> Result<(), Stop> {
        if self.slots.len() == self.slots.capacity() {
            let count = self
                .slots
                .capacity()
                .checked_mul(2)
                .ok_or_else(capacity)?
                .max(4);
            let bytes = count
                .checked_mul(std::mem::size_of::<(Slot, Packed<'_>)>())
                .ok_or_else(capacity)?;
            let next = storage.reserve(length_amount(bytes))?;
            self.slots
                .try_reserve_exact(count - self.slots.len())
                .map_err(|_| allocation(bytes))?;
            self.lease = next;
        }
        self.slots.push((slot, packed));
        Ok(())
    }
}

pub(super) fn arms<'program, 'source>(
    program: &'program Program<'source>,
    slot: Slot,
) -> Option<&'program [Arm]> {
    match program
        .slot_shape(slot)
        .and_then(|shape| program.shape(shape))?
    {
        Shape::Sum {
            declaration: SumDeclaration::Union(_),
            arms,
        } => Some(arms),
        _ => None,
    }
}

pub(super) fn selected(arms: &[Arm], tag: Tag) -> Option<&Arm> {
    arms.get(tag.position() as usize)
        .filter(|arm| arm.tag() == tag && arm.member().is_some())
}

pub(super) fn is_root_rank<'plan>(
    program: &Program<'_>,
    position: usize,
    manifest: impl Iterator<Item = (&'plan Representation, &'plan SiteLayout)>,
    bounds: &Bounds,
) -> Result<bool, Stop> {
    for (representation, site) in manifest {
        bounds.poll()?;
        let [slot] = representation.slots() else {
            continue;
        };
        if site
            .draw
            .as_ref()
            .is_some_and(|range| range.start == position)
            && slot.site() == Some(representation.site())
            && arms(program, *slot).is_some()
            && site.physical.nodes().first().is_some_and(|node| {
                node.words == (0..1) && program.slot_shape(*slot) == Some(node.shape)
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn layout<'plan, 'source>(
    program: &Program<'source>,
    slot: Slot,
    manifest: impl Iterator<Item = (&'plan Representation, &'plan SiteLayout)>,
    bounds: &Bounds,
    missing: Diagnostic<'source>,
) -> Result<&'plan SiteLayout, ProofRefusal<'source>> {
    let arms = arms(program, slot).ok_or(missing)?;
    let id = slot.site().ok_or(missing)?;
    for (representation, site) in manifest {
        bounds.poll()?;
        if representation.site() != id {
            continue;
        }
        let physical = &site.physical;
        let root = physical.nodes().first().ok_or(missing)?;
        let lanes = physical.slots().lanes();
        let maximum =
            u64::try_from(arms.len().checked_sub(1).ok_or(missing)?).map_err(|_| capacity())?;
        if representation.slots() != [slot]
            || program.slot_shape(slot) != Some(root.shape)
            || root.parent.is_some()
            || root.words != (0..1)
            || root.activity != Activity::Always
            || lanes.first().is_none_or(|lane| {
                lane.domain
                    != (Domain::Unsigned {
                        minimum: 0,
                        maximum,
                    })
                    || lane.activity != Activity::Always
            })
            || i64::try_from(maximum).is_err()
        {
            return Err(missing.into());
        }
        let mut children = physical.children(0);
        for arm in arms {
            bounds.poll()?;
            if arm.member().is_none() || !arm.clock_places().is_empty() {
                return Err(missing.into());
            }
            let rank = u64::from(arm.tag().position());
            let active = Activity::When {
                controller: root.words.start,
                minimum: rank,
                maximum: rank,
            };
            for (index, field) in arm.payload().iter().enumerate() {
                bounds.poll()?;
                let (_, child) = children.next().ok_or(missing)?;
                if child.parent != Some(0)
                    || child.edge != Some(Edge::Payload(arm.tag(), field.name()))
                    || child.index != u64::try_from(index).map_err(|_| capacity())?
                    || child.shape != field.shape()
                    || child.presence_kind != Presence::Required
                    || field.presence() != Presence::Required
                    || child.presence.is_some()
                    || child.available.is_some()
                    || child.activity != active
                    || !matches!(program.shape(field.shape()), Some(Shape::Bool))
                    || child.words.len() != 1
                    || lanes.get(child.words.start).is_none_or(|lane| {
                        lane.domain != Domain::Boolean || lane.activity != active
                    })
                {
                    return Err(missing.into());
                }
            }
        }
        if children.next().is_some() || lanes.len() != physical.nodes().len() {
            return Err(missing.into());
        }
        return Ok(site);
    }
    Err(missing.into())
}
