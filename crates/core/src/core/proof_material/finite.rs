// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finite slot geometry over the owner-ordered proof schema.

use std::{mem::size_of, ops::Range};

use filament_exact::{Bounds, NativeIntegerInterval, QuantityCarrier, StorageBudget, StorageLease};
use fsl_package_read::ProofPopulationScope;
use fsl_proof_ir::{
    shape::{Extent, Order, Presence, QuantityDomain, ScalarLaw, Shape, Size},
    term::{Program, ShapeId, SiteId},
    visit::{self, Edge},
};

use super::native::NativeLayout;
use super::population::{PopulationLayout, PopulationRanks};
use super::quantity::decimal_machine_span;
use super::{capacity_stop, funded_capacity, IntegerOffset, MaterialError};
use crate::core::physical_layout::{Activity, Domain, Lane, PhysicalSlots};

/// Physical positions for one occurrence, with its schema and edge still owned by FSL.
#[derive(Debug)]
pub struct NodeLayout {
    pub shape: ShapeId,
    pub parent: Option<usize>,
    pub edge: Option<Edge>,
    pub index: u64,
    pub activity: Activity,
    /// The separate lane of a field whose presence is variable.
    pub presence: Option<usize>,
    pub presence_kind: Presence,
    /// Whether a retained sequence position supplies a value when demanded.
    pub available: Option<usize>,
    pub words: Range<usize>,
    pub(super) native: Option<NativeLayout>,
    pub(super) population: Option<PopulationLayout>,
    /// The end of this node's subtree in physical preorder.
    pub subtree_end: usize,
}

impl NodeLayout {
    /// Borrow the JSON row positions emitted and read back at this checked site.
    pub fn json_arena(&self) -> Option<&super::JsonArena> {
        match &self.native {
            Some(NativeLayout::Json(arena)) => Some(arena),
            _ => None,
        }
    }

    /// The bounded integer code used for both symbolic admission and replay.
    pub fn integer_offset(&self) -> Option<&IntegerOffset> {
        match &self.native {
            Some(NativeLayout::IntegerOffset(offset)) => Some(offset),
            _ => None,
        }
    }
}

/// Exact sized lane allocation for one original site.
pub struct FiniteLayout {
    slots: PhysicalSlots,
    nodes: Vec<NodeLayout>,
    population: bool,
    _lease: StorageLease,
}

#[derive(Clone, Copy)]
pub(super) enum SitePurpose {
    Observation { integer_constant: Option<i128> },
    SymbolicDraw,
    ExistingClauseDraw,
}

impl FiniteLayout {
    pub(super) fn new<'a>(
        program: &Program<'a>,
        site: SiteId,
        root: ShapeId,
        purpose: SitePurpose,
        population: Option<ProofPopulationScope<'a>>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, MaterialError<'a>> {
        bounds.poll()?;
        let levels = usize::try_from(program.bounds().depth())
            .ok()
            .and_then(|depth| depth.checked_add(1))
            .ok_or_else(capacity_stop)?;
        let shape_count = program.shapes().len();
        let stack_len = levels.checked_mul(shape_count).ok_or_else(capacity_stop)?;
        let (mut stack, _stack_storage) = funded_capacity(stack_len, storage)?;
        let mut sizing = Output {
            words: 0,
            nodes: 0,
            writer: None,
            sizing: Some(storage.reserve(0)?),
            purpose,
            population: false,
        };
        traverse(
            program,
            site,
            root,
            population,
            (bounds, storage),
            &mut stack,
            &mut sizing,
        )?;
        let (word_count, node_count) = (sizing.words, sizing.nodes);
        drop(sizing);
        let mut slots = PhysicalSlots::new(word_count, bounds, storage)?;
        let (mut nodes, lease) = funded_capacity(node_count, storage)?;
        let mut output = Output {
            words: 0,
            nodes: 0,
            writer: Some((&mut slots, &mut nodes)),
            sizing: None,
            purpose,
            population: false,
        };
        traverse(
            program,
            site,
            root,
            population,
            (bounds, storage),
            &mut stack,
            &mut output,
        )?;
        if output.words != word_count || output.nodes != node_count {
            return Err(MaterialError::UnsupportedSite(site));
        }
        let population = output.population;
        Ok(Self {
            slots,
            nodes,
            population,
            _lease: lease,
        })
    }

