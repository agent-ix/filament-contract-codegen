// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pack FSL's authenticated active occurrence stream into already planned physical positions.

use filament_exact::{
    Bounds, CheckedInvariantCause, ObjectReference, Refusal, SemanticStop, Stop, StorageBudget,
    Value,
};
use fsl_package_read::{ProofPopulationScope, ProofPopulationSnapshot};
use fsl_proof_ir::{
    shape::{Presence, RelationshipLink, Shape},
    term::{FieldId, Program, SiteId},
    transport::{AdmittedValue, FieldState, Occurrence},
    visit::Edge,
};

use super::{encode_checked_leaf, funded_capacity, FiniteLayout, MaterialError, NodeLayout};
use crate::core::physical_layout::{LayoutError, Primitive, Word};

pub(super) fn observe<'a>(
    program: &Program<'a>,
    admitted: &AdmittedValue<'_, 'a, '_>,
    candidate: Option<&ProofPopulationSnapshot<'_>>,
    population: Option<ProofPopulationScope<'a>>,
    layout: &FiniteLayout,
    site: SiteId,
    words: &mut [Word],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(), MaterialError<'a>> {
    let lanes = layout.slots().lanes();
    if words.len() != lanes.len() {
        return Err(MaterialError::SiteLayout {
            site,
            cause: LayoutError::Arity {
                expected: lanes.len(),
                provided: words.len(),
            },
        });
    }
    let (mut staged, _lease) = funded_capacity(lanes.len(), storage)?;
    staged.extend(lanes.iter().map(|lane| match lane.domain.primitive() {
        Primitive::Boolean => Word::Boolean(false),
        Primitive::I64 => Word::I64(0),
    }));
    let mut walk = Packing {
        program,
        layout,
        words: &mut staged,
        current: None,
        next: 0,
        native_depth: 0,
    };
    let mut rejected = false;
    let pack = |event| {
        let admitted = match event {
            Occurrence::Exact(value) => walk.leaf(value, bounds, storage)?,
            Occurrence::PopulationMember(reference) => walk.member(reference, bounds, storage)?,
            Occurrence::RelationshipLink(index, position, link) => {
                walk.relationship_link(index, position, link, population, (bounds, storage))?
            }
            Occurrence::Unavailable => walk.unavailable(),
            event => walk.event(event),
        };
        if admitted.is_some() {
            return Ok(());
        }
        rejected = true;
        // Stop FSL's traversal at the first physical refusal. Retain its
        // Codegen site below instead of presenting this internal walk stop.
        Err(Stop::Semantic(SemanticStop::Refused(
            Refusal::CheckedInvariant {
                cause: CheckedInvariantCause::ValueKindMismatch,
            },
        )))
    };
    let observed = match candidate {
        Some(candidate) => admitted.walk_snapshot(candidate, bounds, storage, pack),
        None => admitted.walk(bounds, storage, pack),
    };
    if rejected {
        return Err(MaterialError::NoncanonicalSite(site));
    }
    observed.map_err(MaterialError::Transport)?;
    if walk.current.is_some() || walk.next != layout.nodes().len() {
        return Err(MaterialError::NoncanonicalSite(site));
    }
    layout
        .slots()
        .validate(&staged, bounds)
        .map_err(|cause| MaterialError::SiteLayout { site, cause })?;
    words.copy_from_slice(&staged);
    Ok(())
}

struct Packing<'out, 'a> {
    program: &'out Program<'a>,
    layout: &'out FiniteLayout,
    words: &'out mut [Word],
    current: Option<usize>,
    next: usize,
    native_depth: usize,
}

impl Packing<'_, '_> {
    fn relationship_link(
        &mut self,
        index: usize,
        position: usize,
        link: RelationshipLink<'_>,
        scope: Option<ProofPopulationScope<'_>>,
        execution: (&Bounds, &StorageBudget),
    ) -> Result<Option<()>, Stop> {
        let Some(node) = self
            .current
            .and_then(|position| self.layout.nodes().get(position))
        else {
            return Ok(None);
        };
        let (Some(population), Some(Shape::Population { relationships, .. })) =
            (&node.population, self.program.shape(node.shape))
        else {
            return Ok(None);
        };
        let Some(relationship) = relationships.get(index) else {
            return Ok(None);
        };
        population.link(
            index,
            position,
            link,
            relationship,
            scope,
            self.words,
            execution,
        )
    }

    fn unavailable(&mut self) -> Option<()> {
        let node = self.layout.nodes().get(self.current?)?;
        *self.words.get_mut(node.available?)? = Word::Boolean(false);
        Some(())
    }

    fn leaf(
        &mut self,
        value: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        let Some(node) = self
            .current
            .and_then(|position| self.layout.nodes().get(position))
        else {
            return Ok(None);
        };
        let Some(shape) = self.program.shape(node.shape) else {
            return Ok(None);
        };
        if node.population.is_some() {
            let Shape::Population { key, .. } = shape else {
                return Ok(None);
            };
            return Ok(
                matches!(value, Value::Population(original) if *key == original).then_some(()),
            );
        }
        if let Some(native) = &node.native {
            return if self.native_depth == 0 {
                native.pack(shape, value, self.words, bounds, storage)
            } else {
                Ok(Some(()))
            };
        }
        let range = node.words.clone();
        encode_checked_leaf(
            shape,
            value,
            &self.layout.slots().lanes()[range.clone()],
            &mut self.words[range],
            bounds,
            storage,
        )
    }

