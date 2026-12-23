//! Agreement support: direct owning kernel/FSV execution and generated
//! oracles.
//!
//! Adapted from the Contract Runtime agreement harness.
//! A vector body is written once. [`agree2!`] evaluates the direct call with
//! owning kernel/FSV APIs in scope and evaluates the generated
//! oracle with the runtime in scope. Both are run under equivalent bounds and
//! storage owners, and their semantic outcomes must be identical.
//!
//! This crate checks generated==direct owner execution only and claims no agreement with the FSL
//! value authority (FR-014-AC-47); that comparison for the quantity vectors is
//! owned by filament-integration IR-842.
//! FSL arch-lint T12-A confines this crate to `fsl_replay`'s public API.
//! The admitted source supplies nominal metadata; comparisons still execute
//! value-level operators directly, without replaying a FSL value witness.
//!
//! Named unit and enum fixtures come from the public FSL admitted facade.
//! Malformed graph controls separately use the public low-level FSV node boundary;
//! those arbitrary node labels make no claim to compiler provenance.

// Each helper is used by some vectors on one side only.
#![allow(dead_code, unused_imports)]

use std::collections::BTreeMap;

/// Direct runtime and generated oracle agree under equivalent request owners.
macro_rules! agree2 {
    (
        limits: $limits:expr,
        setup: { $($setup:tt)* },
        direct: |$b:ident, $s:ident| $direct:expr,
        generated: |$gb:ident, $gs:ident| $generated:expr $(,)?
    ) => {{
        #[allow(unused_imports)]
        use self::support::rt_side::*;
        $($setup)*
        let limits = $limits;
        let runtime = with_owners(limits, |$b, $s| $direct);
        let generated = with_owners(limits, |$gb, $gs| $generated);
        assert_eq!(generated, runtime, "generated oracle disagrees with direct runtime");
    }};
}