    pub const fn slots(&self) -> &PhysicalSlots {
        &self.slots
    }

    pub fn nodes(&self) -> &[NodeLayout] {
        &self.nodes
    }

    pub(super) const fn contains_population(&self) -> bool {
        self.population
    }

    pub fn children(&self, parent: usize) -> impl Iterator<Item = (usize, &NodeLayout)> {
        let end = self.nodes[parent].subtree_end;
        std::iter::successors((parent + 1 < end).then_some(parent + 1), move |child| {
            let next = self.nodes[*child].subtree_end;
            (next < end).then_some(next)
        })
        .map(|position| (position, &self.nodes[position]))
    }
}

pub(super) struct Output<'out> {
    words: usize,
    nodes: usize,
    writer: Option<(&'out mut PhysicalSlots, &'out mut Vec<NodeLayout>)>,
    sizing: Option<StorageLease>,
    purpose: SitePurpose,
    population: bool,
}

impl Output<'_> {
    pub(super) fn symbolic(&self) -> bool {
        !matches!(self.purpose, SitePurpose::Observation { .. })
    }

    pub(super) fn integer_constant(&self) -> Option<i128> {
        match self.purpose {
            SitePurpose::Observation { integer_constant } => integer_constant,
            _ => None,
        }
    }

    pub(super) fn existing_clause(&self) -> bool {
        matches!(self.purpose, SitePurpose::ExistingClauseDraw)
    }

    pub(super) fn integer_offsets(&self) -> bool {
        matches!(self.purpose, SitePurpose::SymbolicDraw)
    }

    pub(super) const fn word_position(&self) -> usize {
        self.words
    }

    pub(super) fn retaining_nodes(&self) -> bool {
        self.writer.is_some()
    }

    pub(super) fn word<'a>(
        &mut self,
        domain: Domain,
        activity: Activity,
        bounds: &Bounds,
    ) -> Result<usize, MaterialError<'a>> {
        let position = self.words;
        self.words = self.words.checked_add(1).ok_or_else(capacity_stop)?;
        self.check_sizing()?;
        if let Some((slots, _)) = &mut self.writer {
            slots.push(Lane { domain, activity }, bounds)?;
        }
        Ok(position)
    }

    fn node<'a>(&mut self, draft: NodeLayout) -> Result<usize, MaterialError<'a>> {
        let position = self.nodes;
        self.nodes = self.nodes.checked_add(1).ok_or_else(capacity_stop)?;
        self.check_sizing()?;
        if let Some((_, nodes)) = &mut self.writer {
            nodes.push(draft);
        }
        Ok(position)
    }

    fn finish(&mut self, position: usize) {
        if let Some((_, nodes)) = &mut self.writer {
            nodes[position].subtree_end = self.nodes;
        }
    }

    fn check_sizing<'a>(&mut self) -> Result<(), MaterialError<'a>> {
        if let Some(sizing) = &mut self.sizing {
            let word_bytes = self
                .words
                .checked_mul(size_of::<Lane>())
                .ok_or_else(capacity_stop)?;
            let node_bytes = self
                .nodes
                .checked_mul(size_of::<NodeLayout>())
                .ok_or_else(capacity_stop)?;
            let bytes = word_bytes
                .checked_add(node_bytes)
                .ok_or_else(capacity_stop)?;
            sizing.resize(filament_exact::length_amount(bytes))?;
        }
        Ok(())
    }

    pub(super) fn preflight_words<'a>(&mut self, words: usize) -> Result<(), MaterialError<'a>> {
        let bytes = words
            .checked_mul(size_of::<Lane>())
            .ok_or_else(capacity_stop)?;
        self.preflight_bytes(bytes)
    }

    fn preflight_bytes<'a>(&mut self, bytes: usize) -> Result<(), MaterialError<'a>> {
        if let Some(sizing) = &mut self.sizing {
            let original = sizing.bytes();
            let minimum = original
                .checked_add(filament_exact::length_amount(bytes))
                .ok_or_else(capacity_stop)?;
            sizing.resize(minimum)?;
            sizing.resize(original)?;
        }
        Ok(())
    }

    fn preflight_nodes<'a>(
        &mut self,
        count: u64,
        per_entry: usize,
    ) -> Result<(), MaterialError<'a>> {
        if let Some(sizing) = &mut self.sizing {
            let nodes = usize::try_from(count)
                .ok()
                .and_then(|count| count.checked_mul(per_entry))
                .ok_or_else(capacity_stop)?;
            let bytes = nodes
                .checked_mul(size_of::<NodeLayout>())
                .ok_or_else(capacity_stop)?;
            let original = sizing.bytes();
            let minimum = original
                .checked_add(filament_exact::length_amount(bytes))
                .ok_or_else(capacity_stop)?;
            sizing.resize(minimum)?;
            sizing.resize(original)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Child {
    shape: ShapeId,
    edge: Option<Edge>,
    index: u64,
    presence: Presence,
    sequence_position: bool,
    activity: Activity,
}

struct Frame {
    node: usize,
    shape: ShapeId,
    depth: u32,
    activity: Activity,
    first_word: usize,
    cursor: usize,
    population: Option<PopulationCursor>,
}

struct PopulationCursor {
    minimum: u64,
    maximum: usize,
    reference_word: Option<usize>,
    object: usize,
    field: usize,
    ranks: PopulationRanks,
}

fn traverse<'a>(
    program: &Program<'a>,
    site: SiteId,
    root: ShapeId,
    population: Option<ProofPopulationScope<'a>>,
    execution: (&Bounds, &StorageBudget),
    stack: &mut Vec<Frame>,
    output: &mut Output<'_>,
) -> Result<(), MaterialError<'a>> {
    let (bounds, _) = execution;
    let original = Child {
        shape: root,
        edge: None,
        index: 0,
        presence: Presence::Required,
        sequence_position: false,
        activity: Activity::Always,
    };
    enter(
        program,
        site,
        original,
        None,
        Some(program.bounds().depth()),
        population,
        execution,
        stack,
        output,
    )?;
    while let Some(parent) = stack.last_mut() {
        bounds.poll()?;
        let shape = program
            .shape(parent.shape)
            .ok_or(MaterialError::UnsupportedSite(site))?;
        let Some(child) = next_child(shape, parent, site, output.words, bounds)? else {
            output.finish(parent.node);
            stack.pop();
            continue;
        };
        let parent_node = parent.node;
        let depth = parent.depth;
        // A cycle closes when a shape repeats in this unfolding. A wrapper
        // already seen in an earlier unfolding can still take its base case.
        let repeated = stack
            .iter()
            .rev()
            .take_while(|frame| frame.depth == depth)
            .any(|frame| frame.shape == child.shape);
        let depth = if repeated {
            depth.checked_sub(1)
        } else {
            Some(depth)
        };
        enter(
            program,
            site,
            child,
            Some(parent_node),
            depth,
            population,
            execution,
            stack,
            output,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn enter<'a>(
    program: &Program<'a>,
    site: SiteId,
    child: Child,
    parent: Option<usize>,
    depth: Option<u32>,
    population_scope: Option<ProofPopulationScope<'a>>,
    execution: (&Bounds, &StorageBudget),
    stack: &mut Vec<Frame>,
    output: &mut Output<'_>,
) -> Result<(), MaterialError<'a>> {
    let (bounds, storage) = execution;
    bounds.poll()?;
    let mut activity = child.activity;
    let available = if child.sequence_position {
        let position = output.word(Domain::Boolean, activity, bounds)?;
        activity = Activity::When {
            controller: position,
            minimum: 1,
            maximum: 1,
        };
        Some(position)
    } else {
        None
    };
    let presence_bound = match child.presence {
        Presence::Required => None,
        Presence::Optional | Presence::Nullable => Some(1),
        Presence::OptionalNullable => Some(2),
    };
    let presence = if let Some(maximum) = presence_bound {
        let position = output.word(
            Domain::Unsigned {
                minimum: 0,
                maximum,
            },
            activity,
            bounds,
        )?;
        activity = Activity::When {
            controller: position,
            minimum: 0,
            maximum: 0,
        };
        Some(position)
    } else {
        None
    };
    let first_word = output.words;
    let shape = program
        .shape(child.shape)
        .ok_or(MaterialError::UnsupportedSite(site))?;
    let native = if depth.is_some() {
        NativeLayout::plan(
            shape,
            site,
            program.shape_domain(child.shape),
            population_scope,
            activity,
            execution,
            output,
        )?
    } else {
        None
    };
    let descend = depth.filter(|_| native.is_none());
    let mut population = None;
    let mut population_cursor = None;
    if descend.is_some() {
        match shape {
            Shape::Seq { size, .. } => output.preflight_nodes(cardinality(*size, site)?.1, 1)?,
            Shape::Map { size, .. } => output.preflight_nodes(cardinality(*size, site)?.1, 2)?,
            _ => {}
        }
        if let Shape::Population {
            object,
            cap,
            observation,
            objects,
            relationships,
            ..
        } = shape
        {
            if observation.is_none()
                || output.symbolic()
                    && (parent.is_some()
                        || population_scope.is_none_or(|scope| {
                            !relationships.is_empty() && scope.relationship_rows().is_none()
                        }))
            {
                return Err(MaterialError::RequiresPopulationCandidate(site));
            }
            output.population = true;
            let extent = cardinality(*cap, site)?;
            let Some(Shape::Ref(reference)) = program.shape(*object) else {
                return Err(MaterialError::RequiresReferenceDomain(site));
            };
            output.preflight_nodes(extent.1, 1)?;
            let ranks = PopulationRanks::plan(reference, objects, site, bounds, storage)?;
            population_cursor = Some(PopulationCursor {
                minimum: extent.0,
                maximum: usize::try_from(extent.1).map_err(|_| capacity_stop())?,
                reference_word: None,
                object: 0,
                field: 0,
                ranks,
            });
            population = PopulationLayout::plan(
                extent,
                relationships,
                population_scope,
                activity,
                execution,
                output,
                site,
            )?;
        } else {
            own_words(shape, activity, bounds, site, output)?;
        }
    } else if depth.is_none() {
        output.word(Domain::Never, activity, bounds)?;
    }
    let node = output.node(NodeLayout {
        shape: child.shape,
        parent,
        edge: child.edge,
        index: child.index,
        activity,
        presence,
        presence_kind: child.presence,
        available,
        words: first_word..output.words,
        native,
        population,
        subtree_end: output.nodes,
    })?;
    if let Some(depth) = descend {
        if stack.len() == stack.capacity() {
            return Err(capacity_stop().into());
        }
        stack.push(Frame {
            node,
            shape: child.shape,
            depth,
            activity,
            first_word,
            cursor: 0,
            population: population_cursor,
        });
    } else {
        output.finish(node);
    }
    Ok(())
}

