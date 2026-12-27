// SPDX-License-Identifier: AGPL-3.0-or-later
//! The finite checked value representation shared by proof renderers and playback.

use filament_exact::{
    Bounds, CardinalityBound, CollectionKind, CollectionType, DecimalType, EffectiveId, EnumShape,
    FloatType, Integer, IntegerInterval, LimitKind, MapType, MemberId, NodeKey, ObjectReference,
    PopulationId, QuantityCarrier, RationalDomain, Stop, StorageBudget, StorageLease, TextType,
    UnitId, Value, ValueType, VariantId,
};

mod codec;
pub use codec::Words;

/// A path within an original input, result, or state declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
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

/// A finite value of the admitted proof subject.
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
    /// A union or an Exact option.
    Sum {
        declaration: Option<&'a NodeKey>,
        option_payload: Option<&'a ValueType>,
        arms: Vec<Arm<'a>>,
    },
    /// A finite sequence, set, bag, ordered set, text, or population.
    Seq {
        elem: Box<Shape<'a>>,
        len: Extent,
        order: Order,
        kind: Sequence<'a>,
    },
    /// Distinct admitted keys paired with checked values.
    Map {
        key: Box<Shape<'a>>,
        value: Box<Shape<'a>>,
        len: Extent,
        declared: &'a MapType,
    },
    /// A live slot in the specifically admitted population.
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
    /// A quantity whose unit is fixed and whose carrier has a finite encoding.
    Quantity {
        unit: &'a UnitId,
        carrier: Box<Scalar<'a>>,
        declared: &'a ValueType,
    },
    /// A finite set of opaque identities, selected by rank.
    Identity(&'a [Value]),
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
    /// A strictly canonical JSON byte sequence.
    Json,
    /// The object slots of an admitted population.
    Population(&'a PopulationId),
}

/// A product member's admitted identity.
#[derive(Clone, Copy, Debug)]
pub enum Member<'a> {
    /// Structural member identity and original authored spelling.
    Field { key: &'a MemberId, name: &'a str },
    /// Numeric tuple position.
    Position(u32),
}

impl<'a> Member<'a> {
    fn part(self) -> Part<'a> {
        match self {
            Self::Field { name, .. } => Part::Field(name),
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
    pub shape: Shape<'a>,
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
    pub payload: Vec<Shape<'a>>,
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
    /// A record or tuple with its original positional membership.
    Product(&'a [MemberType<'a>]),
    /// A union with its original variants in rank order.
    Sum(&'a [ArmTypes<'a>]),
}

