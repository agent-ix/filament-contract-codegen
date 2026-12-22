// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Scalar descriptor derivation controls.

use super::super::lower::tests::{node_id, v2_node};
use super::super::lower::{catalogued_operation, check_operand, operation_confirmed, Shape};
use super::super::*;
use super::*;
use crate::oracle::checked_graph::fixture::Node as FixtureNode;
use filament_contract_model::{
    ApplicationOperator, CheckedApplicationOperation, CheckedApplicationOperationFixture,
    CheckedArtifactRef, CompleteContractNodeV2, OperationModeKind,
};
use filament_exact::{TextProfile, TextType};
use ix_trace_rs::trace;
use std::collections::BTreeMap;

type Graph<'a> = crate::oracle::checked_graph::CheckedGraph<'a, CheckedTerm>;

// -- Derivation (IR-294) ---------------------------------------------------------------

/// One descriptor per catalogued identity the forward map can name.
fn every_operation() -> Vec<ExactScalarOperation> {
    use ExactScalarOperation as Op;
    let decimal_members = vec![
        binding_member("coefficient_min", "0"),
        binding_member("coefficient_max", "9"),
        binding_member("scale_min", "0"),
        binding_member("scale_max", "0"),
        text_member("rounding", "nearest-even"),
    ];
    let decimal = super::read_decimal_range(&decimal_members).expect("checked decimal type");
    let text = TextType::new(0, 4, TextProfile::Nfc).expect("text");
    let mut all = Vec::new();
    for operator in [
        BooleanOperator::And,
        BooleanOperator::Or,
        BooleanOperator::Not,
        BooleanOperator::Implies,
    ] {
        all.push(Op::Boolean {
            operator,
            right_may_stop: false,
        });
    }
    for operands in [EqualityOperandKind::Boolean, EqualityOperandKind::Integer] {
        for operator in [EqualityOperator::Equal, EqualityOperator::NotEqual] {
            all.push(Op::Equality { operator, operands });
        }
    }
    for operator in [
        IntegerOperator::Add,
        IntegerOperator::Subtract,
        IntegerOperator::Multiply,
        IntegerOperator::Negate,
    ] {
        all.push(Op::IntegerArithmetic {
            operator,
            domain: IntegerDomain::Mathematical,
        });
    }
    for profile in DivisionProfile::ALL {
        all.push(Op::IntegerDivision {
            profile,
            domain: IntegerDomain::Mathematical,
        });
    }
    for profile in DivisionProfile::ALL {
        all.push(Op::IntegerRemainder {
            profile,
            domain: IntegerDomain::Mathematical,
        });
    }
    all.push(Op::IntegerModulo {
        domain: IntegerDomain::Mathematical,
    });
    for operator in [
        RationalOperator::Add,
        RationalOperator::Subtract,
        RationalOperator::Multiply,
        RationalOperator::Negate,
    ] {
        all.push(Op::RationalArithmetic {
            operator,
            domain: None,
        });
    }
    for operator in [RationalOperator::Divide, RationalOperator::IntegerDivide] {
        all.push(Op::RationalArithmetic {
            operator,
            domain: None,
        });
    }
    for operator in [
        OrderingOperator::Less,
        OrderingOperator::LessOrEqual,
        OrderingOperator::Greater,
        OrderingOperator::GreaterOrEqual,
    ] {
        for operands in [
            OrderingOperandKind::Integer,
            OrderingOperandKind::Rational,
            OrderingOperandKind::Decimal,
        ] {
            all.push(Op::Ordering { operator, operands });
        }
    }
    for operator in [
        DecimalOperator::Add,
        DecimalOperator::Subtract,
        DecimalOperator::Multiply,
        DecimalOperator::Negate,
        DecimalOperator::Divide,
        DecimalOperator::Round,
    ] {
        all.push(Op::DecimalArithmetic {
            operator,
            target: decimal
                .checked_copy(
                    &filament_exact::Bounds::new(
                        fsl_foundation::setting::default_value_limits(),
                        filament_exact::Cancel::new(),
                    ),
                    &filament_exact::StorageBudget::new(
                        filament_exact::StorageClass::Workspace,
                        1 << 20,
                    ),
                )
                .expect("bounded test descriptor copy"),
        });
    }
    for width in [IeeeWidth::Binary32, IeeeWidth::Binary64] {
        for operator in [
            IeeeArithmeticOperator::Add,
            IeeeArithmeticOperator::Subtract,
            IeeeArithmeticOperator::Multiply,
            IeeeArithmeticOperator::Divide,
            IeeeArithmeticOperator::SquareRoot,
            IeeeArithmeticOperator::FusedMultiplyAdd,
        ] {
            all.push(Op::IeeeArithmetic {
                operator,
                width,
                rounding: RoundingMode::NearestEven,
            });
        }
        for comparison in [
            IeeeComparison::NumericEqual,
            IeeeComparison::TotalOrder,
            IeeeComparison::BitIdentical,
        ] {
            all.push(Op::IeeeComparison { comparison, width });
        }
    }
    all.push(Op::IeeeWidthConversion {
        source: IeeeWidth::Binary64,
        target: IeeeWidth::Binary32,
        rounding: RoundingMode::NearestEven,
    });
    all.push(Op::IeeeWidthConversion {
        source: IeeeWidth::Binary32,
        target: IeeeWidth::Binary64,
        rounding: RoundingMode::NearestEven,
    });
    all.push(Op::TextAdmission { text_type: text });
    for operator in ComparisonOperator::ALL {
        all.push(Op::TextComparison { operator });
        all.push(Op::EnumComparison { operator });
        all.push(Op::QuantityComparison { operator });
    }
    all.push(Op::QuantityConversion);
    all.push(Op::CarriedQuantityConversion {
        unit: node_id('b'),
        carrier: filament_exact::QuantityCarrier::Decimal(decimal),
    });
    for operator in [
        QuantityOperator::Add,
        QuantityOperator::Subtract,
        QuantityOperator::Multiply,
        QuantityOperator::Divide,
        QuantityOperator::Power,
    ] {
        all.push(Op::QuantityArithmetic { operator });
    }
    all
}