fn next_child<'a>(
    shape: &Shape<'a>,
    frame: &mut Frame,
    site: SiteId,
    next_word: usize,
    bounds: &Bounds,
) -> Result<Option<Child>, MaterialError<'a>> {
    if let Shape::Population {
        object, objects, ..
    } = shape
    {
        return next_population_child(*object, objects, frame, site, next_word, bounds);
    }
    let position = frame.cursor;
    let (edge_position, index, activity) = match shape {
        Shape::Seq { size, .. } | Shape::Map { size, .. } => {
            let (minimum, maximum) = cardinality(*size, site)?;
            let width = if matches!(shape, Shape::Map { .. }) {
                2
            } else {
                1
            };
            let count = usize::try_from(maximum)
                .ok()
                .and_then(|maximum| maximum.checked_mul(width))
                .ok_or_else(capacity_stop)?;
            if position >= count {
                return Ok(None);
            }
            let index = (position / width) as u64;
            (
                position % width,
                index,
                Activity::When {
                    controller: frame.first_word,
                    minimum: minimum.max(index + 1),
                    maximum,
                },
            )
        }
        _ => (position, position as u64, frame.activity),
    };
    let Some((edge, child)) = visit::edges(shape)
        .filter_map(|(edge, child)| child.map(|child| (edge, child)))
        .nth(edge_position)
    else {
        return Ok(None);
    };
    frame.cursor = position.checked_add(1).ok_or_else(capacity_stop)?;
    let (presence, activity, index) = match (shape, edge) {
        (Shape::Product { fields, .. }, Edge::Field(name)) => {
            let field = fields
                .get(position)
                .filter(|field| field.name() == name)
                .ok_or(MaterialError::UnsupportedSite(site))?;
            (field.presence(), activity, index)
        }
        (Shape::Sum { arms, .. }, Edge::Payload(tag, name)) => {
            let variant = usize::try_from(tag.position()).map_err(|_| capacity_stop())?;
            let arm = arms
                .get(variant)
                .filter(|arm| arm.tag() == tag)
                .ok_or(MaterialError::UnsupportedSite(site))?;
            let field = arm
                .payload()
                .iter()
                .position(|field| field.name() == name)
                .ok_or(MaterialError::UnsupportedSite(site))?;
            let tag = u64::from(tag.position());
            (
                arm.payload()[field].presence(),
                Activity::When {
                    controller: frame.first_word,
                    minimum: tag,
                    maximum: tag,
                },
                field as u64,
            )
        }
        _ => (Presence::Required, activity, index),
    };
    Ok(Some(Child {
        shape: child,
        edge: Some(edge),
        index,
        presence,
        sequence_position: matches!(
            shape,
            Shape::Seq {
                order: Order::Sequence,
                ..
            }
        ),
        activity,
    }))
}

