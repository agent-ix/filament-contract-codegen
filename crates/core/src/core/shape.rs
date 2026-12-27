// SPDX-License-Identifier: AGPL-3.0-or-later
//! Checked value domains shared by proof renderers and playback.

use std::sync::Arc;

use filament_exact::{
    Bounds, CardinalityBound, ClockPlaceReference, CollectionKind, CollectionType, DecimalType,
    EffectiveId, EnumShape, FloatType, Integer, IntegerInterval, LimitKind, MapType, MemberId,
    NodeKey, ObjectReference, PopulationId, QuantityCarrier, RationalDomain, Stop, StorageBudget,
    StorageLease, TextType, UnitId, Value, ValueType, VariantId,
};
use filament_semantic_value::declaration::{CompositeDeclaration, CompositeShape, TypeEnvironment};
use ix_trace_rs::implements;

mod codec;
mod comparison;
mod traversal;
pub use codec::Words;
use traversal::{enter, one, root, two, Action, Edge, WorkStack};

/// A path within an original input, result, or state declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Part<'a> {
    /// A declared record field.
    Field(&'a str),
    /// A declared tuple position.
    Position(u32),
    /// Payload of an option or a declared union arm.
    Arm(u32),
    /// The original concrete declaration at a polymorphic record site.
    Subtype(&'a NodeKey),
    /// The element type of a repeated value.
    Element,
    /// The key type of a map.
    Key,
    /// The value type of a map.
    Value,
}

/// A child site in the originating admitted shape.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Site(usize);

/// The precise reason a proof cannot represent a checked value.
#[derive(Debug)]
pub enum Refusal<'a> {
    /// An effective finite bound was not admitted at this path.
    RequiresBound { path: Vec<Part<'a>> },
    /// The admitted domain does not fit the representation.
    TooWide { path: Vec<Part<'a>> },
    /// The implementation binding cannot construct or view this value.
    NoRustBinding { path: Vec<Part<'a>> },
    /// The named shape or operation has no supported encoding at this path.
    Unsupported {
        path: Vec<Part<'a>>,
        kind: &'static str,
    },
    /// The original execution owner stopped the projection or encoding.
    Stopped(Stop),
}

/// An admitted proof subject's checked value domain.
#[derive(Debug)]
pub enum Shape<'a> {
    /// The two Boolean values.
    Bool,
    /// A bounded machine word or fixed group of words.
    Scalar(Scalar<'a>),
    /// A nominal enum tag in admitted declaration order.
    Tag(&'a EnumShape),
    /// A record, tuple, or structured state.
    Product {
        declaration: &'a NodeKey,
        fields: Vec<Field<'a>>,
        conforming: Vec<Product<'a>>,
    },
    /// A union, an Exact option, or the alternatives of a JSON value.
    Sum { kind: Sum<'a>, arms: Vec<Arm<'a>> },
    /// A finite sequence, set, bag, ordered set, text, or population.
    Seq {
        elem: Site,
        len: Extent,
        order: Order,
        kind: Sequence<'a>,
    },
    /// Distinct admitted keys paired with checked values.
    Map {
        key: Site,
        value: Site,
        len: Extent,
        declared: Option<&'a MapType>,
    },
    /// A full object identity in the specifically admitted population.
    Ref {
        population: &'a PopulationId,
        capacity: u32,
        slots: &'a [ObjectReference],
    },
}

/// The value law and physical bounds of a scalar.
#[derive(Debug)]
pub enum Scalar<'a> {
    /// Mathematical integers with their original domain and playback layout.
    Integer(IntegerDomain<'a>),
    /// A signed POSIX nanosecond count.
    Timestamp,
    /// The opaque 16-octet UUID identity.
    Uuid,
    /// Reduced numerator and positive denominator.
    Rational {
        numerator: IntegerDomain<'a>,
        denominator: IntegerDomain<'a>,
    },
    /// A coefficient and admitted scale range using the declared rounding.
    Decimal {
        coefficient: IntegerDomain<'a>,
        domain: &'a DecimalType,
    },
    /// The IEEE width and rounding, retaining the IEEE comparison laws.
    Float(FloatType),
    /// A finite binary64 JSON number in Exact's canonical numeric domain.
    JsonNumber,
    /// A quantity with a fixed unit and an independently admitted carrier, when present.
    Quantity {
        unit: &'a UnitId,
        carrier: Option<Box<Scalar<'a>>>,
        declared: &'a ValueType,
    },
    /// The native model owner's admitted clock places, in original rank order.
    ClockReference(Arc<Vec<ClockPlaceReference>>),
}

/// The mathematical domain of an integer leaf and its concrete word layout.
#[derive(Clone, Copy, Debug)]
pub enum IntegerDomain<'a> {
    /// A bounded value represented directly by one signed word.
    Inline(Interval),
    /// An original finite domain whose values may require multiple words.
    Exact {
        lower: &'a Integer,
        upper: &'a Integer,
    },
    /// A mathematical integer without a selected finite domain.
    Unbounded,
}

impl IntegerDomain<'_> {
    /// Check the whole domain against a signed Rust integer of the resolved width.
    pub fn fits_signed_rust(self, width: u32) -> bool {
        let Self::Inline(range) = self else {
            return false;
        };
        if range.lower > range.upper || !(1..=128).contains(&width) {
            return false;
        }
        if width == 128 {
            return true;
        }
        let limit = 1_i128 << (width - 1);
        -limit <= range.lower && range.upper < limit
    }
}

/// An inclusive signed machine interval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interval {
    /// Lower endpoint.
    pub lower: i128,
    /// Upper endpoint.
    pub upper: i128,
}

/// The admitted extent of a sequence or map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Extent {
    /// An original declared or independently admitted finite interval.
    Bounded(CardinalityBound),
    /// A mathematical extent without a finite machine representation.
    Unbounded,
}

