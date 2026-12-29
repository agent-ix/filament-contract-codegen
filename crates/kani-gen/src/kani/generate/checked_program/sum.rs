//! Read checked union discriminants and payloads from the original Kani material.

use filament_codegen_core::core::{
    physical_layout::{Activity, Domain},
    proof_material::{FiniteLayout, NodeLayout, SiteLayout},
};
use filament_exact::{length_amount, Bounds, Stop, StorageBudget, StorageLease};
use fsl_proof_ir::{
    shape::{Arm, Field, FieldInput, Presence, Shape, SumDeclaration, Tag},
    term::{Diagnostic, Program, ProofRefusal, Representation, ShapeId, Slot},
    visit::Edge,
};

use super::{allocation, capacity};

#[derive(Clone, Copy)]
pub(super) struct Packed<'plan> {
    pub(super) layout: &'plan FiniteLayout,
    // The original Rust binding stays in scope across checked captures.
    pub(super) binding: Slot,
    pub(super) node: usize,
    pub(super) logical_shape: Option<fsl_proof_ir::term::ShapeId>,
}

impl Packed<'_> {
    pub(super) fn name(self, position: usize) -> String {
        format!("cg_proof_{}_{}", self.binding.ordinal(), position)
    }

    pub(super) fn has_shape(self, program: &Program<'_>, slot: Slot) -> bool {
        program.slot_shape(slot) == Some(self.logical_shape.unwrap_or(self.root().shape))
    }

    pub(super) fn root(&self) -> &NodeLayout {
        &self.layout.nodes()[self.node]
    }

    /// The physical words for this node and all descendants, in absolute layout coordinates.
    pub(super) fn subtree_words(self) -> Option<std::ops::Range<usize>> {
        let nodes = self.layout.nodes();
        let root = nodes.get(self.node)?;
        let end_node = root.subtree_end.checked_sub(1)?;
        if end_node < self.node {
            return None;
        }
        let last = nodes.get(end_node)?;
        let words = root.words.start..last.words.end;
        (!words.is_empty() && self.layout.slots().lanes().get(words.clone()).is_some())
            .then_some(words)
    }

    fn same_position(self, other: Self) -> bool {
        self.binding == other.binding
            && self.node == other.node
            && std::ptr::eq(self.layout, other.layout)
    }

    pub(super) fn payload(
        self,
        tag: Tag,
        field: &Field,
        bounds: &Bounds,
    ) -> Result<Option<Self>, Stop> {
        for (node, child) in self.layout.children(self.node) {
            bounds.poll()?;
            if child.edge == Some(Edge::Payload(tag, field.name())) {
                return Ok(Some(Self {
                    node,
                    logical_shape: None,
                    ..self
                }));
            }
        }
        Ok(None)
    }

    pub(super) fn shares_geometry(self, other: Self, bounds: &Bounds) -> Result<bool, Stop> {
        let (Some(left_words), Some(right_words)) = (self.subtree_words(), other.subtree_words())
        else {
            return Ok(false);
        };
        let (left_start, right_start) = (left_words.start, right_words.start);
        let left = &self.layout.slots().lanes()[left_words];
        let right = &other.layout.slots().lanes()[right_words];
        if left.len() != right.len() {
            return Ok(false);
        }
        for (index, (left, right)) in left.iter().zip(right).enumerate() {
            bounds.poll()?;
            if !same_domain(left.domain, right.domain, left_start, right_start, index) {
                return Ok(false);
            }
            if index != 0 {
                let (
                    Activity::When {
                        controller: l,
                        minimum: lmin,
                        maximum: lmax,
                    },
                    Activity::When {
                        controller: r,
                        minimum: rmin,
                        maximum: rmax,
                    },
                ) = (left.activity, right.activity)
                else {
                    return Ok(false);
                };
                let relative = |controller: usize, start: usize, lane: usize| {
                    controller
                        .checked_sub(start)
                        .filter(|controller| *controller < lane)
                };
                if relative(l, left_start, index) != relative(r, right_start, index)
                    || relative(l, left_start, index).is_none()
                    || (lmin, lmax) != (rmin, rmax)
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn same_domain(
    left: Domain,
    right: Domain,
    left_start: usize,
    right_start: usize,
    offset: usize,
) -> bool {
    match (left, right) {
        (
            Domain::PackedBytes {
                length: left_length,
                offset: left_offset,
            },
            Domain::PackedBytes {
                length: right_length,
                offset: right_offset,
            },
        ) => {
            left_length
                .checked_sub(left_start)
                .zip(right_length.checked_sub(right_start))
                .is_some_and(|(left_relative, right_relative)| {
                    left_relative == right_relative && left_relative < offset
                })
                && left_offset == right_offset
        }
        _ => left == right,
    }
}

enum Entry<'plan> {
    Value(Slot, Packed<'plan>),
    Test(Slot, Packed<'plan>),
    Present(Packed<'plan>),
}

pub(super) struct Bindings<'plan> {
    slots: Vec<Entry<'plan>>,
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
        for entry in self.slots.iter().rev() {
            bounds.poll()?;
            if let Entry::Value(id, packed) = entry {
                if *id == slot {
                    return Ok(Some(*packed));
                }
            }
        }
        Ok(None)
    }

    pub(super) fn tested(
        &self,
        condition: Slot,
        bounds: &Bounds,
    ) -> Result<Option<Packed<'plan>>, Stop> {
        for entry in self.slots.iter().rev() {
            bounds.poll()?;
            if let Entry::Test(id, packed) = entry {
                if *id == condition {
                    return Ok(Some(*packed));
                }
            }
        }
        Ok(None)
    }

    pub(super) fn is_present(&self, value: Packed<'plan>, bounds: &Bounds) -> Result<bool, Stop> {
        for entry in self.slots.iter().rev() {
            bounds.poll()?;
            if let Entry::Present(original) = entry {
                if original.same_position(value) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn mark(&self) -> usize {
        self.slots.len()
    }

    pub(super) fn restore(&mut self, mark: usize) {
        self.slots.truncate(mark);
    }

    pub(super) fn bind(
        &mut self,
        slot: Slot,
        packed: Packed<'plan>,
        storage: &StorageBudget,
    ) -> Result<(), Stop> {
        self.push(Entry::Value(slot, packed), storage)
    }

    pub(super) fn bind_test(
        &mut self,
        slot: Slot,
        packed: Packed<'plan>,
        storage: &StorageBudget,
    ) -> Result<(), Stop> {
        self.push(Entry::Test(slot, packed), storage)
    }

    pub(super) fn enter_present(
        &mut self,
        packed: Packed<'plan>,
        storage: &StorageBudget,
    ) -> Result<(), Stop> {
        self.push(Entry::Present(packed), storage)
    }

    fn push(&mut self, entry: Entry<'plan>, storage: &StorageBudget) -> Result<(), Stop> {
        if self.slots.len() == self.slots.capacity() {
            let count = self
                .slots
                .capacity()
                .checked_mul(2)
                .ok_or_else(capacity)?
                .max(4);
            let bytes = count
                .checked_mul(std::mem::size_of::<Entry<'_>>())
                .ok_or_else(capacity)?;
            let next = storage.reserve(length_amount(bytes))?;
            self.slots
                .try_reserve_exact(count - self.slots.len())
                .map_err(|_| allocation(bytes))?;
            self.lease = next;
        }
        self.slots.push(entry);
        Ok(())
    }
}

pub(super) fn arms<'program, 'source>(
    program: &'program Program<'source>,
    slot: Slot,
) -> Option<&'program [Arm]> {
    shape_arms(program, program.slot_shape(slot)?)
}

pub(super) fn shape_arms<'program>(
    program: &'program Program<'_>,
    shape: ShapeId,
) -> Option<&'program [Arm]> {
    match program.shape(shape)? {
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

pub(super) fn option_payload<'program>(
    program: &'program Program<'_>,
    shape: ShapeId,
) -> Option<(Tag, &'program Field)> {
    let Shape::Sum {
        declaration: SumDeclaration::Option,
        arms,
    } = program.shape(shape)?
    else {
        return None;
    };
    let [none, some] = arms.as_ref() else {
        return None;
    };
    let [field] = some.payload() else { return None };
    (none.tag().position() == 0
        && none.payload().is_empty()
        && some.tag().position() == 1
        && field.presence() == Presence::Required
        && matches!(
            program.field_identity(field.name()),
            Some(FieldInput::BuiltinPayload(0))
        )
        && arms
            .iter()
            .all(|arm| arm.member().is_none() && arm.clock_places().is_empty()))
    .then_some((some.tag(), field))
}

pub(super) fn packed_arms<'program>(
    program: &'program Program<'_>,
    shape: ShapeId,
) -> Option<(&'program [Arm], bool)> {
    match program.shape(shape)? {
        Shape::Sum {
            declaration: SumDeclaration::Union(_),
            arms,
        } => Some((arms, false)),
        Shape::Sum {
            declaration: SumDeclaration::Option,
            arms,
        } if option_payload(program, shape).is_some() => Some((arms, true)),
        _ => None,
    }
}

fn rank(layout: &FiniteLayout, node: &NodeLayout, arms: &[Arm]) -> bool {
    let Some(maximum) = arms
        .len()
        .checked_sub(1)
        .and_then(|n| i64::try_from(n).ok())
    else {
        return false;
    };
    layout
        .slots()
        .lanes()
        .get(node.words.start)
        .is_some_and(|lane| {
            lane.domain
                == (Domain::Unsigned {
                    minimum: 0,
                    maximum: maximum as u64,
                })
                && lane.activity == node.activity
        })
}

fn payload_edge(
    node: &NodeLayout,
    parent: usize,
    controller: usize,
    arm: &Arm,
    index: usize,
    field: &Field,
) -> bool {
    let tag = u64::from(arm.tag().position());
    node.parent == Some(parent)
        && node.edge == Some(Edge::Payload(arm.tag(), field.name()))
        && usize::try_from(node.index).ok() == Some(index)
        && node.shape == field.shape()
        && field.presence() == Presence::Required
        && node.activity
            == (Activity::When {
                controller,
                minimum: tag,
                maximum: tag,
            })
}

fn required_word(index: usize, node: &NodeLayout) -> bool {
    node.words.start == index
        && node.words.len() == 1
        && node.presence_kind == Presence::Required
        && node.presence.is_none()
        && node.available.is_none()
}

pub(super) fn is_rank<'plan>(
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
        let Some(range) = site.draw.as_ref().filter(|range| range.contains(&position)) else {
            continue;
        };
        if slot.site() != Some(representation.site())
            || program
                .slot_shape(*slot)
                .and_then(|shape| packed_arms(program, shape))
                .is_none()
        {
            return Ok(false);
        }
        let layout = &site.physical;
        let index = position - range.start;
        let nodes = layout.nodes();
        let Ok(mut current) = nodes.binary_search_by_key(&index, |node| node.words.start) else {
            return Ok(false);
        };
        loop {
            bounds.poll()?;
            let Some(node) = nodes.get(current) else {
                return Ok(false);
            };
            let Some((arms, _)) = packed_arms(program, node.shape) else {
                return Ok(false);
            };
            if !required_word(node.words.start, node) || !rank(layout, node, arms) {
                return Ok(false);
            }
            let Some(parent) = node.parent else {
                return Ok(current == 0
                    && node.activity == Activity::Always
                    && program.slot_shape(*slot) == Some(node.shape));
            };
            let Some(parent_node) = nodes.get(parent).filter(|_| parent < current) else {
                return Ok(false);
            };
            let Some(Edge::Payload(tag, _)) = node.edge else {
                return Ok(false);
            };
            let Some((arms, option)) = packed_arms(program, parent_node.shape) else {
                return Ok(false);
            };
            let Some(arm) = arms
                .get(tag.position() as usize)
                .filter(|arm| arm.tag() == tag && (option || arm.member().is_some()))
            else {
                return Ok(false);
            };
            let Some((index, field)) = usize::try_from(node.index)
                .ok()
                .and_then(|index| arm.payload().get(index).map(|field| (index, field)))
            else {
                return Ok(false);
            };
            if !payload_edge(node, parent, parent_node.words.start, arm, index, field) {
                return Ok(false);
            }
            current = parent;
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
    program
        .slot_shape(slot)
        .and_then(|shape| packed_arms(program, shape))
        .ok_or(missing)?;
    let id = slot.site().ok_or(missing)?;
    for (representation, site) in manifest {
        bounds.poll()?;
        if representation.site() != id {
            continue;
        }
        let physical = &site.physical;
        let root = physical.nodes().first().ok_or(missing)?;
        let lanes = physical.slots().lanes();
        if representation.slots() != [slot]
            || program.slot_shape(slot) != Some(root.shape)
            || root.parent.is_some()
            || root.activity != Activity::Always
            || root.subtree_end != physical.nodes().len()
            || site
                .draw
                .as_ref()
                .is_some_and(|range| range.len() != lanes.len())
        {
            return Err(missing.into());
        }
        for (parent, node) in physical.nodes().iter().enumerate() {
            bounds.poll()?;
            if let Some(kind) = super::raw_identity_shape(program, node.shape) {
                if site.draw.is_none()
                    || node.subtree_end != parent + 1
                    || node.presence_kind != Presence::Required
                    || node.presence.is_some()
                    || node.available.is_some()
                    || super::raw_identity_code(physical, node, kind, bounds)?.is_none()
                {
                    return Err(missing.into());
                }
                continue;
            }
            if !required_word(node.words.start, node) {
                return Err(missing.into());
            }
            if matches!(program.shape(node.shape), Some(Shape::Bool)) {
                if node.subtree_end != parent + 1
                    || !lanes.get(node.words.start).is_some_and(|lane| {
                        lane.domain == Domain::Boolean && lane.activity == node.activity
                    })
                {
                    return Err(missing.into());
                }
                continue;
            }
            let (arms, option) = packed_arms(program, node.shape).ok_or(missing)?;
            if !rank(physical, node, arms) {
                return Err(missing.into());
            }
            let mut children = physical.children(parent);
            for arm in arms {
                bounds.poll()?;
                if (!option && arm.member().is_none()) || !arm.clock_places().is_empty() {
                    return Err(missing.into());
                }
                for (index, field) in arm.payload().iter().enumerate() {
                    bounds.poll()?;
                    let (_, child) = children.next().ok_or(missing)?;
                    if !payload_edge(child, parent, node.words.start, arm, index, field) {
                        return Err(missing.into());
                    }
                }
            }
            if children.next().is_some() {
                return Err(missing.into());
            }
        }
        return Ok(site);
    }
    Err(missing.into())
}