    fn member(
        &mut self,
        reference: &ObjectReference,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<()>, Stop> {
        let Some(node) = self
            .current
            .and_then(|position| self.layout.nodes().get(position))
        else {
            return Ok(None);
        };
        let (Some(native), Some(shape)) = (&node.native, self.program.shape(node.shape)) else {
            return Ok(None);
        };
        if node.edge != Some(Edge::PopulationObject) {
            return Ok(None);
        }
        native.pack_reference(shape, reference, self.words, bounds, storage)
    }

    fn event(&mut self, event: Occurrence<'_>) -> Option<()> {
        let nodes = self.layout.nodes();
        if self
            .current
            .is_some_and(|current| nodes[current].native.is_some())
        {
            match event {
                Occurrence::Enter(..) => {
                    self.native_depth = self.native_depth.checked_add(1)?;
                    return Some(());
                }
                Occurrence::Exit(_) if self.native_depth > 0 => {
                    self.native_depth -= 1;
                    return Some(());
                }
                Occurrence::Exit(_) => {}
                _ => return Some(()),
            }
        }
        match event {
            Occurrence::Enter(shape, position) => {
                let index = if let Some(position) = position {
                    self.child(|node| {
                        node.edge == Some(position.edge) && node.index == position.index as u64
                    })?
                } else if self.current.is_none() && self.next == 0 {
                    0
                } else {
                    return None;
                };
                if nodes.get(index)?.shape != shape {
                    return None;
                }
                if let Some(available) = nodes[index].available {
                    self.words[available] = Word::Boolean(true);
                }
                self.current = Some(index);
                self.next = index + 1;
            }
            Occurrence::Exit(shape) => {
                let node = nodes.get(self.current?)?;
                if node.shape != shape {
                    return None;
                }
                self.current = node.parent;
                self.next = node.subtree_end;
            }
            Occurrence::Arm(tag) => self.put(Word::I64(i64::from(tag.position())))?,
            Occurrence::Count(count) => {
                let node = nodes.get(self.current?)?;
                if let Some(population) = &node.population {
                    population.live(count, self.words)?;
                } else {
                    self.put(Word::I64((count as u64).cast_signed()))?;
                }
            }
            Occurrence::Unicode(value) => self.put(Word::I64(i64::from(u32::from(value))))?,
            Occurrence::Octet(value) => self.put(Word::I64(i64::from(value)))?,
            Occurrence::JsonBoolean(value) => self.put(Word::Boolean(value))?,
            Occurrence::Field(field, state) => self.field(field, state)?,
            Occurrence::PopulationComplete(complete) => {
                nodes
                    .get(self.current?)?
                    .population
                    .as_ref()?
                    .complete(complete, self.words)?;
            }
            Occurrence::PopulationRelationship(index, declaration, complete) => {
                let node = nodes.get(self.current?)?;
                let Shape::Population { relationships, .. } = self.program.shape(node.shape)?
                else {
                    return None;
                };
                node.population.as_ref()?.relationship(
                    index,
                    declaration,
                    complete,
                    relationships.get(index)?,
                    self.words,
                )?;
            }
            Occurrence::Exact(_)
            | Occurrence::JsonNumber(_)
            | Occurrence::PopulationMember(_)
            | Occurrence::RelationshipLink(..)
            | Occurrence::Unavailable => return None,
        }
        Some(())
    }

    fn put(&mut self, word: Word) -> Option<()> {
        let node = self.layout.nodes().get(self.current?)?;
        if node.words.len() != 1 {
            return None;
        }
        *self.words.get_mut(node.words.start)? = word;
        Some(())
    }

    fn child(&self, matches: impl Fn(&NodeLayout) -> bool) -> Option<usize> {
        let parent_index = self.current?;
        let nodes = self.layout.nodes();
        let parent = nodes.get(parent_index)?;
        let mut candidate = self.next;
        while candidate < parent.subtree_end {
            let node = nodes.get(candidate)?;
            if node.parent != Some(parent_index) {
                return None;
            }
            if matches(node) {
                return Some(candidate);
            }
            candidate = node.subtree_end;
        }
        None
    }

    fn field(&mut self, field: FieldId, state: FieldState) -> Option<()> {
        let parent = self.layout.nodes().get(self.current?)?;
        let candidate = self.child(|node| match node.edge {
            Some(Edge::Field(name) | Edge::PopulationField(name)) => name == field,
            Some(Edge::Payload(tag, name)) => {
                name == field
                    && self.words.get(parent.words.start)
                        == Some(&Word::I64(i64::from(tag.position())))
            }
            _ => false,
        })?;
        let node = self.layout.nodes().get(candidate)?;
        let code = match (node.presence_kind, state) {
            (_, FieldState::Present) => 0,
            (Presence::Optional | Presence::OptionalNullable, FieldState::Absent)
            | (Presence::Nullable, FieldState::Null) => 1,
            (Presence::OptionalNullable, FieldState::Null) => 2,
            _ => return None,
        };
        if let Some(lane) = node.presence {
            self.words[lane] = Word::I64(code);
        }
        if state != FieldState::Present {
            self.next = node.subtree_end;
        }
        Some(())
    }
}