fn binding_member(name: &str, value: &str) -> CheckedTerm {
    CheckedTerm::Binding {
        binder: None,
        name: name.into(),
        value: Box::new(CheckedTerm::Literal {
            type_id: node_id('1'),
            value_kind: filament_contract_model::LiteralKind::Integer,
            value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                value
            ))
            .expect("checked integer literal"),
        }),
    }
}

fn text_member(name: &str, value: &str) -> CheckedTerm {
    CheckedTerm::Binding {
        binder: None,
        name: name.into(),
        value: Box::new(CheckedTerm::Literal {
            type_id: node_id('1'),
            value_kind: filament_contract_model::LiteralKind::Text,
            value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                value
            ))
            .expect("checked text literal"),
        }),
    }
}

/// The number of `ExactScalarOperation` variants: [`expected_family`]'s match names each, and
/// adding one fails to compile there until it has an arm. `every_operation` must then carry a
/// descriptor of it, which the coverage assertion below checks.
const OPERATION_VARIANTS: usize = 19;

/// The family each descriptor belongs to, by an exhaustive match with no wildcard arm over
/// `ExactScalarOperation` and, where the operator selects the identity, over the operator.
/// `None` for the one descriptor with no catalogued identity (same-width IEEE conversion).
fn expected_family(operation: &ExactScalarOperation) -> Option<Family> {
    use ExactScalarOperation as Op;
    Some(match operation {
        Op::Boolean { operator, .. } => Family::Boolean(*operator),
        Op::Equality { operator, operands } => Family::Equality(*operator, *operands),
        Op::IntegerArithmetic { operator, .. } => Family::IntegerArithmetic(*operator),
        Op::IntegerDivision { .. } => Family::IntegerDivision,
        Op::IntegerRemainder { .. } => Family::IntegerRemainder,
        Op::IntegerModulo { .. } => Family::IntegerModulo,
        Op::RationalArithmetic { operator, .. } => match operator {
            RationalOperator::Divide | RationalOperator::IntegerDivide => Family::RationalDivision,
            RationalOperator::Add
            | RationalOperator::Subtract
            | RationalOperator::Multiply
            | RationalOperator::Negate => Family::RationalArithmetic(*operator),
        },
        Op::Ordering { operator, operands } => Family::Ordering(*operator, *operands),
        Op::DecimalArithmetic { operator, .. } => Family::DecimalArithmetic(*operator),
        Op::IeeeArithmetic {
            operator, width, ..
        } => Family::IeeeArithmetic(*operator, *width),
        Op::IeeeComparison { comparison, .. } => Family::IeeeComparison(*comparison),
        Op::IeeeWidthConversion { source, target, .. } => match (source, target) {
            (IeeeWidth::Binary64, IeeeWidth::Binary32) => Family::IeeeToFloat32,
            (IeeeWidth::Binary32, IeeeWidth::Binary64) => Family::IeeeToFloat64,
            _ => return None,
        },
        Op::TextAdmission { .. } => Family::NumericConvert,
        Op::TextComparison { operator } => Family::TextComparison(*operator),
        Op::EnumComparison { operator } => Family::EnumComparison(*operator),
        Op::QuantityConversion | Op::CarriedQuantityConversion { .. } => Family::QuantityConversion,
        Op::QuantityArithmetic { operator } => Family::QuantityArithmetic(*operator),
        Op::QuantityComparison { operator } => Family::QuantityComparison(*operator),
    })
}

