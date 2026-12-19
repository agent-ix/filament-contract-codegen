// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render admitted numeric literal and bound data for the collection evaluators.

use crate::core::ir::scalar_bounds::{
    read_decimal_range, read_float_rounding, read_rational_range,
};
use crate::core::ir::{
    checked_term::{aggregate_members, bound_members, literal as term_literal, reference},
    scalar_bounds::read_integer_range,
};
use filament_contract_model::{CheckedNodeId, CheckedPackageV2, CheckedTerm, LiteralKind};
use filament_exact::{Integer, IntegerInterval, NodeKey, PathSegment, RoundingMode};

fn integer(value: &Integer) -> String {
    format!(
        "filament_exact::Integer::parse_canonical({:?}, &execution.bounds, &execution.storage)?",
        value.to_string()
    )
}

fn interval(value: &IntegerInterval) -> String {
    format!(
        "filament_exact::IntegerInterval::construct({}, {}, &execution.bounds, &execution.storage)?",
        integer(value.lower()),
        integer(value.upper())
    )
}

fn rational_domain(domain: &filament_exact::RationalDomain) -> String {
    format!(
        "filament_exact::RationalDomain::construct({}, {}, &execution.bounds, &execution.storage)?",
        interval(domain.numerator()),
        interval(domain.denominator())
    )
}

fn decimal_domain(domain: &filament_exact::DecimalType) -> String {
    format!("filament_exact::DecimalType::from_bounds({}, {}, {}, {}, filament_exact::RoundingMode::{:?}, &execution.bounds, &execution.storage)?.map_err(|_| invalid_value())?", integer(domain.lower()), integer(domain.upper()), domain.min_scale(), domain.max_scale(), domain.rounding())
}

pub(super) fn value_type(form: &str, base: &str, members: &[CheckedTerm]) -> Option<String> {
    match form {
        "rational_range" => {
            let domain = read_rational_range(members)?;
            Some(format!(
                "filament_exact::ValueType::Rational({})",
                rational_domain(&domain)
            ))
        }
        "decimal_range" => {
            let domain = read_decimal_range(members)?;
            Some(format!(
                "filament_exact::ValueType::Decimal({})",
                decimal_domain(&domain)
            ))
        }
        "float_rounding" => {
            let mode = read_float_rounding(members)?;
            let width = match base {
                "float32" => "Binary32",
                "float64" => "Binary64",
                _ => return None,
            };
            Some(format!("filament_exact::ValueType::Float(filament_exact::FloatType::new(filament_exact::IeeeWidth::{width}, filament_exact::RoundingMode::{mode:?}))"))
        }
        _ => None,
    }
}

pub(super) fn declared_unit(package: &CheckedPackageV2, node: &CheckedNodeId) -> Option<String> {
    if package
        .resolved_graph()
        .nodes
        .iter()
        .find(|candidate| &candidate.node_id == node)?
        .semantic_form
        .as_ref()
        != "unit"
    {
        return None;
    }
    let key = fsl_package::wire_id::structural_key(package.structural_key(node)?).ok()?;
    Some(format!(
        "filament_exact::UnitId::Declared({})",
        node_key(&key, 64)?
    ))
}

fn node_key(key: &NodeKey, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    let segments = key
        .path()
        .iter()
        .map(|segment| match segment {
            PathSegment::Text(value) => Some(format!(
                "filament_exact::PathSegment::Text({value:?}.to_owned())"
            )),
            PathSegment::Node(child) => Some(format!(
                "filament_exact::PathSegment::Node({})",
                node_key(child, depth)?
            )),
        })
        .collect::<Option<Vec<_>>>()?
        .join(", ");
    Some(format!(
        "filament_exact::NodeKey::construct({:?}.to_owned(), vec![{segments}], {}, &execution.bounds, &execution.storage)?",
        key.package(),
        key.ordinal()
    ))
}

pub(super) fn quantity_carrier(
    package: &CheckedPackageV2,
    members: &[CheckedTerm],
) -> Option<String> {
    let [_, carrier, rounding] = bound_members(members, ["unit", "carrier", "rounding"])?;
    let carrier = reference(carrier)?;
    let node = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == carrier)?;
    let members = aggregate_members(package.term(carrier)?)?;
    let carrier = match node.semantic_form.as_ref() {
        "integer_range" => format!(
            "Integer {{ domain: {}, rounding: filament_exact::RoundingMode::{:?} }}",
            interval(&read_integer_range(members)?),
            RoundingMode::from_code(term_literal(rounding, LiteralKind::Text)?)?
        ),
        "rational_range" => format!(
            "Rational({})",
            rational_domain(&read_rational_range(members)?)
        ),
        "decimal_range" => format!("Decimal({})", decimal_domain(&read_decimal_range(members)?)),
        _ => return None,
    };
    Some(format!("filament_exact::QuantityCarrier::{carrier}"))
}

pub(super) fn rational(spelling: &str) -> Option<String> {
    let (numerator, denominator) = spelling.split_once('/').unwrap_or((spelling, "1"));
    let numerator = integer(&numerator.parse().ok()?);
    let denominator = integer(&denominator.parse().ok()?);
    Some(format!(
        "filament_exact::Rational::from_parts(&({numerator}), &({denominator}), &execution.bounds, &execution.storage)?"
    ))
}

pub(super) fn literal(kind: LiteralKind, spelling: &str) -> Option<String> {
    match kind {
        LiteralKind::Rational => Some(format!(
            "filament_exact::Value::Rational({})",
            rational(spelling)?
        )),
        LiteralKind::Decimal => {
            let (whole, fraction) = spelling.split_once('.').unwrap_or((spelling, ""));
            let scale = u32::try_from(fraction.len()).ok()?;
            let coefficient = integer(&format!("{whole}{fraction}").parse().ok()?);
            Some(format!("filament_exact::Value::Decimal(filament_exact::Decimal::new({coefficient}, {scale}))"))
        }
        LiteralKind::Float32Bits => {
            let bits = u32::from_str_radix(spelling, 16).ok()?;
            Some(format!(
                "filament_exact::Value::Float(filament_exact::IeeeValue::binary32({bits}))"
            ))
        }
        LiteralKind::Float64Bits => {
            let bits = u64::from_str_radix(spelling, 16).ok()?;
            Some(format!(
                "filament_exact::Value::Float(filament_exact::IeeeValue::binary64({bits}))"
            ))
        }
        _ => None,
    }
}