fn next_population_child<'a>(
    reference: ShapeId,
    objects: &[fsl_proof_ir::shape::PopulationObject<'a>],
    frame: &mut Frame,
    site: SiteId,
    next_word: usize,
    bounds: &Bounds,
) -> Result<Option<Child>, MaterialError<'a>> {
    let cursor = frame
        .population
        .as_mut()
        .ok_or(MaterialError::RequiresPopulationCandidate(site))?;
    let live = frame.first_word.checked_add(1).ok_or_else(capacity_stop)?;
    while frame.cursor < cursor.maximum {
        bounds.poll()?;
        let Some(rank) = cursor.reference_word else {
            cursor.reference_word = Some(next_word);
            return Ok(Some(Child {
                shape: reference,
                edge: Some(Edge::PopulationObject),
                index: frame.cursor as u64,
                presence: Presence::Required,
                sequence_position: false,
                activity: Activity::When {
                    controller: live,
                    minimum: cursor.minimum.max((frame.cursor + 1) as u64),
                    maximum: cursor.maximum as u64,
                },
            }));
        };
        while let Some(object) = objects.get(cursor.object) {
            bounds.poll()?;
            if let (Some((minimum, maximum)), Some(field)) = (
                cursor.ranks.of(cursor.object),
                object.fields().get(cursor.field),
            ) {
                let index = cursor.field as u64;
                cursor.field += 1;
                return Ok(Some(Child {
                    shape: field.shape(),
                    edge: Some(Edge::PopulationField(field.name())),
                    index,
                    presence: field.presence(),
                    sequence_position: false,
                    activity: Activity::When {
                        controller: rank,
                        minimum,
                        maximum,
                    },
                }));
            }
            cursor.object += 1;
            cursor.field = 0;
        }
        frame.cursor += 1;
        cursor.reference_word = None;
        cursor.object = 0;
    }
    Ok(None)
}