/// Order and multiplicity of a collection's encoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Order {
    /// Preserve order and duplicates.
    Sequence,
    /// Ignore order and require distinct members.
    Set,
    /// Ignore order and preserve duplicate multiplicities.
    Bag,
    /// Preserve order and require distinct members.
    OrderedSet,
}

impl From<CollectionKind> for Order {
    fn from(kind: CollectionKind) -> Self {
        match kind {
            CollectionKind::Sequence => Self::Sequence,
            CollectionKind::Set => Self::Set,
            CollectionKind::Bag => Self::Bag,
            CollectionKind::OrderedSet => Self::OrderedSet,
        }
    }
}

/// Semantic interpretation of a sequence's retained element representation.
#[derive(Debug)]
pub enum Sequence<'a> {
    /// An Exact collection.
    Collection(&'a CollectionType),
    /// Normalized text under its declared profile.
    Text(TextType),
    /// Unnormalized Unicode scalar sequence.
    String,
    /// Uninterpreted bytes.
    Bytes,
    /// Ordered elements under the original JSON value's recursive domain.
    JsonArray,
    /// The object slots of an admitted population.
    Population(&'a PopulationId),
}

/// A product member's admitted identity.
#[derive(Clone, Copy, Debug)]
pub enum Member<'a> {
    /// Structural member identity and original authored spelling.
    Field { key: &'a MemberId, name: &'a str },
    /// A checked FSL record field identified within its exact declaration.
    DeclaredField {
        declaration: &'a NodeKey,
        name: &'a str,
    },
    /// Numeric tuple position.
    Position(u32),
}

impl<'a> Member<'a> {
    fn part(self) -> Part<'a> {
        match self {
            Self::Field { name, .. } | Self::DeclaredField { name, .. } => Part::Field(name),
            Self::Position(position) => Part::Position(position),
        }
    }
}

/// Which states the declaration permits at a field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    /// A concrete value is required.
    Required,
    /// The value may be absent.
    Optional,
    /// The value may be explicitly null.
    Nullable,
    /// The value may be absent or explicitly null.
    OptionalNullable,
}

/// An admitted product member and its encoding.
#[derive(Debug)]
pub struct Field<'a> {
    /// The original member identity and path.
    pub member: Member<'a>,
    /// Presence requirements independent of the value shape.
    pub presence: Presence,
    /// The member's recursive encoding.
    pub shape: Site,
}

/// A concrete declaration's own product layout at a wider record site.
#[derive(Debug)]
pub struct Product<'a> {
    /// Original concrete declaration identity.
    pub declaration: &'a NodeKey,
    /// The complete fields of the concrete declaration in checked order.
    pub fields: Vec<Field<'a>>,
}

/// An admitted sum arm and its ordered payload.
#[derive(Debug)]
pub struct Arm<'a> {
    /// The nominal variant, absent for Exact option arms.
    pub variant: Option<&'a VariantId>,
    /// The original payload positions.
    pub payload: Vec<Site>,
}

/// The original meaning of a sum's tag and payload.
#[derive(Debug)]
pub enum Sum<'a> {
    /// An option retains the original payload type even when absent.
    Option(&'a ValueType),
    /// A nominal union retains its original declaration identity.
    Union(&'a NodeKey),
    /// JSON alternatives share one recursive shape and a bound on canonical transport.
    Json(Extent),
}

/// Semantic JSON alternatives in the shared playback order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum JsonArm {
    /// JSON null.
    Null,
    /// JSON Boolean false.
    False,
    /// JSON Boolean true.
    True,
    /// An Exact canonical JSON number.
    Number,
    /// A sequence of Unicode scalar values.
    String,
    /// An ordered sequence of JSON values.
    Array,
    /// A map from Unicode strings to JSON values.
    Object,
}

impl JsonArm {
    /// Every alternative in the order used by the common words.
    pub const ALL: [Self; 7] = [
        Self::Null,
        Self::False,
        Self::True,
        Self::Number,
        Self::String,
        Self::Array,
        Self::Object,
    ];