/// Helpers whose source is identical on both sides; only the types differ.
macro_rules! shared_helpers {
    () => {
        pub const UNLIMITED: ValueLimits = ValueLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
        };

        /// The eight semantic value-size bounds in `ValueLimits` field order.
        pub fn limits(v: [u64; 8]) -> ValueLimits {
            ValueLimits {
                integer_bits: v[0],
                decimal_digits: v[1],
                scale_expansion: v[2],
                text_input_bytes: v[3],
                text_scalars: v[4],
                normalized_scalars: v[5],
                unit_edges: v[6],
                value_occurrences: v[7],
            }
        }

        /// TC-187 integer, decimal, scale, unit-edge and value-occurrence bounds.
        pub fn unit_tuple(v: [u64; 5]) -> ValueLimits {
            limits([v[0], v[1], v[2], 0, 0, 0, v[3], v[4]])
        }

        /// TC-193 integer-size and value-count bounds.
        pub fn ieee_limits(i: u64, o: u64) -> ValueLimits {
            limits([i, 0, 0, 0, 0, 0, 0, o])
        }

        pub fn int(value: i128) -> Integer {
            Integer::from(value)
        }

        /// The `[-1000, 1000]` integer domain the corpus IR bounds integers to.
        pub fn wide() -> IntegerDomain {
            with_owners(UNLIMITED, |bounds, storage| {
                IntegerDomain::Bounded(
                    IntegerInterval::construct(int(-1000), int(1000), bounds, storage).unwrap(),
                )
            })
        }

        /// The corpus rational range: numerators `[-1000, 1000]`, denominators `[1, 1000]`.
        pub fn wide_rational() -> RationalDomain {
            with_owners(UNLIMITED, |bounds, storage| {
                RationalDomain::construct(
                    IntegerInterval::construct(int(-1000), int(1000), bounds, storage).unwrap(),
                    IntegerInterval::construct(int(1), int(1000), bounds, storage).unwrap(),
                    bounds,
                    storage,
                )
                .unwrap()
            })
        }

        pub fn big(spelling: &str) -> Integer {
            Integer::from(spelling.parse::<i128>().unwrap())
        }

        pub fn dec(coefficient: i64, scale: u32) -> Decimal {
            with_owners(UNLIMITED, |bounds, storage| {
                Decimal::from_coefficient(Integer::from(coefficient), scale, bounds, storage)
                    .unwrap()
            })
        }

        pub fn ratio(numerator: i64, denominator: i64) -> Rational {
            with_owners(UNLIMITED, |bounds, storage| {
                Rational::from_parts(
                    &Integer::from(numerator),
                    &Integer::from(denominator),
                    bounds,
                    storage,
                )
                .unwrap()
            })
        }

        pub fn decimal_type(
            lower: i64,
            upper: i64,
            min: u64,
            max: u64,
            mode: RoundingMode,
        ) -> DecimalType {
            with_owners(UNLIMITED, |bounds, storage| {
                DecimalType::from_bounds(
                    Integer::from(lower),
                    Integer::from(upper),
                    min,
                    max,
                    mode,
                    bounds,
                    storage,
                )
                .unwrap()
                .unwrap()
            })
        }

        pub fn text_type(min: u64, max: u64, profile: TextProfile) -> TextType {
            TextType::new(min, max, profile).unwrap()
        }

        pub fn payload(text: &str) -> StorageBox<TextPayload> {
            with_owners(UNLIMITED, |bounds, storage| {
                TextPayload::construct(text, None, bounds, storage).unwrap()
            })
        }

        pub fn text(text: &str, profile: TextProfile) -> Text {
            let bounds = Bounds::new(UNLIMITED, Cancel::new());
            let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
            admit_text(
                &payload(text),
                &text_type(0, 64, profile),
                &bounds,
                &storage,
            )
            .completed()
            .unwrap()
        }

        /// Evaluate one vector with explicit request owners.
        pub fn with_owners<T>(
            limits: ValueLimits,
            run: impl FnOnce(&Bounds, &StorageBudget) -> T,
        ) -> T {
            let bounds = Bounds::new(limits, Cancel::new());
            let storage = StorageBudget::new(StorageClass::Workspace, u64::MAX);
            run(&bounds, &storage)
        }

        pub fn f32v(bits: u32) -> IeeeValue {
            IeeeValue::binary32(bits)
        }

        pub fn f64v(bits: u64) -> IeeeValue {
            IeeeValue::binary64(bits)
        }

        /// A pattern of `IeeeWidth::ALL[width]`.
        pub fn ieee(width: usize, bits: u64) -> IeeeValue {
            match IeeeWidth::ALL[width] {
                IeeeWidth::Binary32 => IeeeValue::binary32(u32::try_from(bits).unwrap()),
                IeeeWidth::Binary64 => IeeeValue::binary64(bits),
            }
        }

        impl Fixture {
            pub fn key(&self, name: &str) -> NodeKey {
                self.keys[name].clone()
            }

            pub fn unit(&self, name: &str) -> IdentifiedUnit {
                with_owners(UNLIMITED, |bounds, storage| {
                    self.named_units[name]
                        .checked_copy(bounds, storage)
                        .unwrap()
                })
            }

            pub fn resolve<'a>(&'a self, quantity: &'a Quantity) -> UnitQuantity<'a> {
                self.units
                    .resolve(quantity)
                    .expect("fixture quantity has its owner unit")
            }

            pub fn q(&self, value: Rational, name: &str) -> Quantity {
                Quantity::new(value, self.unit(name).id())
            }

            pub fn qi(&self, value: i64, name: &str) -> Quantity {
                self.q(ratio(value, 1), name)
            }
        }

        pub fn fixture() -> Fixture {
            named_fixture(&super::GraphSpec::tc187())
        }
    };
}

// ---- side-neutral graph and enum descriptions -----------------------------

/// A dimension node: `terms` empty for a base dimension.
#[derive(Clone, Copy, Debug)]
pub struct DimSpec {
    pub name: &'static str,
    pub owner: &'static str,
    pub declaration: &'static str,
    pub terms: &'static [(&'static str, i64)],
}

/// A unit node.
#[derive(Clone, Copy, Debug)]
pub struct UnitSpec {
    pub name: &'static str,
    pub dimension: &'static str,
    pub target: Option<&'static str>,
    pub scale: (i64, i64),
    pub offset: (i64, i64),
}

/// A closed node set.
#[derive(Clone, Debug)]
pub struct GraphSpec {
    pub dimensions: Vec<DimSpec>,
    pub units: Vec<UnitSpec>,
}

const fn base(name: &'static str, declaration: &'static str) -> DimSpec {
    DimSpec {
        name,
        owner: "example-model",
        declaration,
        terms: &[],
    }
}