/// The inverse identity match and the forward `catalogued_operation` are two exhaustive
/// matches over one vocabulary, kept aligned by this round trip: every descriptor's forward
/// identity inverts to the family that descriptor belongs to, no two families share an
/// identity, and `every_operation` covers every `ExactScalarOperation` variant. A catalogued
/// identity added to one map and not the other fails here.
#[trace("FR-014-AC-18", "FR-014-AC-19", "FR-014-AC-74", "TC-024")]
#[test]
fn tc_024_the_identity_inverse_matches_the_forward_catalogue_for_every_descriptor() {
    let operations = every_operation();
    let covered = operations
        .iter()
        .map(std::mem::discriminant)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        covered.len(),
        OPERATION_VARIANTS,
        "every variant has a descriptor"
    );
    let mut seen = BTreeMap::new();
    for operation in &operations {
        let family = expected_family(operation).expect("every descriptor here is catalogued");
        let identity = catalogued_operation(operation)
            .expect("every descriptor here is a known RT variant")
            .expect("every descriptor here has a catalogued identity")
            .identity;
        assert_eq!(
            family_of_identity(identity),
            Some(family),
            "{identity} inverts to the family of {operation:?}"
        );
        if let Some(previous) = seen.insert(identity, family) {
            assert_eq!(previous, family, "{identity} names two families");
        }
    }
}

fn zero_literal() -> CheckedTerm {
    CheckedTerm::Literal {
        type_id: node_id('1'),
        value_kind: LiteralKind::Integer,
        value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!("0"))
            .expect("checked json literal"),
    }
}

fn application_node(body: impl Into<Option<CheckedTerm>>) -> (CheckedNodeId, FixtureNode) {
    let node = v2_node('a', "expression", "binary", '1', body);
    (node.node_id.clone(), node)
}

fn fixture_application(fixture: CheckedApplicationOperationFixture) -> CheckedTerm {
    CheckedTerm::Application {
        temporal_profile: None,
        operator: ApplicationOperator::Binary,
        operation: CheckedApplicationOperation::from_test_fixture(fixture)
            .expect("valid typed operation fixture"),
        result_type: node_id('1'),
        arguments: Vec::new(),
    }
}

/// The lowered form of a hand-built node, as IR lowering would return it.
fn lowered_node(node: &FixtureNode) -> CompleteContractNodeV2 {
    CompleteContractNodeV2 {
        node: node.metadata.clone(),
        node_tag: CheckedNodeTag::Expression,
        source_map: vec![],
        semantic_type: node.semantic_type.clone(),
        dependencies: vec![],
        bounds: vec![],
        claims: vec![],
    }
}

fn derive_hand_built(
    body: impl Into<Option<CheckedTerm>>,
) -> Result<ExactScalarOperation, ExactScalarRefusal> {
    let (id, node) = application_node(body);
    let graph: Graph<'_> = [(&id, &node)].into_iter().collect();
    let record = CompleteLoweringRecordV2::Lowered {
        node: Box::new(lowered_node(&node)),
    };
    derive_operation(&graph, &id, &record)
}

fn no_claim(reason: ClaimDerivationRefusal) -> ExactScalarRefusal {
    ExactScalarRefusal::NoDerivableClaim { reason }
}

