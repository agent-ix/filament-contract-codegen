// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reify validated physical positions using the FSL/Exact active-node constructors.

use filament_exact::{
    Bounds, FieldValue, ObjectReference, PopulationId, StorageBudget, StorageLease, Value,
};
use fsl_proof_ir::{
    shape::{Presence, Shape},
    term::{FieldId, Program, ShapeId, SiteId},
    transport::{reify_node, ActiveElement, ActiveField, ActiveNode, FieldState, ReifiedValue},
    visit::Edge,
};

use super::population::ReifiedRelationship;
use super::population_references::{self, ReferenceOrigin};
use super::{decode_scalar, funded_capacity, FiniteLayout, MaterialError, NodeLayout};
use crate::core::physical_layout::{Activity, Word};
use fsl_package_read::ProofPopulationScope;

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
    let (mut values, _lease) = decoder.values(0)?;
    values
        .first_mut()
        .and_then(Option::take)
        .map(ReifiedValue::into_exact)
        .ok_or(MaterialError::NoncanonicalSite(site))
}

/// Owned object rows while the candidate is being re-admitted by the model owner.
pub(super) struct ReifiedObject<'a> {
    pub(super) reference: ObjectReference,
    pub(super) fields: Vec<ReifiedAttribute<'a>>,
    _lease: StorageLease,
}

pub(super) struct ReifiedAttribute<'a> {
    pub(super) field: FieldId,
    pub(super) value: FieldValue,
    pub(super) references: Vec<ReferenceOrigin<'a>>,
    _lease: StorageLease,
}

pub(super) struct ReifiedPopulation<'a> {
    pub(super) shape: ShapeId,
    pub(super) site: SiteId,
    pub(super) identity: &'a PopulationId,
    pub(super) complete: bool,
    pub(super) objects: Vec<ReifiedObject<'a>>,
    pub(super) relationships: Vec<ReifiedRelationship<'a>>,
    _object_lease: StorageLease,
    _relationship_lease: StorageLease,
}