pub const fn unit(
    name: &'static str,
    dimension: &'static str,
    target: Option<&'static str>,
    scale: (i64, i64),
    offset: (i64, i64),
) -> UnitSpec {
    UnitSpec {
        name,
        dimension,
        target,
        scale,
        offset,
    }
}

pub const fn root(name: &'static str, dimension: &'static str) -> UnitSpec {
    unit(name, dimension, None, (1, 1), (0, 1))
}

impl GraphSpec {
    /// The FSpec TC-187 unit fixture.
    pub fn tc187() -> Self {
        Self {
            dimensions: vec![
                base("L", "Length"),
                base("T", "Time"),
                base("Theta", "Temperature"),
                base("M", "Mass"),
                // Same declaration name and shape as `L`, different owner: a different node key.
                DimSpec {
                    name: "L_foreign",
                    owner: "other-model",
                    declaration: "Length",
                    terms: &[],
                },
            ],
            units: vec![
                root("m", "L"),
                root("m_foreign", "L_foreign"),
                root("s", "T"),
                root("K", "Theta"),
                unit("cm", "L", Some("m"), (1, 100), (0, 1)),
                unit("in", "L", Some("m"), (127, 5000), (0, 1)),
                unit("degC", "Theta", Some("K"), (1, 1), (5463, 20)),
                unit("degF", "Theta", Some("K"), (5, 9), (45967, 180)),
                root("kg", "M"),
                unit("u1", "Theta", Some("K"), (1, 1), (10, 1)),
                unit("u2", "Theta", Some("u1"), (1, 1), (-10, 1)),
                unit("u3", "Theta", Some("degC"), (1, 1), (0, 1)),
                unit("rev", "L", Some("m"), (-1, 1), (0, 1)),
                unit("m_alias", "L", Some("m"), (1, 1), (0, 1)),
            ],
        }
    }

    /// TC-187 conversion dimensions, kept separate from the arithmetic fixture.
    pub fn conversions() -> Self {
        let mut spec = Self::tc187();
        for (name, terms) in [
            ("Area", &[("L", 2)][..]),
            ("Torque", &[("L", 2), ("M", 1), ("T", -2)][..]),
            ("Energy", &[("L", 2), ("M", 1), ("T", -2)][..]),
        ] {
            spec.dimensions.push(DimSpec {
                name,
                owner: "example-model",
                declaration: name,
                terms,
            });
        }
        spec.units.extend([
            root("m2", "Area"),
            unit("cm2", "Area", Some("m2"), (1, 10000), (0, 1)),
            root("N_m", "Torque"),
            root("J", "Energy"),
        ]);
        spec
    }
}

// ---- the runtime side --------------------------------------------------------

pub mod rt_side {
    use std::collections::BTreeMap;

    pub use filament_contract_runtime::scalar::{
        ShortCircuitConnective, evaluate_boolean_short_circuit,
    };
    pub use filament_exact::*;
    pub use filament_semantic_value::quantity::{
        Conversion, ConvertedValue, IdentifiedUnit, QuantityOperation, QuantityRefusal,
        QuantityTarget, QuantityUnit, UnitQuantity, UnitScope, UnitTable, compare_quantity,
        convert_quantity, evaluate_quantity_unit,
    };
    pub use filament_semantic_value::unit::{
        CompoundUnit, DimensionNode, NominalDeclaration, Unit, UnitGraph, UnitNode,
    };

    pub use filament_semantic_value::enumeration::{EnumDeclaration, EnumValue, compare_enum};
    pub use filament_semantic_value::semantic_node::{InvalidSemanticGraph, SemanticGraphCause};

    /// `evaluate_integer_arithmetic`'s bound is `Option<&IntegerInterval>`, the same two states
    /// `IntegerDomain` already carried before the runtime dropped the wrapper
    /// (`Mathematical` -> `None`, `Bounded(interval)` -> `Some(&interval)`).
    pub fn as_bound(domain: &IntegerDomain) -> Option<&IntegerInterval> {
        match domain {
            IntegerDomain::Mathematical => None,
            IntegerDomain::Bounded(interval) => Some(interval),
        }
    }

    shared_helpers!();

    pub struct Fixture {
        pub units: UnitTable,
        keys: BTreeMap<&'static str, NodeKey>,
        named_units: BTreeMap<&'static str, IdentifiedUnit>,
    }

    pub struct LowLevelFixture {
        pub graph: UnitGraph,
    }