/// A node absent from the graph, and one whose record did not lower, keep the refusal
/// `generate_exact_scalar_oracles` gives them, before any identity is read.
#[trace("FR-014-AC-18", "FR-022-AC-8", "TC-024")]
#[test]
fn tc_024_derivation_checks_the_graph_and_the_lowering_before_the_identity() {
    let (id, node) = application_node(zero_literal());
    let graph: Graph<'_> = [(&id, &node)].into_iter().collect();
    let record = CompleteLoweringRecordV2::InvalidInput {
        node_id: id.clone(),
    };
    assert_eq!(
        derive_operation(&graph, &node_id('9'), &record),
        Err(ExactScalarRefusal::InvalidInput)
    );
    assert_eq!(
        derive_operation(&graph, &id, &record),
        Err(ExactScalarRefusal::InvalidInput),
        "an unlowered record is refused before the body is read"
    );
}

#[trace("FR-014-AC-48", "TC-024")]
#[test]
fn quantity_conversion_confirmation_requires_identity_and_exact_mode() {
    for identity in [QUANTITY_CONVERT_IDENTITY, "filament.op.quantity.add"] {
        for mode in ["exact", "nearest-even"] {
            let (_, node) =
                application_node(fixture_application(CheckedApplicationOperationFixture {
                    identity: Some(identity.into()),
                    mode: Some((OperationModeKind::Rounding, mode.into())),
                    ..Default::default()
                }));
            let graph: Graph<'_> = [(&node.node_id, &node)].into_iter().collect();
            assert_eq!(
                operation_confirmed(
                    &graph,
                    &lowered_node(&node),
                    &ExactScalarOperation::QuantityConversion
                )
                .unwrap(),
                identity == QUANTITY_CONVERT_IDENTITY && mode == "exact"
            );
        }
    }
}

/// Scalar targets cannot enter an admitted package; mode validation runs first at this seam.
#[trace("FR-014-AC-50", "TC-024")]
#[test]
fn quantity_conversion_rejects_scalar_targets_after_mode() {
    for form in ["decimal", "integer"] {
        let target = v2_node('b', "scalar_type", form, 'b', None);
        for mode in ["exact", "nearest-even", "toward-zero"] {
            let (id, node) =
                application_node(fixture_application(CheckedApplicationOperationFixture {
                    identity: Some(QUANTITY_CONVERT_IDENTITY.into()),
                    mode: Some((OperationModeKind::Rounding, mode.into())),
                    member_declaration: Some(target.node_id.clone()),
                    ..Default::default()
                }));
            let graph: Graph<'_> = [(&id, &node), (&target.node_id, &target)]
                .into_iter()
                .collect();
            let record = CompleteLoweringRecordV2::Lowered {
                node: Box::new(lowered_node(&node)),
            };
            let reason = if mode == "exact" {
                ClaimDerivationRefusal::OperandFormsNotDerivable {
                    operation_identity: QUANTITY_CONVERT_IDENTITY.to_owned(),
                }
            } else {
                ClaimDerivationRefusal::ModeNotDerivable {
                    operation_identity: QUANTITY_CONVERT_IDENTITY.to_owned(),
                }
            };
            assert_eq!(
                derive_operation(&graph, &id, &record),
                Err(no_claim(reason)),
                "{form}: {mode}"
            );
        }
    }
}

#[trace("FR-014-AC-61", "TC-024")]
#[test]
fn quantity_conversion_accepts_compound_target_after_exact_mode() {
    let target = v2_node('b', "scalar_type", "compound_unit", 'b', None);
    let (id, node) = application_node(fixture_application(CheckedApplicationOperationFixture {
        identity: Some(QUANTITY_CONVERT_IDENTITY.into()),
        mode: Some((OperationModeKind::Rounding, "exact".into())),
        member_declaration: Some(target.node_id.clone()),
        ..Default::default()
    }));
    let graph: Graph<'_> = [(&id, &node), (&target.node_id, &target)]
        .into_iter()
        .collect();
    let record = CompleteLoweringRecordV2::Lowered {
        node: Box::new(lowered_node(&node)),
    };
    assert_eq!(
        derive_operation(&graph, &id, &record),
        Ok(ExactScalarOperation::QuantityConversion)
    );
}

