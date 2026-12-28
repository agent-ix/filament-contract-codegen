// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reify validated physical positions using the FSL/Exact active-node constructors.

use filament_exact::{Bounds, StorageBudget, Value};
use fsl_proof_ir::{
    shape::{Presence, Shape},
    term::{Program, SiteId},
    transport::{reify_node, ActiveElement, ActiveField, ActiveNode, ReifiedValue},
    visit::Edge,
};

use super::{decode_scalar, funded_capacity, FiniteLayout, MaterialError, NodeLayout};
use crate::core::physical_layout::Word;

pub(super) fn decode<'a>(
    program: &Program<'a>,
    layout: &FiniteLayout,
    site: SiteId,
    words: &[Word],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Value, MaterialError<'a>> {
    let decoder = Decode {
        program,
        layout,
        site,
        words,
        bounds,
        storage,
    };
    let nodes = layout.nodes();
    let (mut values, _lease) = funded_capacity(nodes.len(), storage)?;
    values.resize_with(nodes.len(), || None);

    for (index, node) in nodes.iter().enumerate().rev() {
        bounds.poll()?;
        let active = layout
            .slots()
            .node_active(node.activity, words, bounds)
            .map_err(|cause| MaterialError::SiteLayout { site, cause })?;
        if active {
            let value = decoder.node(index, node, &mut values)?;
            values[index] = Some(value);
        }
    }
    values
        .first_mut()
        .and_then(Option::take)
        .map(ReifiedValue::into_exact)
        .ok_or(MaterialError::NoncanonicalSite(site))
}

struct Decode<'program, 'a> {
    program: &'program Program<'a>,
    layout: &'program FiniteLayout,
    site: SiteId,
    words: &'program [Word],
    bounds: &'program Bounds,
    storage: &'program StorageBudget,
}