fn cardinality<'a>(size: Size, site: SiteId) -> Result<(u64, u64), MaterialError<'a>> {
    match size {
        Size::Finite(bound) => Ok((bound.minimum(), bound.maximum())),
        Size::Mathematical => Err(MaterialError::RequiresBound(site)),
    }
}

fn own_words<'a>(
    shape: &Shape<'a>,
    activity: Activity,
    bounds: &Bounds,
    site: SiteId,
    output: &mut Output<'_>,
) -> Result<(), MaterialError<'a>> {
    let mut lane = |domain| output.word(domain, activity, bounds);
    match shape {
        Shape::Product { .. } => {}
        Shape::Bool => {
            lane(Domain::Boolean)?;
        }
        Shape::Tag(declaration) => {
            lane(tag_domain(declaration.variants().count()))?;
        }
        Shape::Sum { arms, .. } => {
            lane(tag_domain(arms.len()))?;
        }
        Shape::Seq { size, .. } | Shape::Map { size, .. } => {
            let (minimum, maximum) = cardinality(*size, site)?;
            lane(Domain::Unsigned { minimum, maximum })?;
        }
        Shape::Scalar(ScalarLaw::Integral(Extent::Finite(interval))) => {
            let span = NativeIntegerInterval::try_from(*interval)
                .map_err(|_| MaterialError::UnsupportedSite(site))?;
            integer_words(span.lower(), span.upper(), &mut lane)?;
        }
        Shape::Scalar(ScalarLaw::Integral(Extent::Mathematical)) => {
            return Err(MaterialError::RequiresBound(site));
        }
        Shape::Scalar(ScalarLaw::Fraction(domain)) => {
            for interval in [domain.numerator(), domain.denominator()] {
                let span = NativeIntegerInterval::try_from(interval)
                    .map_err(|_| MaterialError::UnsupportedSite(site))?;
                integer_words(span.lower(), span.upper(), &mut lane)?;
            }
        }
        Shape::Scalar(ScalarLaw::Quantity(QuantityDomain::Carrier(quantity))) => {
            match quantity.carrier() {
                QuantityCarrier::Integer { domain, .. } => {
                    let span = NativeIntegerInterval::try_from(domain)
                        .map_err(|_| MaterialError::UnsupportedSite(site))?;
                    integer_words(span.lower(), span.upper(), &mut lane)?;
                }
                QuantityCarrier::Rational(domain) => {
                    for interval in [domain.numerator(), domain.denominator()] {
                        let span = NativeIntegerInterval::try_from(interval)
                            .map_err(|_| MaterialError::UnsupportedSite(site))?;
                        integer_words(span.lower(), span.upper(), &mut lane)?;
                    }
                }
                QuantityCarrier::Decimal(domain) => {
                    let (minimum, maximum) =
                        decimal_machine_span(domain).ok_or(MaterialError::UnsupportedSite(site))?;
                    integer_words(minimum, maximum, &mut lane)?;
                }
            }
        }
        Shape::Scalar(ScalarLaw::Quantity(
            QuantityDomain::Unit(_) | QuantityDomain::Bounded(_),
        )) => {
            return Err(MaterialError::RequiresBound(site));
        }
        Shape::Scalar(ScalarLaw::Ieee(float)) => {
            let maximum = match float.width() {
                filament_exact::IeeeWidth::Binary32 => u64::from(u32::MAX),
                filament_exact::IeeeWidth::Binary64 => u64::MAX,
            };
            lane(Domain::Unsigned {
                minimum: 0,
                maximum,
            })?;
        }
        Shape::Scalar(ScalarLaw::Unicode(_)) => {
            lane(Domain::Unicode)?;
        }
        Shape::Scalar(ScalarLaw::Octet) => {
            lane(Domain::Unsigned {
                minimum: 0,
                maximum: 255,
            })?;
        }
        Shape::Scalar(ScalarLaw::Uuid) => {
            for _ in 0..2 {
                lane(Domain::Unsigned {
                    minimum: 0,
                    maximum: u64::MAX,
                })?;
            }
        }
        Shape::Scalar(ScalarLaw::Timestamp) => {
            integer_words(i128::MIN, i128::MAX, &mut lane)?;
        }
        Shape::Ref(_) | Shape::Population { .. } | Shape::Scalar(ScalarLaw::ClockReference) => {
            return Err(MaterialError::UnsupportedSite(site));
        }
        Shape::Scalar(ScalarLaw::Decimal(_) | ScalarLaw::JsonAtom) => {
            return Err(MaterialError::UnsupportedSite(site));
        }
    }
    Ok(())
}

fn tag_domain(count: usize) -> Domain {
    match count.checked_sub(1) {
        Some(maximum) => Domain::Unsigned {
            minimum: 0,
            maximum: maximum as u64,
        },
        None => Domain::Never,
    }
}

fn integer_words<'a>(
    minimum: i128,
    maximum: i128,
    lane: &mut impl FnMut(Domain) -> Result<usize, MaterialError<'a>>,
) -> Result<(), MaterialError<'a>> {
    if let (Ok(minimum), Ok(maximum)) = (i64::try_from(minimum), i64::try_from(maximum)) {
        lane(Domain::Signed { minimum, maximum })?;
    } else {
        let low = lane(Domain::Unsigned {
            minimum: 0,
            maximum: u64::MAX,
        })?;
        lane(Domain::SignedHigh {
            low,
            minimum,
            maximum,
        })?;
    }
    Ok(())
}