pub(super) fn decode_population<'a>(
    program: &Program<'a>,
    layout: &FiniteLayout,
    site: SiteId,
    words: &[Word],
    scope: ProofPopulationScope<'a>,
    execution: (&Bounds, &StorageBudget),
) -> Result<ReifiedPopulation<'a>, MaterialError<'a>> {
    let (bounds, storage) = execution;
    layout
        .slots()
        .validate(words, bounds)
        .map_err(|cause| MaterialError::SiteLayout { site, cause })?;
    let decoder = Decode {
        program,
        layout,
        site,
        words,
        bounds,
        storage,
    };
    let root = layout.nodes().first().ok_or_else(|| decoder.invalid())?;
    let (
        Some(population),
        Some(Shape::Population {
            key,
            objects,
            relationships,
            ..
        }),
    ) = (&root.population, program.shape(root.shape))
    else {
        return Err(MaterialError::RequiresPopulationCandidate(site));
    };
    let (complete, count) = population
        .read_header(words)
        .ok_or_else(|| decoder.invalid())?;
    let (mut values, _value_lease) = decoder.values(1)?;
    let (mut rows, object_lease) = funded_capacity(count, storage)?;
    let mut children = layout.children(0).peekable();
    for row in 0..count {
        bounds.poll()?;
        let (child, node) = children.next().ok_or_else(|| decoder.invalid())?;
        if node.edge != Some(Edge::PopulationObject) || node.index != row as u64 {
            return Err(decoder.invalid());
        }
        let reference = match values[child].take().map(ReifiedValue::into_exact) {
            Some(Value::Reference(reference)) => reference,
            _ => return Err(decoder.invalid()),
        };
        let mut original_fields = objects.is_empty().then_some(&[][..]);
        for original in objects {
            bounds.poll()?;
            if original.concrete() == reference.object_type() {
                original_fields = Some(original.fields());
                break;
            }
        }
        let original_fields = original_fields.ok_or_else(|| decoder.invalid())?;
        let (mut fields, lease) = funded_capacity(original_fields.len(), storage)?;
        while let Some((_, next)) = children.peek() {
            bounds.poll()?;
            let Some(Edge::PopulationField(field)) = next.edge else {
                break;
            };
            let (child, node) = children.next().ok_or_else(|| decoder.invalid())?;
            let guard = node
                .presence
                .map_or(node.activity, |slot| layout.slots().lanes()[slot].activity);
            if !decoder.active(guard)? {
                continue;
            }
            if original_fields
                .get(fields.len())
                .is_none_or(|expected| expected.name() != field)
                || node.index != fields.len() as u64
            {
                return Err(decoder.invalid());
            }
            let value = match decoder.field_state(node)? {
                FieldState::Present => FieldValue::Present(
                    values[child]
                        .take()
                        .ok_or_else(|| decoder.invalid())?
                        .into_exact(),
                ),
                FieldState::Absent => FieldValue::Absent,
                FieldState::Null => FieldValue::Null,
            };
            let (references, lease) = if matches!(&value, FieldValue::Present(_)) {
                population_references::collect(program, layout, child, words, site, execution)?
            } else {
                funded_capacity(0, storage)?
            };
            fields.push(ReifiedAttribute {
                field,
                value,
                references,
                _lease: lease,
            });
        }
        if fields.len() != original_fields.len() {
            return Err(decoder.invalid());
        }
        rows.push(ReifiedObject {
            reference,
            fields,
            _lease: lease,
        });
    }
    let (relationships, relationship_lease) =
        population.reify_relationships(relationships, scope, words, site, execution)?;
    Ok(ReifiedPopulation {
        shape: root.shape,
        site,
        identity: key,
        complete,
        objects: rows,
        relationships,
        _object_lease: object_lease,
        _relationship_lease: relationship_lease,
    })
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
    fn values(
        &self,
        first: usize,
    ) -> Result<(Vec<Option<ReifiedValue<'program, 'a>>>, StorageLease), MaterialError<'a>> {
        let nodes = self.layout.nodes();
        let (mut values, lease) = funded_capacity(nodes.len(), self.storage)?;
        values.resize_with(nodes.len(), || None);
        for (index, node) in nodes.iter().enumerate().skip(first).rev() {
            self.bounds.poll()?;
            if self.active(node.activity)? {
                let value = self.node(index, node, &mut values)?;
                values[index] = Some(value);
            }
        }
        Ok((values, lease))
    }

    fn active(&self, activity: Activity) -> Result<bool, MaterialError<'a>> {
        self.layout
            .slots()
            .node_active(activity, self.words, self.bounds)
            .map_err(|cause| MaterialError::SiteLayout {
                site: self.site,
                cause,
            })
    }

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
            fields.push(match self.field_state(node)? {
                FieldState::Present => ActiveField::Present(
                    field,
                    values[child].as_ref().ok_or_else(|| self.invalid())?,
                ),
                FieldState::Absent => ActiveField::Absent(field),
                FieldState::Null => ActiveField::Null(field),
            });
        }
        if fields.len() != count {
            return Err(self.invalid());
        }
        Ok((fields, lease))
    }

    fn field_state(&self, node: &NodeLayout) -> Result<FieldState, MaterialError<'a>> {
        let presence = match node.presence {
            Some(position) => match self.words[position] {
                Word::I64(presence) => presence,
                _ => return Err(self.invalid()),
            },
            None => 0,
        };
        match (node.presence_kind, presence) {
            (_, 0) => Ok(FieldState::Present),
            (Presence::Optional | Presence::OptionalNullable, 1) => Ok(FieldState::Absent),
            (Presence::Nullable, 1) | (Presence::OptionalNullable, 2) => Ok(FieldState::Null),
            _ => Err(self.invalid()),
        }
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