/// Checked supplemental facts that Exact's type handles do not carry inline.
/// Consumers get these from the original selected package and effective bounds.
pub trait Declarations<'a> {
    /// Look up a nominal product or union by its admitted declaration.
    fn composite(&self, declaration: &NodeKey) -> Option<Composite<'a>>;
    /// Concrete proper descendants the checked conformance authority allows here.
    fn conforming_products(&self, _path: &[Part<'_>], _base: &NodeKey) -> &'a [NodeKey] {
        &[]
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
    /// Find the original admitted finite opaque identity set.
    fn identities(&self, _path: &[Part<'_>]) -> Option<&'a [Value]> {
        None
    }

    /// The admitted finite carrier for a quantity with a semantic magnitude bound.
    fn quantity_carrier(&self, _path: &[Part<'_>]) -> Option<&'a QuantityCarrier> {
        None
    }
}

struct Intrinsic;

impl<'a> Declarations<'a> for Intrinsic {
    fn composite(&self, _: &NodeKey) -> Option<Composite<'a>> {
        None
    }
}

/// One shape whose retained storage belongs to the original proof owner.
#[derive(Debug)]
pub struct AdmittedShape<'a> {
    shape: Shape<'a>,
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
            path: Vec::new(),
            projected: 0,
        };
        let shape = derivation.shape(value_type)?;
        Ok(Self {
            shape,
            _storage: derivation.storage,
        })
    }

    /// Borrow the same derived representation for rendering, playback, and meaning.
    pub fn shape(&self) -> &Shape<'a> {
        &self.shape
    }
}

struct Derive<'a, 'b, D> {
    declarations: &'b D,
    bounds: &'b Bounds,
    account: &'b StorageBudget,
    storage: StorageLease,
    path: Vec<Part<'a>>,
    projected: u64,
}

impl<'a, D: Declarations<'a>> Derive<'a, '_, D> {
    fn shape(&mut self, value_type: &'a ValueType) -> Result<Shape<'a>, Refusal<'a>> {
        self.bounds.poll().map_err(Refusal::Stopped)?;
        self.projected = self
            .projected
            .checked_add(1)
            .ok_or_else(|| self.too_wide())?;
        self.bounds
            .check(LimitKind::ValueOccurrences, self.projected)
            .map_err(Refusal::Stopped)?;
        // Bound the recursion of both this walk and the retained representation.
        if self.path.len() >= 128 {
            return Err(self.too_wide());
        }
        self.charge(std::mem::size_of::<Shape<'a>>())?;
        let shape = match value_type {
            ValueType::Boolean => Shape::Bool,
            ValueType::Int(domain) => Shape::Scalar(Scalar::Integer(self.interval(domain)?)),
            ValueType::Integer => {
                let scalar = match self.declarations.integer(&self.path) {
                    Some(domain) => Scalar::Integer(self.interval(domain)?),
                    None => Scalar::Integer(IntegerDomain::Unbounded),
                };
                Shape::Scalar(scalar)
            }
            ValueType::Rational(domain) => Shape::Scalar(self.rational(domain)?),
            ValueType::Decimal(domain) => Shape::Scalar(self.decimal(domain)?),
            ValueType::Float(domain) => Shape::Scalar(Scalar::Float(*domain)),
            ValueType::Quantity(unit) => {
                let carrier = self
                    .declarations
                    .quantity_carrier(&self.path)
                    .ok_or_else(|| self.unbounded())?;
                Shape::Scalar(self.quantity(unit, carrier, value_type)?)
            }
            ValueType::CarriedQuantity(quantity) => {
                Shape::Scalar(self.quantity(quantity.unit(), quantity.carrier(), value_type)?)
            }
            ValueType::BoundedQuantity(quantity) => {
                let carrier = self
                    .declarations
                    .quantity_carrier(&self.path)
                    .ok_or_else(|| self.unbounded())?;
                Shape::Scalar(self.quantity(quantity.unit(), carrier, value_type)?)
            }
            ValueType::Uuid => Shape::Scalar(Scalar::Uuid),
            ValueType::Timestamp => Shape::Scalar(Scalar::Timestamp),
            ValueType::ClockReference => {
                let values = self
                    .declarations
                    .identities(&self.path)
                    .ok_or_else(|| self.unbounded())?;
                u32::try_from(values.len()).map_err(|_| self.too_wide())?;
                Shape::Scalar(Scalar::Identity(values))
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
            ValueType::JsonObject => self.text_sequence(self.extent(None), Sequence::Json, 255)?,
            ValueType::Enum(shape) => {
                u32::try_from(shape.variants().count()).map_err(|_| self.too_wide())?;
                Shape::Tag(shape)
            }
            ValueType::Option(option) => {
                self.charge(2 * std::mem::size_of::<Arm<'a>>())?;
                let payload = self.child(Part::Arm(1), option.payload())?;
                Shape::Sum {
                    declaration: None,
                    option_payload: Some(option.payload()),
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
                elem: Box::new(self.child(Part::Element, collection.element())?),
                len: self.extent(collection.bound()),
                order: collection.kind().into(),
                kind: Sequence::Collection(collection),
            },
            ValueType::Map(map) => Shape::Map {
                key: Box::new(self.child(Part::Key, map.key())?),
                value: Box::new(self.child(Part::Value, map.values())?),
                len: self.extent(map.bound()),
                declared: map,
            },
            ValueType::Reference(object) => {
                let (population, capacity, slots) = self
                    .declarations
                    .reference(&self.path, object)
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
                    .population(&self.path)
                    .ok_or_else(|| self.unbounded())?;
                let maximum = declared.map_or(capacity, |bound| bound.min(capacity));
                Shape::Seq {
                    elem: Box::new(self.child(Part::Element, member)?),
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
            .composite(declaration)
            .ok_or_else(|| self.unsupported("missing-composite-declaration"))?;
        match composite {
            Composite::Product(members) => {
                let fields = self.product_fields(members)?;
                let descendants = self
                    .declarations
                    .conforming_products(&self.path, declaration);
                u32::try_from(descendants.len()).map_err(|_| self.too_wide())?;
                let mut conforming = Vec::new();
                for child in descendants {
                    self.bounds.poll().map_err(Refusal::Stopped)?;
                    self.charge(std::mem::size_of::<Product<'a>>())?;
                    if child == declaration
                        || conforming
                            .iter()
                            .any(|p: &Product<'_>| p.declaration == child)
                    {
                        return Err(self.unsupported("duplicate-product-declaration"));
                    }
                    let Some(Composite::Product(members)) = self.declarations.composite(child)
                    else {
                        return Err(self.unsupported("missing-subtype-declaration"));
                    };
                    self.path.push(Part::Subtype(child));
                    let fields = self.product_fields(members)?;
                    self.path.pop();
                    conforming.push(Product {
                        declaration: child,
                        fields,
                    });
                }
                Ok(Shape::Product {
                    declaration,
                    fields,
                    conforming,
                })
            }
            Composite::Sum(variants) => {
                let mut arms = Vec::new();
                for (rank, variant) in variants.iter().enumerate() {
                    let rank = u32::try_from(rank).map_err(|_| self.too_wide())?;
                    self.charge(std::mem::size_of::<Arm<'a>>())?;
                    self.path.push(Part::Arm(rank));
                    let mut payload = Vec::new();
                    for (position, value_type) in variant.payload.iter().enumerate() {
                        let position = u32::try_from(position).map_err(|_| self.too_wide())?;
                        payload.push(self.child(Part::Position(position), value_type)?);
                    }
                    self.path.pop();
                    arms.push(Arm {
                        variant: Some(variant.variant),
                        payload,
                    });
                }
                Ok(Shape::Sum {
                    declaration: Some(declaration),
                    option_payload: None,
                    arms,
                })
            }
        }
    }

    fn product_fields(
        &mut self,
        members: &'a [MemberType<'a>],
    ) -> Result<Vec<Field<'a>>, Refusal<'a>> {
        let mut fields = Vec::new();
        for member in members {
            self.charge(std::mem::size_of::<Field<'a>>())?;
            let shape = self.child(member.member.part(), member.value_type)?;
            fields.push(Field {
                member: member.member,
                presence: member.presence,
                shape,
            });
        }
        Ok(fields)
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
        carrier: &'a QuantityCarrier,
        declared: &'a ValueType,
    ) -> Result<Scalar<'a>, Refusal<'a>> {
        let carrier = match carrier {
            QuantityCarrier::Decimal(domain) => self.decimal(domain)?,
            QuantityCarrier::Integer { domain, .. } => Scalar::Integer(self.interval(domain)?),
            QuantityCarrier::Rational(domain) => self.rational(domain)?,
        };
        self.charge(std::mem::size_of::<Scalar<'a>>())?;
        Ok(Scalar::Quantity {
            unit,
            carrier: Box::new(carrier),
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

    fn child(
        &mut self,
        part: Part<'a>,
        value_type: &'a ValueType,
    ) -> Result<Shape<'a>, Refusal<'a>> {
        self.path.push(part);
        let result = self.shape(value_type);
        self.path.pop();
        result
    }

    fn extent(&self, declared: Option<CardinalityBound>) -> Extent {
        declared
            .or_else(|| self.declarations.extent(&self.path))
            .map_or(Extent::Unbounded, Extent::Bounded)
    }

    fn text_sequence(
        &mut self,
        len: Extent,
        kind: Sequence<'a>,
        maximum: i128,
    ) -> Result<Shape<'a>, Refusal<'a>> {
        self.charge(std::mem::size_of::<Shape<'a>>())?;
        let elem = Box::new(Shape::Scalar(Scalar::Integer(IntegerDomain::Inline(
            Interval {
                lower: 0,
                upper: maximum,
            },
        ))));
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
            path: self.path.clone(),
        }
    }

    fn too_wide(&self) -> Refusal<'a> {
        Refusal::TooWide {
            path: self.path.clone(),
        }
    }

    fn unsupported(&self, kind: &'static str) -> Refusal<'a> {
        Refusal::Unsupported {
            path: self.path.clone(),
            kind,
        }
    }
}

impl<'a> Shape<'a> {
    /// Visit the original scalar and structural sites in encoding order.
    /// Collection children are visited once as layout templates. A renderer
    /// uses the associated extent and emits the applicable repeated sites.
    pub fn visit(
        &self,
        bounds: &Bounds,
        visitor: &mut impl FnMut(&[Part<'a>], &Self) -> Result<(), Refusal<'a>>,
    ) -> Result<(), Refusal<'a>> {
        self.visit_at(bounds, visitor, &mut Vec::new())
    }

    fn visit_at(
        &self,
        bounds: &Bounds,
        visitor: &mut impl FnMut(&[Part<'a>], &Self) -> Result<(), Refusal<'a>>,
        path: &mut Vec<Part<'a>>,
    ) -> Result<(), Refusal<'a>> {
        bounds.poll().map_err(Refusal::Stopped)?;
        visitor(path, self)?;
        match self {
            Self::Bool | Self::Scalar(_) | Self::Tag(_) | Self::Ref { .. } => {}
            Self::Product {
                fields, conforming, ..
            } => {
                for field in fields {
                    field
                        .shape
                        .visit_child(bounds, visitor, path, field.member.part())?;
                }
                for product in conforming {
                    path.push(Part::Subtype(product.declaration));
                    for field in &product.fields {
                        field
                            .shape
                            .visit_child(bounds, visitor, path, field.member.part())?;
                    }
                    path.pop();
                }
            }
            Self::Sum { arms, .. } => {
                for (tag, arm) in arms.iter().enumerate() {
                    for (position, shape) in arm.payload.iter().enumerate() {
                        // Arm and position are distinct so the same leaf order
                        // cannot authenticate a value from another variant.
                        shape.visit_under_arm(bounds, visitor, path, tag, position)?;
                    }
                }
            }
            Self::Seq { elem, .. } => elem.visit_child(bounds, visitor, path, Part::Element)?,
            Self::Map { key, value, .. } => {
                key.visit_child(bounds, visitor, path, Part::Key)?;
                value.visit_child(bounds, visitor, path, Part::Value)?;
            }
        }
        Ok(())
    }

    fn visit_child(
        &self,
        bounds: &Bounds,
        visitor: &mut impl FnMut(&[Part<'a>], &Self) -> Result<(), Refusal<'a>>,
        path: &mut Vec<Part<'a>>,
        part: Part<'a>,
    ) -> Result<(), Refusal<'a>> {
        path.push(part);
        let result = self.visit_at(bounds, visitor, path);
        path.pop();
        result
    }

    fn visit_under_arm(
        &self,
        bounds: &Bounds,
        visitor: &mut impl FnMut(&[Part<'a>], &Self) -> Result<(), Refusal<'a>>,
        path: &mut Vec<Part<'a>>,
        tag: usize,
        position: usize,
    ) -> Result<(), Refusal<'a>> {
        let segment =
            |index| u32::try_from(index).map_err(|_| Refusal::TooWide { path: path.clone() });
        let (tag, position) = (segment(tag)?, segment(position)?);
        path.push(Part::Arm(tag));
        path.push(Part::Position(position));
        let result = self.visit_at(bounds, visitor, path);
        path.pop();
        path.pop();
        result
    }

    /// Check that every symbolic collection or scalar has a finite machine bound.
    /// An unbounded Shape remains available to a prover with mathematical domains.
    pub fn admit_finite(&self, bounds: &Bounds) -> Result<(), Refusal<'a>> {
        self.visit(bounds, &mut |path, shape| match shape {
            Self::Scalar(Scalar::Integer(IntegerDomain::Unbounded))
            | Self::Seq {
                len: Extent::Unbounded,
                ..
            }
            | Self::Map {
                len: Extent::Unbounded,
                ..
            } => Err(Refusal::RequiresBound {
                path: path.to_vec(),
            }),
            Self::Bool
            | Self::Scalar(_)
            | Self::Tag(_)
            | Self::Product { .. }
            | Self::Sum { .. }
            | Self::Seq { .. }
            | Self::Map { .. }
            | Self::Ref { .. } => Ok(()),
        })
    }
}

#[cfg(test)]
mod tests;