/// A node with no `operation.identity` (which admission forbids), a node that is not an
/// application, and one naming an identity outside the derivable set each get their own
/// typed refusal.
#[trace("FR-014-AC-18", "TC-024")]
#[test]
fn tc_024_derivation_refuses_a_missing_identity_a_non_application_and_a_foreign_identity() {
    assert_eq!(
        derive_hand_built(fixture_application(
            CheckedApplicationOperationFixture::default()
        )),
        Err(no_claim(ClaimDerivationRefusal::MissingOperationIdentity))
    );
    assert_eq!(
        derive_hand_built(zero_literal()),
        Err(no_claim(ClaimDerivationRefusal::NotApplication {
            node_tag: "expression".to_owned()
        }))
    );
    assert_eq!(
        derive_hand_built(fixture_application(CheckedApplicationOperationFixture {
            identity: Some("filament.op.rational.eq".into()),
            ..Default::default()
        })),
        Err(no_claim(ClaimDerivationRefusal::OperationNotDerivable {
            operation_identity: "filament.op.rational.eq".to_owned()
        }))
    );
}

/// `integer.div` names its profile only through `operation.laws`: none, or two different
/// profiles, select no profile; a foreign definition selects none either.
#[trace("FR-014-AC-18", "TC-024")]
#[test]
fn tc_024_derivation_reads_the_division_profile_from_the_laws_and_nowhere_else() {
    let laws = |identities: &[&str]| {
        fixture_application(CheckedApplicationOperationFixture {
            identity: Some("filament.op.integer.div".into()),
            law_definitions: identities
                .iter()
                .map(|identity| CheckedArtifactRef {
                    authority: "filament".into(),
                    identity: (*identity).into(),
                })
                .collect(),
            ..Default::default()
        })
    };
    let profile_of = |body: CheckedTerm| {
        let (id, node) = application_node(body);
        let graph: Graph<'_> = [(&id, &node)].into_iter().collect();
        let lowered = lowered_node(&node);
        Derivation {
            graph: &graph,
            node: &node,
            bounds: BoundView::complete(&lowered),
            identity: "filament.op.integer.div",
        }
        .division_profile()
    };
    let law_refusal = Err(no_claim(ClaimDerivationRefusal::LawNotDerivable {
        operation_identity: "filament.op.integer.div".to_owned(),
    }));
    assert_eq!(profile_of(laws(&[])), law_refusal);
    assert_eq!(profile_of(laws(&["filament.value.other/v1"])), law_refusal);
    assert_eq!(
        profile_of(laws(&[
            DivisionProfile::Floor.definition_identity(),
            DivisionProfile::Euclidean.definition_identity(),
        ])),
        law_refusal
    );
    for profile in DivisionProfile::ALL {
        assert_eq!(
            profile_of(laws(&[profile.definition_identity()])),
            Ok(profile)
        );
    }
}

/// `integer.rem` names its profile through `operation.laws`, as `div` does: no law and two laws
/// each refuse `LawNotDerivable` naming the `rem` identity, with no bound read first.
#[trace("FR-014-AC-81", "TC-024")]
#[test]
fn tc_024_a_remainder_without_exactly_one_law_is_not_derivable() {
    let remainder = |identities: &[&str]| {
        derive_hand_built(fixture_application(CheckedApplicationOperationFixture {
            identity: Some("filament.op.integer.rem".into()),
            law_definitions: identities
                .iter()
                .map(|identity| CheckedArtifactRef {
                    authority: "filament".into(),
                    identity: (*identity).into(),
                })
                .collect(),
            ..Default::default()
        }))
    };
    let refusal = Err(no_claim(ClaimDerivationRefusal::LawNotDerivable {
        operation_identity: "filament.op.integer.rem".to_owned(),
    }));
    assert_eq!(remainder(&[]), refusal);
    assert_eq!(
        remainder(&[
            DivisionProfile::Truncating.definition_identity(),
            DivisionProfile::Floor.definition_identity(),
        ]),
        refusal
    );
    assert_eq!(
        family_of_identity("filament.op.integer.rem"),
        Some(Family::IntegerRemainder)
    );
}

