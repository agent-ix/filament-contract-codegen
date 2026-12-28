// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pack FSL's authenticated active occurrence stream into already planned physical positions.

use filament_exact::{Bounds, Stop, StorageBudget, Value};
use fsl_proof_ir::{
    shape::Presence,
    term::{FieldId, Program, SiteId},
    transport::{AdmittedValue, FieldState, Occurrence},
    visit::Edge,
};

use super::{encode_checked_leaf, funded_capacity, FiniteLayout, MaterialError, NodeLayout};
use crate::core::physical_layout::{LayoutError, Primitive, Word};

pub(super) fn observe<'a>(
    program: &Program<'a>,
    admitted: &AdmittedValue<'_, 'a, '_>,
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
    let mut complete = true;
    admitted
        .walk(bounds, storage, |event| {
            if complete {
                complete = match event {
                    Occurrence::Exact(value) => walk.leaf(value, bounds, storage)?.is_some(),
                    event => walk.event(event).is_some(),
                };
            }
            Ok(())
        })
        .map_err(MaterialError::Transport)?;
    if !complete || walk.current.is_some() || walk.next != layout.nodes().len() {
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
            Occurrence::Count(count) => self.put(Word::I64((count as u64).cast_signed()))?,
            Occurrence::Unicode(value) => self.put(Word::I64(i64::from(u32::from(value))))?,
            Occurrence::Octet(value) => self.put(Word::I64(i64::from(value)))?,
            Occurrence::JsonBoolean(value) => self.put(Word::Boolean(value))?,
            Occurrence::Field(field, state) => self.field(field, state)?,
            Occurrence::Exact(_)
            | Occurrence::JsonNumber(_)
            | Occurrence::PopulationComplete(_)
            | Occurrence::PopulationMember(_)
            | Occurrence::PopulationRelationship(..)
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
            Some(Edge::Field(name)) => name == field,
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