impl<'program, 'a> Decode<'program, 'a> {
    fn node(
        &self,
        index: usize,
        node: &NodeLayout,
        values: &mut [Option<ReifiedValue<'program, 'a>>],
    ) -> Result<ReifiedValue<'program, 'a>, MaterialError<'a>> {
        let shape = self
            .program
            .shape(node.shape)
            .ok_or(MaterialError::UnsupportedSite(self.site))?;
        if let Some(native) = &node.native {
            let value = native.reify(
                shape,
                self.program.shape_domain(node.shape),
                self.words,
                self.site,
                self.bounds,
                self.storage,
            )?;
            return ReifiedValue::leaf(self.program, node.shape, value, self.bounds, self.storage)
                .map_err(MaterialError::Transport);
        }
        match shape {
            Shape::Product { fields, .. } => {
                let (fields, _lease) = self.fields(index, fields.len(), None, values)?;
                self.reify(node, ActiveNode::Product(&fields))
            }
            Shape::Sum { arms, .. } => {
                let tag = usize::try_from(self.word(node)?).map_err(|_| self.invalid())?;
                let arm = arms.get(tag).ok_or_else(|| self.invalid())?;
                let (fields, _lease) =
                    self.fields(index, arm.payload().len(), Some(arm.tag()), values)?;
                self.reify(node, ActiveNode::Arm(arm.tag(), &fields))
            }
            Shape::Seq { .. } => {
                let count = usize::try_from(self.word(node)?).map_err(|_| self.invalid())?;
                let (mut elements, _lease) = funded_capacity(count, self.storage)?;
                for (child, element) in self.layout.children(index).take(count) {
                    self.bounds.poll()?;
                    if element.edge != Some(Edge::Element) || element.index != elements.len() as u64
                    {
                        return Err(self.invalid());
                    }
                    if element
                        .available
                        .is_some_and(|position| self.words[position] == Word::Boolean(false))
                    {
                        elements.push(ActiveElement::Unavailable);
                    } else {
                        let value = values[child].as_ref().ok_or_else(|| self.invalid())?;
                        elements.push(ActiveElement::Value(value));
                    }
                }
                if elements.len() != count {
                    return Err(self.invalid());
                }
                self.reify(node, ActiveNode::Elements(&elements))
            }
            Shape::Map { .. } => {
                let count = usize::try_from(self.word(node)?).map_err(|_| self.invalid())?;
                let (mut entries, _lease) = funded_capacity(count, self.storage)?;
                let mut children = self.layout.children(index);
                for row in 0..count {
                    self.bounds.poll()?;
                    let mut take = |edge| {
                        let (child, node) = children.next().ok_or_else(|| self.invalid())?;
                        if node.edge != Some(edge) || node.index != row as u64 {
                            return Err(self.invalid());
                        }
                        values[child].take().ok_or_else(|| self.invalid())
                    };
                    entries.push((take(Edge::Key)?, take(Edge::Value)?));
                }
                self.reify(node, ActiveNode::Entries(&entries))
            }
            Shape::Bool | Shape::Scalar(_) | Shape::Tag(_) => {
                let range = node.words.clone();
                let leaf = decode_scalar(
                    shape,
                    &self.layout.slots().lanes()[range.clone()],
                    &self.words[range],
                    self.site,
                    self.bounds,
                    self.storage,
                )?;
                ReifiedValue::leaf(self.program, node.shape, leaf, self.bounds, self.storage)
                    .map_err(MaterialError::Transport)
            }
            Shape::Ref(_) | Shape::Population { .. } => {
                Err(MaterialError::UnsupportedSite(self.site))
            }
        }
    }

    fn reify(
        &self,
        node: &NodeLayout,
        children: ActiveNode<'_, 'program, 'a>,
    ) -> Result<ReifiedValue<'program, 'a>, MaterialError<'a>> {
        reify_node(
            self.program,
            node.shape,
            children,
            self.bounds,
            self.storage,
        )
        .map_err(MaterialError::Transport)
    }

    fn fields<'node>(
        &self,
        parent: usize,
        count: usize,
        tag: Option<fsl_proof_ir::shape::Tag>,
        values: &'node [Option<ReifiedValue<'program, 'a>>],
    ) -> Result<
        (
            Vec<ActiveField<'node, 'program, 'a>>,
            filament_exact::StorageLease,
        ),
        MaterialError<'a>,
    > {
        let (mut fields, lease) = funded_capacity(count, self.storage)?;
        for (child, node) in self.layout.children(parent) {
            self.bounds.poll()?;
            let field = match (node.edge, tag) {
                (Some(Edge::Field(field)), None) => field,
                (Some(Edge::Payload(actual, field)), Some(expected)) if actual == expected => field,
                (Some(Edge::Payload(..)), Some(_)) => continue,
                _ => return Err(self.invalid()),
            };
            let presence = if let Some(position) = node.presence {
                let Word::I64(presence) = self.words[position] else {
                    return Err(self.invalid());
                };
                presence
            } else {
                0
            };
            fields.push(match (node.presence_kind, presence) {
                (_, 0) => ActiveField::Present(
                    field,
                    values[child].as_ref().ok_or_else(|| self.invalid())?,
                ),
                (Presence::Optional | Presence::OptionalNullable, 1) => ActiveField::Absent(field),
                (Presence::Nullable, 1) | (Presence::OptionalNullable, 2) => {
                    ActiveField::Null(field)
                }
                _ => return Err(self.invalid()),
            });
        }
        if fields.len() != count {
            return Err(self.invalid());
        }
        Ok((fields, lease))
    }

    fn word(&self, node: &NodeLayout) -> Result<u64, MaterialError<'a>> {
        match &self.words[node.words.clone()] {
            [Word::I64(value)] => Ok(value.cast_unsigned()),
            _ => Err(self.invalid()),
        }
    }

    fn invalid(&self) -> MaterialError<'a> {
        MaterialError::NoncanonicalSite(self.site)
    }
}