/// `operation.mode` must carry the rounding of the bound it is read against: absent, of
/// another kind or another value is `ModeNotDerivable`.
#[trace("FR-014-AC-18", "TC-024")]
#[test]
fn tc_024_derivation_requires_the_mode_to_agree_with_the_bound_rounding() {
    let derivation_of = |mode: Option<(OperationModeKind, &str)>| {
        let (id, node) =
            application_node(fixture_application(CheckedApplicationOperationFixture {
                identity: Some("filament.op.decimal.add".into()),
                mode: mode.map(|(kind, value)| (kind, value.into())),
                ..Default::default()
            }));
        let graph: Graph<'_> = [(&id, &node)].into_iter().collect();
        let lowered = lowered_node(&node);
        Derivation {
            graph: &graph,
            node: &node,
            bounds: BoundView::complete(&lowered),
            identity: "filament.op.decimal.add",
        }
        .require_mode(RoundingMode::NearestEven)
    };
    let refusal = Err(no_claim(ClaimDerivationRefusal::ModeNotDerivable {
        operation_identity: "filament.op.decimal.add".to_owned(),
    }));
    assert_eq!(derivation_of(None), refusal);
    assert_eq!(
        derivation_of(Some((OperationModeKind::TextProfile, "nearest-even"))),
        refusal
    );
    assert_eq!(
        derivation_of(Some((OperationModeKind::Rounding, "toward-zero"))),
        refusal
    );
    assert_eq!(
        derivation_of(Some((OperationModeKind::Rounding, "nearest-even"))),
        Ok(())
    );
}

/// Catalogued identities derivation refuses (checked against the operation catalog): every
/// one is outside `family_of_identity`, so it is `OperationNotDerivable`. `from_exact`,
/// `to_rational` and both `negate` identities stay refused after IR-1502 (FR-014-AC-80).
#[trace("FR-014-AC-18", "FR-014-AC-80", "TC-024")]
#[test]
fn tc_024_the_refused_catalogue_identities_have_no_family() {
    for identity in [
        "filament.op.rational.eq",
        "filament.op.rational.ne",
        "filament.op.decimal.eq",
        "filament.op.decimal.ne",
        "filament.op.ieee.from_exact",
        "filament.op.ieee.to_rational",
        "filament.op.ieee.float32.negate",
        "filament.op.ieee.float64.negate",
        "filament.op.numeric.narrow",
        "filament.op.rational.narrow",
        "filament.op.text.size",
    ] {
        assert_eq!(family_of_identity(identity), None, "{identity}");
    }
}

/// The private seam refuses a forged mode or carrier without changing a valid sibling.
#[trace("TC-024", "FR-014-AC-62")]
#[test]
fn carried_conversion_private_mismatches_preserve_valid_sibling() {
    fn binding(name: &str, value: CheckedTerm) -> CheckedTerm {
        CheckedTerm::Binding {
            binder: None,
            name: name.into(),
            value: Box::new(value),
        }
    }
    fn literal(kind: LiteralKind, value: &str) -> CheckedTerm {
        CheckedTerm::Literal {
            type_id: node_id('1'),
            value_kind: kind,
            value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                value
            ))
            .expect("checked json literal"),
        }
    }
    let unit = v2_node('b', "scalar_type", "unit", 'b', None);
    let integer_bound = |upper: &str| {
        v2_node(
            'c',
            "bounded_domain",
            "integer_range",
            '1',
            CheckedTerm::aggregate(vec![
                binding("min", literal(LiteralKind::Integer, "-2")),
                binding("max", literal(LiteralKind::Integer, upper)),
            ]),
        )
    };
    let target = v2_node(
        'd',
        "scalar_type",
        "carried_quantity",
        'd',
        CheckedTerm::aggregate(vec![
            binding(
                "unit",
                CheckedTerm::Reference {
                    target: unit.node_id.clone(),
                },
            ),
            binding(
                "carrier",
                CheckedTerm::Reference {
                    target: node_id('c'),
                },
            ),
            binding("rounding", literal(LiteralKind::Text, "nearest-even")),
        ]),
    );
    let conversion = |digit: char, mode: &str| {
        v2_node(
            digit,
            "expression",
            "conversion",
            'd',
            CheckedTerm::Application {
                temporal_profile: None,
                operator: ApplicationOperator::Convert,
                operation: CheckedApplicationOperation::from_test_fixture(
                    CheckedApplicationOperationFixture {
                        identity: Some(QUANTITY_CONVERT_IDENTITY.into()),
                        mode: Some((OperationModeKind::Rounding, mode.into())),
                        member_declaration: Some(target.node_id.clone()),
                        ..Default::default()
                    },
                )
                .expect("typed operation"),
                result_type: target.node_id.clone(),
                arguments: Vec::new(),
            },
        )
    };
    let good = conversion('e', "nearest-even");
    let bad = conversion('f', "exact");
    let bound = integer_bound("2");
    let graph: Graph<'_> = [&unit, &bound, &target, &good, &bad]
        .into_iter()
        .map(|node| (&node.node_id, node))
        .collect();
    let record = |node: &FixtureNode| CompleteLoweringRecordV2::Lowered {
        node: Box::new(lowered_node(node)),
    };
    let expected = || ExactScalarOperation::CarriedQuantityConversion {
        unit: unit.node_id.clone(),
        carrier: filament_exact::QuantityCarrier::Integer {
            domain: super::read_integer_range(&[
                binding_member("min", "-2"),
                binding_member("max", "2"),
            ])
            .expect("integer bound"),
            rounding: RoundingMode::NearestEven,
        },
    };
    assert_eq!(
        derive_operation(&graph, &good.node_id, &record(&good)),
        Ok(expected())
    );
    assert_eq!(
        derive_operation(&graph, &bad.node_id, &record(&bad)),
        Err(no_claim(ClaimDerivationRefusal::ModeNotDerivable {
            operation_identity: QUANTITY_CONVERT_IDENTITY.to_owned()
        }))
    );
    assert_eq!(
        derive_operation(&graph, &good.node_id, &record(&good)),
        Ok(expected())
    );
    let malformed = integer_bound("-3");
    let malformed_graph: Graph<'_> = [&unit, &malformed, &target, &good]
        .into_iter()
        .map(|node| (&node.node_id, node))
        .collect();
    assert_eq!(
        derive_operation(&malformed_graph, &good.node_id, &record(&good)),
        Err(no_claim(ClaimDerivationRefusal::OperandFormsNotDerivable {
            operation_identity: QUANTITY_CONVERT_IDENTITY.to_owned()
        }))
    );
}