    impl Clone for Fixture {
        fn clone(&self) -> Self {
            with_owners(UNLIMITED, |bounds, storage| Self {
                units: self.units.checked_copy(bounds, storage).unwrap(),
                keys: self.keys.clone(),
                named_units: self
                    .named_units
                    .iter()
                    .map(|(name, unit)| ((*name), unit.checked_copy(bounds, storage).unwrap()))
                    .collect(),
            })
        }
    }

    fn compile_source(
        source: &str,
        owner: &str,
        path: &str,
    ) -> fsl_replay::EmittedUnit<fsl_replay::AdmittedContext> {
        with_owners(UNLIMITED, |bounds, storage| {
            let exec = fsl_foundation::exec::Exec::route_root(
                bounds,
                fsl_foundation::exec::StorageOwner::new(
                    storage.clone(),
                    "test.scalar_agreement.compile",
                ),
            );
            fsl_replay::compile_admitted(
                fsl_replay::CompileRequest::new(
                    fsl_replay::CompileUnit {
                        source: fsl_replay::SourceIdentity::new("agent-ix", owner),
                        package_name: owner.to_owned(),
                        path,
                        bytes: source.as_bytes(),
                    },
                    &fsl_replay::ModelPackageInput::new(),
                    &fsl_replay::DependencyInput::default(),
                    fsl_replay::StageLimits::default(),
                    fsl_replay::ReplayLimits::default(),
                ),
                &exec,
            )
            .unwrap_or_else(|error| panic!("admitted scalar fixture failed: {error:?}\n{source}"))
        })
    }

    /// Compile each original owner independently, then retain every returned unit
    /// and the complete owner tables. The foreign Length keeps its distinct owner.
    pub fn named_fixture(spec: &super::GraphSpec) -> Fixture {
        use std::fmt::Write;
        let mut units = UnitTable::default();
        let mut keys = BTreeMap::new();
        let mut named_units = BTreeMap::new();
        // `in` is a language keyword. The source declares `inch`; vector labels
        // and their exact 127/5000 scale remain unchanged.
        let source_unit = |name| if name == "in" { "inch" } else { name };
        for owner in ["example-model", "other-model"] {
            let dimensions = spec
                .dimensions
                .iter()
                .filter(|d| d.owner == owner)
                .collect::<Vec<_>>();
            let mut source = String::from(
                "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n",
            );
            for d in &dimensions {
                if d.terms.is_empty() {
                    writeln!(source, "dimension {};", d.declaration).unwrap();
                } else {
                    let terms = d
                        .terms
                        .iter()
                        .map(|(name, exponent)| {
                            let name = spec
                                .dimensions
                                .iter()
                                .find(|d| d.name == *name)
                                .unwrap()
                                .declaration;
                            format!("{name} ^ {exponent}")
                        })
                        .collect::<Vec<_>>()
                        .join(" * ");
                    writeln!(source, "dimension {} = {terms};", d.declaration).unwrap();
                }
            }
            let owned = spec
                .units
                .iter()
                .filter(|u| dimensions.iter().any(|d| d.name == u.dimension))
                .collect::<Vec<_>>();
            for u in &owned {
                let dimension = dimensions
                    .iter()
                    .find(|d| d.name == u.dimension)
                    .unwrap()
                    .declaration;
                write!(
                    source,
                    "unit {} : {dimension} = rational({}, {})",
                    source_unit(u.name),
                    u.scale.0,
                    u.scale.1
                )
                .unwrap();
                if let Some(target) = u.target {
                    write!(source, " * {}", source_unit(target)).unwrap();
                }
                if u.offset.0 != 0 {
                    write!(source, " + rational({}, {})", u.offset.0, u.offset.1).unwrap();
                }
                source.push_str(";\n");
            }
            source.push_str("function fixture using v(): Boolean pure { true }\n");
            let compiled = compile_source(&source, owner, "fixture.native");
            let context = compiled.context();
            for d in &dimensions {
                let admitted = context
                    .dimensions()
                    .find(|a| a.qualified_name().last().unwrap().as_str() == d.declaration)
                    .expect("owner dimension");
                keys.insert(d.name, admitted.node().clone());
            }
            for u in owned {
                let admitted = context
                    .units()
                    .find(|a| a.qualified_name().last().unwrap().as_str() == source_unit(u.name))
                    .expect("owner unit");
                let identified = with_owners(UNLIMITED, |bounds, storage| {
                    let unit = admitted
                        .quantity_unit()
                        .checked_copy(bounds, storage)
                        .unwrap();
                    IdentifiedUnit::new(
                        unit,
                        filament_semantic_value::semantic_node::IDENTITY_LIMITS,
                        bounds,
                        storage,
                    )
                    .unwrap()
                    .unwrap()
                });
                assert_eq!(identified.id(), admitted.id());
                keys.insert(u.name, admitted.node().clone());
                named_units.insert(u.name, identified);
            }
            let copied = with_owners(UNLIMITED, |bounds, storage| {
                context.unit_table().checked_copy(bounds, storage).unwrap()
            });
            units.append(copied);
        }
        Fixture {
            units,
            keys,
            named_units,
        }
    }

