// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render admitted numeric literal and bound data for the collection evaluators.

use crate::core::ir::checked_term::{
    aggregate_members, bound_members, literal as term_literal, reference,
};
use filament_contract_model::{CheckedNodeId, CheckedPackageV2, CheckedTerm, LiteralKind, Stop};
use filament_exact::{
    Bounds, DecimalType, Integer, IntegerInterval, NodeKey, NodeKeyView, PathSegmentView,
    RationalDomain, RoundingMode, StorageBudget,
};

fn integer(value: &Integer, bounds: &Bounds, storage: &StorageBudget) -> Result<String, Stop> {
    Ok(format!(
        "filament_exact::Integer::parse_canonical({:?}, &execution.bounds, &execution.storage)?",
        value.to_decimal_text(bounds, storage)?.as_str()
    ))
}

fn parse_integer(
    spelling: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Integer, Stop> {
    Integer::parse_canonical(spelling, bounds, storage)
}

fn interval(
    value: &IntegerInterval,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<String, Stop> {
    Ok(format!(
        "filament_exact::IntegerInterval::construct({}, {}, &execution.bounds, &execution.storage)?",
        integer(value.lower(), bounds, storage)?,
        integer(value.upper(), bounds, storage)?
    ))
}

fn rational_domain(
    domain: &RationalDomain,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<String, Stop> {
    Ok(format!(
        "filament_exact::RationalDomain::construct({}, {}, &execution.bounds, &execution.storage)?",
        interval(domain.numerator(), bounds, storage)?,
        interval(domain.denominator(), bounds, storage)?
    ))
}

fn decimal_domain(
    domain: &DecimalType,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<String, Stop> {
    Ok(format!(
        "filament_exact::DecimalType::from_bounds({}, {}, {}, {}, filament_exact::RoundingMode::{:?}, &execution.bounds, &execution.storage)?.map_err(|_| invalid_value())?",
        integer(domain.lower(), bounds, storage)?,
        integer(domain.upper(), bounds, storage)?,
        domain.min_scale(),
        domain.max_scale(),
        domain.rounding()
    ))
}

pub(super) fn value_type(
    form: &str,
    base: &str,
    members: &[CheckedTerm],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    let result = match form {
        "rational_range" => {
            let Some([nlo, nhi, dlo, dhi]) = bound_members(
                members,
                [
                    "numerator_min",
                    "numerator_max",
                    "denominator_min",
                    "denominator_max",
                ],
            ) else {
                return Ok(None);
            };
            let parse = |term| {
                term_literal(term, LiteralKind::Integer)
                    .map(|value| parse_integer(value, bounds, storage))
                    .transpose()
            };
            let (Some(nlo), Some(nhi), Some(dlo), Some(dhi)) =
                (parse(nlo)?, parse(nhi)?, parse(dlo)?, parse(dhi)?)
            else {
                return Ok(None);
            };
            let numerator = match IntegerInterval::construct(nlo, nhi, bounds, storage) {
                Ok(value) => value,
                Err(stop) => return Err(stop),
            };
            let denominator = match IntegerInterval::construct(dlo, dhi, bounds, storage) {
                Ok(value) => value,
                Err(stop) => return Err(stop),
            };
            let domain = RationalDomain::construct(numerator, denominator, bounds, storage)?;
            Some(format!(
                "filament_exact::ValueType::Rational({})",
                rational_domain(&domain, bounds, storage)?
            ))
        }
        "decimal_range" => {
            let Some([lower, upper, minimum, maximum, rounding]) = bound_members(
                members,
                [
                    "coefficient_min",
                    "coefficient_max",
                    "scale_min",
                    "scale_max",
                    "rounding",
                ],
            ) else {
                return Ok(None);
            };
            let (Some(lower), Some(upper), Some(minimum), Some(maximum), Some(rounding)) = (
                term_literal(lower, LiteralKind::Integer),
                term_literal(upper, LiteralKind::Integer),
                term_literal(minimum, LiteralKind::Integer),
                term_literal(maximum, LiteralKind::Integer),
                term_literal(rounding, LiteralKind::Text),
            ) else {
                return Ok(None);
            };
            let (lower, upper) = (
                parse_integer(lower, bounds, storage)?,
                parse_integer(upper, bounds, storage)?,
            );
            let (Ok(minimum), Ok(maximum)) = (minimum.parse::<u64>(), maximum.parse::<u64>())
            else {
                return Ok(None);
            };
            let Some(rounding) = RoundingMode::from_code(rounding) else {
                return Ok(None);
            };
            let domain = match DecimalType::from_bounds(
                lower, upper, minimum, maximum, rounding, bounds, storage,
            )? {
                Ok(domain) => domain,
                Err(_) => return Ok(None),
            };
            Some(format!(
                "filament_exact::ValueType::Decimal({})",
                decimal_domain(&domain, bounds, storage)?
            ))
        }
        "float_rounding" => {
            let Some([rounding]) = bound_members(members, ["rounding"]) else {
                return Ok(None);
            };
            let Some(rounding) =
                term_literal(rounding, LiteralKind::Text).and_then(RoundingMode::from_code)
            else {
                return Ok(None);
            };
            let width = match base {
                "float32" => "Binary32",
                "float64" => "Binary64",
                _ => return Ok(None),
            };
            Some(format!(
                "filament_exact::ValueType::Float(filament_exact::FloatType::new(filament_exact::IeeeWidth::{width}, filament_exact::RoundingMode::{rounding:?}))"
            ))
        }
        _ => None,
    };
    Ok(result)
}

pub(super) fn declared_unit(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    if package
        .resolved_graph()
        .nodes
        .iter()
        .find(|candidate| &candidate.node_id == node)
        .map_or(true, |candidate| candidate.semantic_form.as_ref() != "unit")
    {
        return Ok(None);
    }
    let Some(identity) = package.structural_key(node) else {
        return Ok(None);
    };
    let key = match fsl_package::wire_id::structural_key(identity, bounds, storage) {
        Ok(key) => key,
        Err(fsl_package::wire_id::WireIdError::Stopped(stop)) => return Err(stop),
        Err(_) => return Ok(None),
    };
    Ok(node_key(&key, 64, bounds, storage)?
        .map(|key| format!("filament_exact::UnitId::Declared({key})")))
}

fn node_key(
    key: &NodeKey,
    depth: usize,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    node_key_view(key.view(), depth, bounds, storage)
}

fn node_key_view(
    key: NodeKeyView<'_>,
    depth: usize,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    bounds.poll()?;
    let Some(depth) = depth.checked_sub(1) else {
        return Ok(None);
    };
    let mut segments = Vec::new();
    for segment in key.path() {
        bounds.poll()?;
        let rendered = match segment {
            PathSegmentView::Text(value) => {
                format!("filament_exact::PathSegment::Text({value:?}.to_owned())")
            }
            PathSegmentView::Node(child) => {
                let Some(child) = node_key_view(child, depth, bounds, storage)? else {
                    return Ok(None);
                };
                format!("filament_exact::PathSegment::Node({child})")
            }
        };
        segments.push(rendered);
    }
    let _ = storage;
    Ok(Some(format!(
        "filament_exact::NodeKey::construct({:?}.to_owned(), vec![{}], {}, &execution.bounds, &execution.storage)?",
        key.package(),
        segments.join(", "),
        key.ordinal()
    )))
}

pub(super) fn quantity_carrier(
    package: &CheckedPackageV2,
    members: &[CheckedTerm],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    let Some([_, carrier, rounding]) = bound_members(members, ["unit", "carrier", "rounding"])
    else {
        return Ok(None);
    };
    let Some(carrier) = reference(carrier) else {
        return Ok(None);
    };
    let Some(node) = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| &node.node_id == carrier)
    else {
        return Ok(None);
    };
    let Some(members) = package.term(carrier).and_then(aggregate_members) else {
        return Ok(None);
    };
    let carrier = match node.semantic_form.as_ref() {
        "integer_range" => {
            let Some([lower, upper]) = bound_members(members, ["min", "max"]) else {
                return Ok(None);
            };
            let Some((lower, upper)) = term_literal(lower, LiteralKind::Integer)
                .zip(term_literal(upper, LiteralKind::Integer))
            else {
                return Ok(None);
            };
            let (lower, upper) = (
                parse_integer(lower, bounds, storage)?,
                parse_integer(upper, bounds, storage)?,
            );
            let domain = IntegerInterval::construct(lower, upper, bounds, storage)?;
            let Some(rounding) =
                term_literal(rounding, LiteralKind::Text).and_then(RoundingMode::from_code)
            else {
                return Ok(None);
            };
            format!(
                "Integer {{ domain: {}, rounding: filament_exact::RoundingMode::{rounding:?} }}",
                interval(&domain, bounds, storage)?
            )
        }
        "rational_range" => {
            let Some(domain) = value_type("rational_range", "", members, bounds, storage)? else {
                return Ok(None);
            };
            let Some(value) = domain
                .strip_prefix("filament_exact::ValueType::Rational(")
                .and_then(|value| value.strip_suffix(')'))
            else {
                return Ok(None);
            };
            format!("Rational({value})")
        }
        "decimal_range" => {
            let Some(domain) = value_type("decimal_range", "", members, bounds, storage)? else {
                return Ok(None);
            };
            let Some(value) = domain
                .strip_prefix("filament_exact::ValueType::Decimal(")
                .and_then(|value| value.strip_suffix(')'))
            else {
                return Ok(None);
            };
            format!("Decimal({value})")
        }
        _ => return Ok(None),
    };
    Ok(Some(format!("filament_exact::QuantityCarrier::{carrier}")))
}

pub(super) fn rational(
    spelling: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    let (numerator, denominator) = spelling.split_once('/').unwrap_or((spelling, "1"));
    let numerator = parse_integer(numerator, bounds, storage)?;
    let denominator = parse_integer(denominator, bounds, storage)?;
    Ok(Some(format!(
        "filament_exact::Rational::from_parts(&{}, &{}, &execution.bounds, &execution.storage)?",
        integer(&numerator, bounds, storage)?,
        integer(&denominator, bounds, storage)?
    )))
}

pub(super) fn literal(
    kind: LiteralKind,
    spelling: &str,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<String>, Stop> {
    let result = match kind {
        LiteralKind::Rational => {
            let Some(rational) = rational(spelling, bounds, storage)? else {
                return Ok(None);
            };
            Some(format!("filament_exact::Value::Rational({rational})"))
        }
        LiteralKind::Decimal => {
            let (whole, fraction) = spelling.split_once('.').unwrap_or((spelling, ""));
            let Ok(scale) = u32::try_from(fraction.len()) else {
                return Ok(None);
            };
            let coefficient = parse_integer(&format!("{whole}{fraction}"), bounds, storage)?;
            Some(format!(
                "filament_exact::Value::Decimal(filament_exact::Decimal::from_coefficient({}, {scale}, &execution.bounds, &execution.storage)?)",
                integer(&coefficient, bounds, storage)?
            ))
        }
        LiteralKind::Float32Bits => {
            let Ok(bits) = u32::from_str_radix(spelling, 16) else {
                return Ok(None);
            };
            Some(format!(
                "filament_exact::Value::Float(filament_exact::IeeeValue::binary32({bits}))"
            ))
        }
        LiteralKind::Float64Bits => {
            let Ok(bits) = u64::from_str_radix(spelling, 16) else {
                return Ok(None);
            };
            Some(format!(
                "filament_exact::Value::Float(filament_exact::IeeeValue::binary64({bits}))"
            ))
        }
        _ => None,
    };
    Ok(result)
}