/// `sqrt` and `fma` derive from the identity (width), the `float_rounding` bound and the mode, and
/// every bound or mode defect is refused exactly as IEEE `add` refuses it (FR-014-AC-78). The
/// reader refuses a non-exact mode over a bare float and a mode unequal to the result rounding,
/// so these defensive branches are driven at the private seam.
#[trace("FR-014-AC-78", "TC-024")]
#[test]
fn tc_024_sqrt_and_fma_refuse_mode_and_bound_defects_like_add() {
    fn binding(name: &str, value: &str) -> CheckedTerm {
        CheckedTerm::Binding {
            binder: None,
            name: name.into(),
            value: Box::new(CheckedTerm::Literal {
                type_id: node_id('1'),
                value_kind: LiteralKind::Text,
                value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!(
                    value
                ))
                .expect("checked json literal"),
            }),
        }
    }
    let rounding_bound = |digit: char, rounding: &str| {
        v2_node(
            digit,
            "bounded_domain",
            "float_rounding",
            '1',
            CheckedTerm::aggregate(vec![binding("rounding", rounding)]),
        )
    };
    let derive = |identity: &str, mode: Option<&str>, bounds: &[FixtureNode]| {
        let (id, node) =
            application_node(fixture_application(CheckedApplicationOperationFixture {
                identity: Some(identity.into()),
                mode: mode.map(|mode| (OperationModeKind::Rounding, mode.into())),
                ..Default::default()
            }));
        let graph: Graph<'_> = std::iter::once((&id, &node))
            .chain(bounds.iter().map(|bound| (&bound.node_id, bound)))
            .collect();
        let record = CompleteLoweringRecordV2::Lowered {
            node: Box::new(CompleteContractNodeV2 {
                bounds: bounds.iter().map(|bound| bound.node_id.clone()).collect(),
                ..lowered_node(&node)
            }),
        };
        derive_operation(&graph, &id, &record)
    };
    let nearest = [rounding_bound('c', "nearest-even")];
    for (identity, add, operator, width) in [
        (
            "filament.op.ieee.float32.sqrt",
            "filament.op.ieee.float32.add",
            IeeeArithmeticOperator::SquareRoot,
            IeeeWidth::Binary32,
        ),
        (
            "filament.op.ieee.float64.sqrt",
            "filament.op.ieee.float64.add",
            IeeeArithmeticOperator::SquareRoot,
            IeeeWidth::Binary64,
        ),
        (
            "filament.op.ieee.float32.fma",
            "filament.op.ieee.float32.add",
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary32,
        ),
        (
            "filament.op.ieee.float64.fma",
            "filament.op.ieee.float64.add",
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary64,
        ),
    ] {
        assert_eq!(
            derive(identity, Some("nearest-even"), &nearest),
            Ok(ExactScalarOperation::IeeeArithmetic {
                operator,
                width,
                rounding: RoundingMode::NearestEven,
            }),
            "{identity}"
        );
        let mode_refusal = |identity: &str| {
            Err(no_claim(ClaimDerivationRefusal::ModeNotDerivable {
                operation_identity: identity.to_owned(),
            }))
        };
        assert_eq!(
            derive(identity, Some("toward-zero"), &nearest),
            mode_refusal(identity),
            "{identity}: mode unequal to the bound rounding"
        );
        assert_eq!(derive(identity, None, &nearest), mode_refusal(identity));
        let unreadable = [rounding_bound('c', "not-a-rounding")];
        let ambiguous = [
            rounding_bound('c', "nearest-even"),
            rounding_bound('d', "toward-zero"),
        ];
        for (label, bounds, expected) in [
            (
                "missing",
                &[][..],
                matches!(
                    derive(add, Some("nearest-even"), &[]),
                    Err(ExactScalarRefusal::MissingBound { .. })
                ),
            ),
            (
                "ambiguous",
                &ambiguous[..],
                matches!(
                    derive(add, Some("nearest-even"), &ambiguous),
                    Err(ExactScalarRefusal::AmbiguousBound { .. })
                ),
            ),
            (
                "unreadable",
                &unreadable[..],
                matches!(
                    derive(add, Some("nearest-even"), &unreadable),
                    Err(ExactScalarRefusal::UnreadableBound { .. })
                ),
            ),
        ] {
            assert!(expected, "{label}: IEEE add refuses with the bound refusal");
            assert_eq!(
                derive(identity, Some("nearest-even"), bounds),
                derive(add, Some("nearest-even"), bounds),
                "{identity}: {label} bound is refused as add refuses it"
            );
        }
    }
}