    fn rational((numerator, denominator): (i64, i64)) -> Rational {
        ratio(numerator, denominator)
    }

    /// Low-level malformed-topology controls only: labels are arbitrary test bytes.
    pub fn admit_graph(spec: &super::GraphSpec) -> Result<LowLevelFixture, InvalidSemanticGraph> {
        let labels = spec
            .dimensions
            .iter()
            .map(|d| d.name)
            .chain(spec.units.iter().map(|u| u.name))
            .map(|name| {
                (
                    name,
                    NodeKey::new(
                        "agreement-fixture",
                        vec![PathSegment::Text(name.to_owned())],
                        0,
                    )
                    .unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let key = |name: &str| labels[name].clone();
        let dimensions = spec
            .dimensions
            .iter()
            .map(|d| {
                let mut terms = d
                    .terms
                    .iter()
                    .map(|(name, exponent)| (key(name), Integer::from(*exponent)))
                    .collect::<Vec<_>>();
                terms.sort_by(|(left, _), (right, _)| left.cmp(right));
                let node = DimensionNode::checked(terms, NominalDeclaration::default())
                    .map_err(|cause| InvalidSemanticGraph { cause })?;
                Ok((key(d.name), node))
            })
            .collect::<Result<BTreeMap<_, _>, InvalidSemanticGraph>>()?;
        let units = spec
            .units
            .iter()
            .map(|u| {
                let node = UnitNode::checked(
                    key(u.dimension),
                    u.target.map(key),
                    rational(u.scale),
                    rational(u.offset),
                    NominalDeclaration::default(),
                )
                .map_err(|cause| InvalidSemanticGraph { cause })?;
                Ok((key(u.name), node))
            })
            .collect::<Result<BTreeMap<_, _>, InvalidSemanticGraph>>()?;
        let graph = with_owners(UNLIMITED, |bounds, storage| {
            UnitGraph::from_checked_nodes(&dimensions, &units, bounds, storage)
        })?;
        Ok(LowLevelFixture { graph })
    }

    /// A genuine compiler-admitted enum, retaining its member identities.
    pub struct Enum {
        declaration: EnumDeclaration,
        cases: BTreeMap<String, NodeKey>,
    }

    pub fn enum_declaration(
        declaration: &str,
        ordered: bool,
        members: &[&str],
    ) -> Result<Enum, InvalidSemanticGraph> {
        let source = format!(
            "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n{}enum {declaration} {{ {} }}\n",
            if ordered { "ordered " } else { "" },
            members.join(", ")
        );
        let compiled = compile_source(&source, "example-model", "enum.native");
        let admitted = compiled.context().enums().next().expect("owner enum");
        with_owners(UNLIMITED, |bounds, storage| {
            let declaration = EnumDeclaration::new(
                admitted.key().clone(),
                admitted.is_ordered(),
                admitted
                    .cases()
                    .iter()
                    .map(|case| case.case().as_str().to_owned())
                    .collect(),
                bounds,
                storage,
            )
            .unwrap()
            .map_err(|error| error)?;
            let cases = admitted
                .cases()
                .iter()
                .map(|case| (case.case().as_str().to_owned(), case.key().clone()))
                .collect();
            Ok(Enum { declaration, cases })
        })
    }

    impl Enum {
        pub fn value(&self, case: &str) -> Result<EnumValue, InvalidSemanticGraph> {
            with_owners(UNLIMITED, |bounds, storage| {
                self.declaration
                    .member(case, self.cases[case].clone(), bounds, storage)
                    .unwrap()
            })
        }
    }
}