    /// Tag of this alternative in the common words.
    pub const fn rank(self) -> usize {
        self as usize
    }
}

/// A declaration-owned child input to shape derivation.
pub struct MemberType<'a> {
    /// Original member identity.
    pub member: Member<'a>,
    /// Original presence requirement.
    pub presence: Presence,
    /// Original checked type, before machine representation.
    pub value_type: &'a ValueType,
}

/// A declaration-owned union case.
pub struct ArmTypes<'a> {
    /// Original variant in declaration order.
    pub variant: &'a VariantId,
    /// The original checked payload types.
    pub payload: &'a [ValueType],
}

/// The exact declared form of a nominal composite.
pub enum Composite<'a> {
    /// The original record, tuple or union stored in the FSL type environment.
    Checked(&'a CompositeDeclaration),
    /// A record or tuple with its original positional membership.
    Product(&'a [MemberType<'a>]),
    /// A union with its original variants in rank order.
    Sum(&'a [ArmTypes<'a>]),
}

/// Checked supplemental facts that Exact's type handles do not carry inline.
/// Consumers get these from the original selected package and effective bounds.
pub trait Declarations<'a> {
    /// Look up a nominal product or union by its admitted declaration.
    fn composite(&self, declaration: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>>;
    /// Concrete proper descendants the checked conformance authority allows here.
    fn conforming_products(
        &self,
        _base: &NodeKey,
        _visit: &mut dyn FnMut(&'a NodeKey) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        Ok(())
    }
    /// Look up the population and its capacity for this exact reference use.
    fn reference(
        &self,
        _path: &[Part<'_>],
        _object: &EffectiveId,
    ) -> Option<(&'a PopulationId, u64, &'a [ObjectReference])> {
        None
    }
    /// Look up the population, member type and capacity admitted for this position.
    fn population(&self, _path: &[Part<'_>]) -> Option<(&'a PopulationId, &'a ValueType, u64)> {
        None
    }
    /// Find an explicit finite extent for this unbounded input position.
    fn extent(&self, _path: &[Part<'_>]) -> Option<CardinalityBound> {
        None
    }
    /// Find an explicit checked finite integer domain for this unbounded position.
    fn integer(&self, _path: &[Part<'_>]) -> Option<&'a IntegerInterval> {
        None
    }
    /// Share the original clock-place domain without filtering by liveness.
    fn clock_references(&self, _path: &[Part<'_>]) -> Option<Arc<Vec<ClockPlaceReference>>> {
        None
    }

    /// The admitted finite carrier for a quantity with a semantic magnitude bound.
    fn quantity_carrier(&self, _path: &[Part<'_>]) -> Option<&'a QuantityCarrier> {
        None
    }
}

/// Borrow the original FSL type environment for all nominal shape lookup and conformance.
pub struct CheckedDeclarations<'a, 'b> {
    types: &'a TypeEnvironment,
    bounds: &'b Bounds,
    storage: &'b StorageBudget,
    clocks: Option<Arc<Vec<ClockPlaceReference>>>,
}

impl<'a, 'b> CheckedDeclarations<'a, 'b> {
    /// Use the caller's charged read of the existing type environment.
    pub fn new(types: &'a TypeEnvironment, bounds: &'b Bounds, storage: &'b StorageBudget) -> Self {
        Self {
            types,
            bounds,
            storage,
            clocks: None,
        }
    }

    /// Retain the native model owner's already admitted clock candidates.
    pub fn with_clock_references(mut self, candidates: Arc<Vec<ClockPlaceReference>>) -> Self {
        self.clocks = Some(candidates);
        self
    }
}

impl<'a> Declarations<'a> for CheckedDeclarations<'a, '_> {
    fn composite(&self, declaration: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
        self.types
            .composite(declaration, self.bounds, self.storage)
            .map(|found| found.map(Composite::Checked))
            .map_err(Refusal::Stopped)
    }

    fn conforming_products(
        &self,
        base: &NodeKey,
        visit: &mut dyn FnMut(&'a NodeKey) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        for declaration in self.types.composites() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            let key = declaration.key_ref();
            if key != base
                && self
                    .types
                    .composite_conforms(key, base, self.bounds, self.storage)
                    .map_err(Refusal::Stopped)?
            {
                visit(key)?;
            }
        }
        Ok(())
    }

    fn clock_references(&self, _: &[Part<'_>]) -> Option<Arc<Vec<ClockPlaceReference>>> {
        self.clocks.as_ref().map(Arc::clone)
    }
}

struct Intrinsic;

impl<'a> Declarations<'a> for Intrinsic {
    fn composite(&self, _: &NodeKey) -> Result<Option<Composite<'a>>, Refusal<'a>> {
        Ok(None)
    }
}

/// One shape whose retained storage belongs to the original proof owner.
#[derive(Debug)]
pub struct AdmittedShape<'a> {
    nodes: WorkStack<Shape<'a>>,
    _storage: StorageLease,
}

impl<'a> AdmittedShape<'a> {
    /// Derive a shape whose checked type already carries its entire structure.
    /// A declaration-bearing type needs the original supplemental rows.
    pub fn derive_intrinsic(
        value_type: &'a ValueType,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, Refusal<'a>> {
        Self::derive(value_type, &Intrinsic, bounds, storage)
    }

    /// Derive once from the original type and declaration authority.
    #[implements("FR-022-AC-46")]
    pub fn derive(
        value_type: &'a ValueType,
        declarations: &impl Declarations<'a>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, Refusal<'a>> {
        let mut derivation = Derive {
            declarations,
            bounds,
            account: storage,
            storage: storage.reserve(0).map_err(Refusal::Stopped)?,
            nodes: WorkStack::new(storage).map_err(Refusal::Stopped)?,
            pending: WorkStack::new(storage).map_err(Refusal::Stopped)?,
            path: WorkStack::new(storage).map_err(Refusal::Stopped)?,
            nominal_ancestors: WorkStack::new(storage).map_err(Refusal::Stopped)?,
            ancestor_marks: WorkStack::new(storage).map_err(Refusal::Stopped)?,
        };
        derivation.child(root(), value_type)?;
        derivation.project()?;
        Ok(Self {
            nodes: derivation.nodes,
            _storage: derivation.storage,
        })
    }

    /// Borrow the same derived representation for rendering, playback, and meaning.
    pub fn shape(&self) -> &Shape<'a> {
        self.node(Site(0))
    }

    /// Read a child edge issued by this admitted shape.
    pub fn at(&self, site: Site) -> Option<&Shape<'a>> {
        self.nodes.as_slice().get(site.0)
    }

    fn node(&self, site: Site) -> &Shape<'a> {
        &self.nodes.as_slice()[site.0]
    }
}

struct Derive<'a, 'b, D> {
    declarations: &'b D,
    bounds: &'b Bounds,
    account: &'b StorageBudget,
    storage: StorageLease,
    nodes: WorkStack<Shape<'a>>,
    pending: WorkStack<Action<'a, &'a ValueType>>,
    path: WorkStack<Part<'a>>,
    nominal_ancestors: WorkStack<(&'a NodeKey, Site)>,
    ancestor_marks: WorkStack<usize>,
}

impl<'a, D: Declarations<'a>> Derive<'a, '_, D> {
    fn project(&mut self) -> Result<(), Refusal<'a>> {
        while let Some(action) = self.pending.pop() {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            match action {
                Action::Enter { site, item, edge } => {
                    let length = enter(&mut self.path, edge)?;
                    self.ancestor_marks
                        .push(self.nominal_ancestors.len())
                        .map_err(Refusal::Stopped)?;
                    if let ValueType::Composite(declaration) = item {
                        self.nominal_ancestors
                            .push((declaration, site))
                            .map_err(Refusal::Stopped)?;
                    }
                    self.pending
                        .push(Action::Leave(length))
                        .map_err(Refusal::Stopped)?;
                    let start = self.pending.len();
                    let shape = self.shape(site, item)?;
                    self.pending.as_mut_slice()[start..].reverse();
                    self.nodes.as_mut_slice()[site.0] = shape;
                }
                Action::Leave(length) => {
                    self.path.truncate(length);
                    let mark = self
                        .ancestor_marks
                        .pop()
                        .ok_or_else(|| self.unsupported("shape-traversal"))?;
                    self.nominal_ancestors.truncate(mark);
                }
            }
        }
        Ok(())
    }

    fn add_node(&mut self, shape: Shape<'a>) -> Result<Site, Refusal<'a>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        let site = self.nodes.len();
        let count = filament_exact::length_amount(site)
            .checked_add(1)
            .ok_or_else(|| self.too_wide())?;
        self.bounds
            .check(LimitKind::ValueOccurrences, count)
            .map_err(Refusal::Stopped)?;
        self.nodes.push(shape).map_err(Refusal::Stopped)?;
        Ok(Site(site))
    }

    fn shape(&mut self, site: Site, value_type: &'a ValueType) -> Result<Shape<'a>, Refusal<'a>> {
        let shape = match value_type {
            ValueType::Boolean => Shape::Bool,
            ValueType::Int(domain) => Shape::Scalar(Scalar::Integer(self.interval(domain)?)),
            ValueType::Integer => {
                let scalar = match self.declarations.integer(self.path.as_slice()) {
                    Some(domain) => Scalar::Integer(self.interval(domain)?),
                    None => Scalar::Integer(IntegerDomain::Unbounded),
                };
                Shape::Scalar(scalar)
            }
            ValueType::Rational(domain) => Shape::Scalar(self.rational(domain)?),
            ValueType::Decimal(domain) => Shape::Scalar(self.decimal(domain)?),
            ValueType::Float(domain) => Shape::Scalar(Scalar::Float(*domain)),
            ValueType::Quantity(unit) => {
                let carrier = self.declarations.quantity_carrier(self.path.as_slice());
                Shape::Scalar(self.quantity(unit, carrier, value_type)?)
            }
            ValueType::CarriedQuantity(quantity) => Shape::Scalar(self.quantity(
                quantity.unit(),
                Some(quantity.carrier()),
                value_type,
            )?),
            ValueType::BoundedQuantity(quantity) => {
                let carrier = self.declarations.quantity_carrier(self.path.as_slice());
                Shape::Scalar(self.quantity(quantity.unit(), carrier, value_type)?)
            }
            ValueType::Uuid => Shape::Scalar(Scalar::Uuid),
            ValueType::Timestamp => Shape::Scalar(Scalar::Timestamp),
            ValueType::ClockReference => {
                let values = self
                    .declarations
                    .clock_references(self.path.as_slice())
                    .ok_or_else(|| self.unbounded())?;
                u32::try_from(values.len()).map_err(|_| self.too_wide())?;
                Shape::Scalar(Scalar::ClockReference(values))
            }
            ValueType::Text(domain) => self.text_sequence(
                Extent::Bounded(
                    CardinalityBound::new(domain.min(), domain.max())
                        .map_err(|_| self.too_wide())?,
                ),
                Sequence::Text(*domain),
                if domain.profile() == filament_exact::TextProfile::BinaryUtf8 {
                    255
                } else {
                    0x10ffff
                },
            )?,
            ValueType::String => {
                self.text_sequence(self.extent(None), Sequence::String, 0x10ffff)?
            }
            ValueType::Bytes => self.text_sequence(self.extent(None), Sequence::Bytes, 255)?,
            ValueType::JsonObject => self.json(site)?,
            ValueType::Enum(shape) => {
                u32::try_from(shape.variants().count()).map_err(|_| self.too_wide())?;
                Shape::Tag(shape)
            }
            ValueType::Option(option) => {
                self.charge(2 * std::mem::size_of::<Arm<'a>>())?;
                let payload = self.child(two(Part::Arm(1), Part::Position(0)), option.payload())?;
                Shape::Sum {
                    kind: Sum::Option(option.payload()),
                    arms: vec![
                        Arm {
                            variant: None,
                            payload: Vec::new(),
                        },
                        Arm {
                            variant: None,
                            payload: vec![payload],
                        },
                    ],
                }
            }
            ValueType::Composite(declaration) => self.composite(declaration)?,
            ValueType::Collection(collection) => Shape::Seq {
                elem: self.child(one(Part::Element), collection.element())?,
                len: self.extent(collection.bound()),
                order: collection.kind().into(),
                kind: Sequence::Collection(collection),
            },
            ValueType::Map(map) => Shape::Map {
                key: self.child(one(Part::Key), map.key())?,
                value: self.child(one(Part::Value), map.values())?,
                len: self.extent(map.bound()),
                declared: Some(map),
            },
            ValueType::Reference(object) => {
                let (population, capacity, slots) = self
                    .declarations
                    .reference(self.path.as_slice(), object)
                    .ok_or_else(|| self.unbounded())?;
                if u64::try_from(slots.len()).map_err(|_| self.too_wide())? > capacity {
                    return Err(self.too_wide());
                }
                Shape::Ref {
                    population,
                    capacity: u32::try_from(capacity).map_err(|_| self.too_wide())?,
                    slots,
                }
            }
            ValueType::Population(declared) => {
                let (population, member, capacity) = self
                    .declarations
                    .population(self.path.as_slice())
                    .ok_or_else(|| self.unbounded())?;
                let maximum = declared.map_or(capacity, |bound| bound.min(capacity));
                Shape::Seq {
                    elem: self.child(one(Part::Element), member)?,
                    len: self.extent(Some(CardinalityBound::at_most(maximum))),
                    order: Order::Sequence,
                    kind: Sequence::Population(population),
                }
            }
        };
        Ok(shape)
    }

    fn composite(&mut self, declaration: &'a NodeKey) -> Result<Shape<'a>, Refusal<'a>> {
        let composite = self
            .declarations
            .composite(declaration)?
            .ok_or_else(|| self.unsupported("missing-composite-declaration"))?;
        match composite {
            Composite::Sum(variants) => self.composite_sum(
                declaration,
                variants.iter().map(|arm| (Some(arm.variant), arm.payload)),
            ),
            Composite::Checked(checked) => match checked.shape() {
                CompositeShape::Union(variants) => {
                    let declaration = variants
                        .first()
                        .and_then(|arm| arm.member())
                        .map_or(checked.key_ref(), |member| member.declaration());
                    self.composite_sum(
                        declaration,
                        variants.iter().map(|arm| {
                            (arm.member().map(|member| member.variant()), arm.positions())
                        }),
                    )
                }
                CompositeShape::Record(_) | CompositeShape::Tuple(_) => {
                    self.composite_product(checked.key_ref(), composite)
                }
            },
            Composite::Product(_) => self.composite_product(declaration, composite),
        }
    }

    fn composite_product(
        &mut self,
        declaration: &'a NodeKey,
        composite: Composite<'a>,
    ) -> Result<Shape<'a>, Refusal<'a>> {
        let fields = self.product_fields(composite, None)?;
        let mut conforming = Vec::new();
        let declarations = self.declarations;
        declarations.conforming_products(declaration, &mut |child| {
            self.bounds.poll().map_err(Refusal::Stopped)?;
            self.charge(std::mem::size_of::<Product<'a>>())?;
            u32::try_from(conforming.len() + 1).map_err(|_| self.too_wide())?;
            if child == declaration
                || conforming
                    .iter()
                    .any(|p: &Product<'_>| p.declaration == child)
            {
                return Err(self.unsupported("duplicate-product-declaration"));
            }
            let definition = declarations
                .composite(child)?
                .ok_or_else(|| self.unsupported("missing-subtype-declaration"))?;
            let fields = self.product_fields(definition, Some(Part::Subtype(child)))?;
            conforming.push(Product {
                declaration: child,
                fields,
            });
            Ok(())
        })?;
        Ok(Shape::Product {
            declaration,
            fields,
            conforming,
        })
    }

    fn composite_sum(
        &mut self,
        declaration: &'a NodeKey,
        variants: impl Iterator<Item = (Option<&'a VariantId>, &'a [ValueType])>,
    ) -> Result<Shape<'a>, Refusal<'a>> {
        let mut arms = Vec::new();
        for (rank, (variant, types)) in variants.enumerate() {
            let variant = variant.ok_or_else(|| self.unsupported("missing-variant-identity"))?;
            let rank = u32::try_from(rank).map_err(|_| self.too_wide())?;
            self.charge(std::mem::size_of::<Arm<'a>>())?;
            let mut payload = Vec::new();
            for (position, value_type) in types.iter().enumerate() {
                let position = u32::try_from(position).map_err(|_| self.too_wide())?;
                payload
                    .push(self.child(two(Part::Arm(rank), Part::Position(position)), value_type)?);
            }
            arms.push(Arm {
                variant: Some(variant),
                payload,
            });
        }
        Ok(Shape::Sum {
            kind: Sum::Union(declaration),
            arms,
        })
    }

    fn product_fields(
        &mut self,
        composite: Composite<'a>,
        outer: Option<Part<'a>>,
    ) -> Result<Vec<Field<'a>>, Refusal<'a>> {
        let mut fields = Vec::new();
        match composite {
            Composite::Product(members) => {
                for member in members {
                    fields.push(self.product_field(
                        member.member,
                        member.presence,
                        member.value_type,
                        outer,
                    )?);
                }
            }
            Composite::Checked(checked) => match checked.shape() {
                CompositeShape::Record(members) => {
                    for member in members {
                        let presence = match member.presence() {
                            filament_exact::Presence::Required => Presence::Required,
                            filament_exact::Presence::Optional => Presence::OptionalNullable,
                        };
                        let identity = Member::DeclaredField {
                            declaration: checked.key_ref(),
                            name: member.name(),
                        };
                        fields.push(self.product_field(
                            identity,
                            presence,
                            member.value_type(),
                            outer,
                        )?);
                    }
                }
                CompositeShape::Tuple(members) => {
                    for (position, member) in members.iter().enumerate() {
                        let position = u32::try_from(position).map_err(|_| self.too_wide())?;
                        fields.push(self.product_field(
                            Member::Position(position),
                            Presence::Required,
                            member,
                            outer,
                        )?);
                    }
                }
                CompositeShape::Union(_) => {
                    return Err(self.unsupported("expected-product-declaration"))
                }
            },
            Composite::Sum(_) => return Err(self.unsupported("expected-product-declaration")),
        }
        Ok(fields)
    }

    fn product_field(
        &mut self,
        member: Member<'a>,
        presence: Presence,
        value_type: &'a ValueType,
        outer: Option<Part<'a>>,
    ) -> Result<Field<'a>, Refusal<'a>> {
        self.charge(std::mem::size_of::<Field<'a>>())?;
        let shape = self.child([outer, Some(member.part())], value_type)?;
        Ok(Field {
            member,
            presence,
            shape,
        })
    }

    fn rational(&self, domain: &'a RationalDomain) -> Result<Scalar<'a>, Refusal<'a>> {
        Ok(Scalar::Rational {
            numerator: self.interval(domain.numerator())?,
            denominator: self.interval(domain.denominator())?,
        })
    }

    fn quantity(
        &mut self,
        unit: &'a UnitId,
        carrier: Option<&'a QuantityCarrier>,
        declared: &'a ValueType,
    ) -> Result<Scalar<'a>, Refusal<'a>> {
        let carrier = match carrier {
            Some(QuantityCarrier::Decimal(domain)) => Some(self.decimal(domain)?),
            Some(QuantityCarrier::Integer { domain, .. }) => {
                Some(Scalar::Integer(self.interval(domain)?))
            }
            Some(QuantityCarrier::Rational(domain)) => Some(self.rational(domain)?),
            None => None,
        };
        if carrier.is_some() {
            self.charge(std::mem::size_of::<Scalar<'a>>())?;
        }
        Ok(Scalar::Quantity {
            unit,
            carrier: carrier.map(Box::new),
            declared,
        })
    }

    fn decimal(&self, domain: &'a DecimalType) -> Result<Scalar<'a>, Refusal<'a>> {
        Ok(Scalar::Decimal {
            coefficient: self.endpoints(domain.lower(), domain.upper())?,
            domain,
        })
    }

    fn interval(&self, domain: &'a IntegerInterval) -> Result<IntegerDomain<'a>, Refusal<'a>> {
        self.endpoints(domain.lower(), domain.upper())
    }

    fn endpoints(
        &self,
        lower: &'a Integer,
        upper: &'a Integer,
    ) -> Result<IntegerDomain<'a>, Refusal<'a>> {
        let word = |value: &Integer| -> Result<Option<i128>, Refusal<'a>> {
            if value.magnitude_bits() > 128 {
                return Ok(None);
            }
            Ok(value
                .to_decimal_text(self.bounds, self.account)
                .map_err(Refusal::Stopped)?
                .as_str()
                .parse::<i128>()
                .ok())
        };
        Ok(match (word(lower)?, word(upper)?) {
            (Some(lower), Some(upper)) => IntegerDomain::Inline(Interval { lower, upper }),
            _ => IntegerDomain::Exact { lower, upper },
        })
    }

    fn child(&mut self, edge: Edge<'a>, value_type: &'a ValueType) -> Result<Site, Refusal<'a>> {
        if let ValueType::Composite(declaration) = value_type {
            for (ancestor, site) in self.nominal_ancestors.as_slice().iter().rev() {
                self.bounds.poll().map_err(Refusal::Stopped)?;
                if *ancestor == declaration {
                    return Ok(*site);
                }
            }
        }
        let site = self.add_node(Shape::Bool)?;
        self.pending
            .push(Action::Enter {
                site,
                item: value_type,
                edge,
            })
            .map_err(Refusal::Stopped)?;
        Ok(site)
    }

    fn extent(&self, declared: Option<CardinalityBound>) -> Extent {
        declared
            .or_else(|| self.declarations.extent(self.path.as_slice()))
            .map_or(Extent::Unbounded, Extent::Bounded)
    }

    fn json(&mut self, site: Site) -> Result<Shape<'a>, Refusal<'a>> {
        let len = self.extent(None);
        let child_len = match len {
            Extent::Bounded(bound) => Extent::Bounded(CardinalityBound::at_most(bound.maximum())),
            Extent::Unbounded => Extent::Unbounded,
        };
        let number = self.add_node(Shape::Scalar(Scalar::JsonNumber))?;
        let string = self.text_sequence(child_len, Sequence::String, 0x10ffff)?;
        let string = self.add_node(string)?;
        let array = self.add_node(Shape::Seq {
            elem: site,
            len: child_len,
            order: Order::Sequence,
            kind: Sequence::JsonArray,
        })?;
        let object = self.add_node(Shape::Map {
            key: string,
            value: site,
            len: child_len,
            declared: None,
        })?;
        self.charge(7 * std::mem::size_of::<Arm<'a>>() + 4 * std::mem::size_of::<Site>())?;
        Ok(Shape::Sum {
            kind: Sum::Json(len),
            arms: JsonArm::ALL
                .into_iter()
                .map(|kind| {
                    let site = match kind {
                        JsonArm::Null | JsonArm::False | JsonArm::True => None,
                        JsonArm::Number => Some(number),
                        JsonArm::String => Some(string),
                        JsonArm::Array => Some(array),
                        JsonArm::Object => Some(object),
                    };
                    Arm {
                        variant: None,
                        payload: site.into_iter().collect(),
                    }
                })
                .collect(),
        })
    }

    fn text_sequence(
        &mut self,
        len: Extent,
        kind: Sequence<'a>,
        maximum: i128,
    ) -> Result<Shape<'a>, Refusal<'a>> {
        let elem = self.add_node(Shape::Scalar(Scalar::Integer(IntegerDomain::Inline(
            Interval {
                lower: 0,
                upper: maximum,
            },
        ))))?;
        Ok(Shape::Seq {
            elem,
            len,
            order: Order::Sequence,
            kind,
        })
    }

    fn charge(&mut self, bytes: usize) -> Result<(), Refusal<'a>> {
        let bytes = u64::try_from(bytes).map_err(|_| self.too_wide())?;
        let next = self
            .storage
            .bytes()
            .checked_add(bytes)
            .ok_or_else(|| self.too_wide())?;
        self.storage.resize(next).map_err(Refusal::Stopped)
    }

    fn unbounded(&self) -> Refusal<'a> {
        Refusal::RequiresBound {
            path: self.path.as_slice().to_vec(),
        }
    }

    fn too_wide(&self) -> Refusal<'a> {
        Refusal::TooWide {
            path: self.path.as_slice().to_vec(),
        }
    }

    fn unsupported(&self, kind: &'static str) -> Refusal<'a> {
        Refusal::Unsupported {
            path: self.path.as_slice().to_vec(),
            kind,
        }
    }
}

impl<'a> AdmittedShape<'a> {
    /// Visit the original scalar and structural sites in encoding order.
    /// Collection children and recursive JSON values share layout templates.
    /// Recursive edges refer back to the already visited JSON template.
    #[implements("FR-022-AC-46")]
    pub fn visit(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
        visitor: &mut impl FnMut(&[Part<'a>], &Shape<'a>) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        self.walk(bounds, storage, visitor, &mut |_| Ok(()))
    }

    fn walk(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
        visitor: &mut impl FnMut(&[Part<'a>], &Shape<'a>) -> Result<(), Refusal<'a>>,
        cycle: &mut impl FnMut(&[Part<'a>]) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        let mut path = WorkStack::new(storage).map_err(Refusal::Stopped)?;
        let mut pending = WorkStack::new(storage).map_err(Refusal::Stopped)?;
        let mut ancestors = WorkStack::new(storage).map_err(Refusal::Stopped)?;
        pending
            .push(Action::Enter {
                site: Site(0),
                item: (),
                edge: root(),
            })
            .map_err(Refusal::Stopped)?;
        while let Some(action) = pending.pop() {
            bounds.poll().map_err(Refusal::Stopped)?;
            match action {
                Action::Enter { site, edge, .. } => {
                    let begin = enter(&mut path, edge)?;
                    if ancestors.as_slice().contains(&site) {
                        cycle(path.as_slice())?;
                        path.truncate(begin);
                        continue;
                    }
                    ancestors.push(site).map_err(Refusal::Stopped)?;
                    let shape = self.node(site);
                    visitor(path.as_slice(), shape)?;
                    pending
                        .push(Action::Leave(begin))
                        .map_err(Refusal::Stopped)?;
                    let start = pending.len();
                    shape.children(|site, edge| {
                        bounds.poll().map_err(Refusal::Stopped)?;
                        pending
                            .push(Action::Enter {
                                site,
                                item: (),
                                edge,
                            })
                            .map_err(Refusal::Stopped)
                    })?;
                    pending.as_mut_slice()[start..].reverse();
                }
                Action::Leave(begin) => {
                    path.truncate(begin);
                    let _previous = ancestors.pop();
                }
            }
        }
        Ok(())
    }

    /// Check that every symbolic collection or scalar has a finite machine bound.
    /// An unbounded Shape remains available to a prover with mathematical domains.
    pub fn admit_finite(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<(), Refusal<'a>> {
        self.walk(
            bounds,
            storage,
            &mut |path, shape| match shape {
                Shape::Scalar(Scalar::Integer(IntegerDomain::Unbounded))
                | Shape::Scalar(Scalar::Quantity { carrier: None, .. })
                | Shape::Seq {
                    len: Extent::Unbounded,
                    ..
                }
                | Shape::Map {
                    len: Extent::Unbounded,
                    ..
                }
                | Shape::Sum {
                    kind: Sum::Json(Extent::Unbounded),
                    ..
                } => Err(Refusal::RequiresBound {
                    path: path.to_vec(),
                }),
                Shape::Bool
                | Shape::Scalar(_)
                | Shape::Tag(_)
                | Shape::Product { .. }
                | Shape::Sum { .. }
                | Shape::Seq { .. }
                | Shape::Map { .. }
                | Shape::Ref { .. } => Ok(()),
            },
            &mut |path| {
                Err(Refusal::RequiresBound {
                    path: path.to_vec(),
                })
            },
        )
    }
}

impl<'a> Shape<'a> {
    fn children(
        &self,
        mut child: impl FnMut(Site, Edge<'a>) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        match self {
            Self::Bool | Self::Scalar(_) | Self::Tag(_) | Self::Ref { .. } => {}
            Self::Product {
                fields, conforming, ..
            } => {
                for field in fields {
                    child(field.shape, one(field.member.part()))?;
                }
                for product in conforming {
                    for field in &product.fields {
                        child(
                            field.shape,
                            two(Part::Subtype(product.declaration), field.member.part()),
                        )?;
                    }
                }
            }
            Self::Sum { arms, .. } => {
                for (rank, arm) in arms.iter().enumerate() {
                    for (position, site) in arm.payload.iter().enumerate() {
                        child(
                            *site,
                            two(Part::Arm(rank as u32), Part::Position(position as u32)),
                        )?;
                    }
                }
            }
            Self::Seq {
                kind: Sequence::JsonArray,
                ..
            } => {}
            Self::Seq { elem, .. } => child(*elem, one(Part::Element))?,
            Self::Map {
                key,
                value,
                declared,
                ..
            } => {
                child(*key, one(Part::Key))?;
                if declared.is_some() {
                    child(*value, one(Part::Value))?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