/// A non-float operand, or one of the other width, is `OperandTypeMismatch` at the defensive
/// seam for every `sqrt` and `fma` operand position (FR-014-AC-79). The strict reader refuses
/// such a package before CG, so the operand check is driven directly.
#[trace("FR-014-AC-79", "TC-024")]
#[test]
fn tc_024_sqrt_and_fma_operands_are_checked_for_float_type_and_width() {
    for (operator, width, positions, form) in [
        (
            IeeeArithmeticOperator::SquareRoot,
            IeeeWidth::Binary32,
            1,
            ScalarForm::Float32,
        ),
        (
            IeeeArithmeticOperator::SquareRoot,
            IeeeWidth::Binary64,
            1,
            ScalarForm::Float64,
        ),
        (
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary32,
            3,
            ScalarForm::Float32,
        ),
        (
            IeeeArithmeticOperator::FusedMultiplyAdd,
            IeeeWidth::Binary64,
            3,
            ScalarForm::Float64,
        ),
    ] {
        let shape = Shape::of(&ExactScalarOperation::IeeeArithmetic {
            operator,
            width,
            rounding: RoundingMode::NearestEven,
        })
        .expect("shape");
        assert_eq!(shape.operands.len(), positions);
        let graph: Graph<'_> = std::iter::empty().collect();
        let float_literal = |kind| CheckedTerm::Literal {
            type_id: node_id('1'),
            value_kind: kind,
            value: filament_contract_model::CheckedJson::from_serializable(&serde_json::json!("0"))
                .expect("checked json literal"),
        };
        let other_width = if form == ScalarForm::Float32 {
            LiteralKind::Float64Bits
        } else {
            LiteralKind::Float32Bits
        };
        for (position, operand) in shape.operands.iter().enumerate() {
            for (term, found) in [
                (zero_literal(), "integer"),
                (
                    float_literal(other_width),
                    if form == ScalarForm::Float32 {
                        "float64"
                    } else {
                        "float32"
                    },
                ),
            ] {
                assert_eq!(
                    check_operand(&graph, position, &term, *operand),
                    Err(ExactScalarRefusal::OperandTypeMismatch {
                        position,
                        expected: form,
                        found: Some(found.to_owned()),
                    }),
                    "{operator:?} {width:?} position {position}"
                );
            }
        }
    }
}
