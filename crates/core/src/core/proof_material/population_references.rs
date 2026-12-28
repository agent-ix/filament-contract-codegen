// SPDX-License-Identifier: AGPL-3.0-or-later
//! Preserve the checked holder and target population of every active field reference.

use filament_exact::{Bounds, PhysicalStop, PopulationId, Stop, StorageBudget, StorageLease};
use fsl_package_read::ProofFieldPathStep;
use fsl_proof_ir::{
    shape::{FieldInput, Shape, SumDeclaration},
    term::{FieldId, Program, SiteId},
    visit::Edge,
};

use super::{capacity_stop, funded_capacity, FiniteLayout, MaterialError};
use crate::core::physical_layout::Word;

pub(super) struct ReferenceOrigin<'a> {
    pub(super) population: &'a PopulationId,
    pub(super) path: Vec<ProofFieldPathStep>,
    pub(super) map_key: Option<usize>,
    _lease: StorageLease,
}

impl ReferenceOrigin<'_> {
    pub(super) fn agrees(&self, other: &Self) -> bool {
        self.population == other.population
            && self.path == other.path
            && self.map_key == other.map_key
    }
}

pub(super) fn collect<'a>(
    program: &Program<'a>,
    layout: &FiniteLayout,
    first: usize,
    words: &[Word],
    site: SiteId,
    execution: (&Bounds, &StorageBudget),
) -> Result<(Vec<ReferenceOrigin<'a>>, StorageLease), MaterialError<'a>> {
    let (bounds, storage) = execution;
    let nodes = layout.nodes();
    let end = nodes[first].subtree_end;
    let active = |index: usize| -> Result<Option<&'a PopulationId>, MaterialError<'a>> {
        bounds.poll()?;
        let node = &nodes[index];
        let Some(Shape::Ref(reference)) = program.shape(node.shape) else {
            return Ok(None);
        };
        let active = layout
            .slots()
            .node_active(node.activity, words, bounds)
            .map_err(|cause| MaterialError::SiteLayout { site, cause })?;
        Ok(active.then(|| reference.population()))
    };
    let mut count = 0usize;
    for index in first..end {
        if active(index)?.is_some() {
            count = count.checked_add(1).ok_or_else(capacity_stop)?;
        }
    }
    let (mut origins, lease) = funded_capacity(count, storage)?;
    for index in first..end {
        if let Some(population) = active(index)? {
            origins.push(path(
                program, layout, first, index, population, site, execution,
            )?);
        }
    }
    Ok((origins, lease))
}

fn path<'a>(
    program: &Program<'a>,
    layout: &FiniteLayout,
    field: usize,
    reference: usize,
    population: &'a PopulationId,
    site: SiteId,
    execution: (&Bounds, &StorageBudget),
) -> Result<ReferenceOrigin<'a>, MaterialError<'a>> {
    let (bounds, storage) = execution;
    let nodes = layout.nodes();
    let invalid = || MaterialError::NoncanonicalSite(site);
    let mut current = reference;
    let mut depth = 0usize;
    while current != field {
        bounds.poll()?;
        current = nodes[current].parent.ok_or_else(invalid)?;
        depth = depth.checked_add(1).ok_or_else(capacity_stop)?;
    }
    let (mut path, mut lease) = funded_capacity(depth, storage)?;
    let mut map_key = None;
    current = reference;
    while current != field {
        bounds.poll()?;
        let node = &nodes[current];
        let parent = node.parent.ok_or_else(invalid)?;
        let index = usize::try_from(node.index).map_err(|_| capacity_stop())?;
        let step = match node.edge.ok_or_else(invalid)? {
            Edge::Key if current == reference => {
                map_key = Some(index);
                current = parent;
                continue;
            }
            Edge::Value | Edge::Element => ProofFieldPathStep::Index(index),
            Edge::Field(field) => value_slot(program, field, index, site, storage, &mut lease)?,
            Edge::Payload(_, field) => match program.shape(nodes[parent].shape) {
                Some(Shape::Sum {
                    declaration: SumDeclaration::Option,
                    ..
                }) => ProofFieldPathStep::OptionValue,
                Some(Shape::Sum {
                    declaration: SumDeclaration::Union(_),
                    ..
                }) => ProofFieldPathStep::Index(index),
                Some(Shape::Sum {
                    declaration: SumDeclaration::RecordFamily(_),
                    ..
                }) => value_slot(program, field, index, site, storage, &mut lease)?,
                _ => return Err(invalid()),
            },
            _ => return Err(invalid()),
        };
        path.push(step);
        current = parent;
    }
    path.reverse();
    Ok(ReferenceOrigin {
        population,
        path,
        map_key,
        _lease: lease,
    })
}

fn value_slot<'a>(
    program: &Program<'a>,
    field: FieldId,
    index: usize,
    site: SiteId,
    storage: &StorageBudget,
    lease: &mut StorageLease,
) -> Result<ProofFieldPathStep, MaterialError<'a>> {
    let invalid = || MaterialError::NoncanonicalSite(site);
    match program.field_identity(field) {
        Some(FieldInput::Named { name, .. }) => {
            let bytes = name.len();
            let held = storage.reserve(filament_exact::length_amount(bytes))?;
            let mut copied = String::new();
            copied.try_reserve_exact(bytes).map_err(|_| {
                Stop::Physical(PhysicalStop::Allocation {
                    requested_bytes: bytes,
                })
            })?;
            copied.push_str(name);
            lease.merge(held).map_err(|_| invalid())?;
            Ok(ProofFieldPathStep::Field(copied))
        }
        Some(FieldInput::Position { .. }) => Ok(ProofFieldPathStep::Index(index)),
        _ => Err(invalid()),
    }
}
