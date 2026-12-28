//! Fixed payload slots shared by checked clause bindings and the nominal subject ABI.

use std::collections::BTreeMap;

use filament_codegen_rule_function::{union_layout, IntegerRange, ResolvedUnion};
use fsl_semantics::check::ValueView;
use ix_trace_rs::implements;

use super::{
    binding, expression, ClauseInput, ClauseLeaf, Init, KaniPrimitiveType,
    ScalarObligationArgument, Statement, SymbolicBounds, UnsupportedObligation,
    V2ClauseArgumentGroup, V2ClauseObligationIdentity, V2ClauseUnionPayloadMember,
};
use crate::kani::abi::i64_literal;
use crate::kani::generate::render::{draw_statement, is_draw_statement};
use crate::kani::generate::rule_function::{crate_path, fits_width};

pub(super) fn slots(
    group: &V2ClauseArgumentGroup,
) -> Option<(&str, &[V2ClauseUnionPayloadMember])> {
    let V2ClauseArgumentGroup::Union {
        draw,
        payloads: Some(payloads),
        ..
    } = group
    else {
        return None;
    };
    Some((draw, payloads))
}

pub(super) fn input_symbol<'a>(
    group: &'a V2ClauseArgumentGroup,
    input: &ClauseInput,
) -> Option<&'a str> {
    let V2ClauseArgumentGroup::Union {
        parameter,
        parameter_node_id,
        ..
    } = group
    else {
        return None;
    };
    if parameter != &input.name {
        return None;
    }
    let (tag, members) = slots(group)?;
    match &input.leaf {
        ClauseLeaf::Whole
            if !input.boolean
                && input.lower == 0
                && usize::try_from(input.upper).ok()?.checked_add(1)? == members.len() =>
        {
            Some(tag)
        }
        ClauseLeaf::UnionPayload {
            parameter_node_id: owner,
            member,
            component,
        } if Some(owner) == parameter_node_id.as_ref() => {
            let slot = members
                .iter()
                .find(|m| &m.member == member)?
                .components
                .get(*component)?;
            let domain = domain(&slot.domain)?;
            (input.boolean == (domain.0 == KaniPrimitiveType::Boolean)
                && (input.lower, input.upper) == (i128::from(domain.1), i128::from(domain.2)))
                .then_some(slot.draw.as_str())
        }
        _ => None,
    }
}

fn domain(bounds: &SymbolicBounds) -> Option<(KaniPrimitiveType, i64, i64)> {
    match bounds {
        SymbolicBounds::Boolean => Some((KaniPrimitiveType::Boolean, 0, 1)),
        SymbolicBounds::Integer { minimum, maximum } if minimum <= maximum => {
            Some((KaniPrimitiveType::I64, *minimum, *maximum))
        }
        _ => None,
    }
}

fn append_draw(
    body: &mut Vec<Statement>,
    arguments: &mut Vec<ScalarObligationArgument>,
    name: &str,
    ty: KaniPrimitiveType,
    minimum: i64,
    maximum: i64,
) {
    body.push(Statement::Input {
        name: name.to_owned(),
        ty,
        domain: (minimum.into(), maximum.into()),
        then: Vec::new(),
    });
    arguments.push(ScalarObligationArgument {
        identifier: name.to_owned(),
        minimum,
        maximum,
    });
}

#[implements("FR-025-AC-22")]
pub(super) fn draw_argument(
    group: &V2ClauseArgumentGroup,
    body: &mut Vec<Statement>,
    arguments: &mut Vec<ScalarObligationArgument>,
) -> Result<(), UnsupportedObligation> {
    let refused = || UnsupportedObligation::RenderFailed;
    let (tag, members) = slots(group).ok_or_else(refused)?;
    let maximum =
        i64::try_from(members.len().checked_sub(1).ok_or_else(refused)?).map_err(|_| refused())?;
    append_draw(body, arguments, tag, KaniPrimitiveType::I64, 0, maximum);
    for (position, member) in members.iter().enumerate() {
        let active = format!("{tag} == {position}_i64");
        for slot in &member.components {
            let (ty, minimum, maximum) = domain(&slot.domain).ok_or_else(refused)?;
            append_draw(
                body,
                arguments,
                &slot.draw,
                ty,
                minimum.min(0),
                maximum.max(0),
            );
            let name = &slot.draw;
            let condition = if ty == KaniPrimitiveType::Boolean {
                format!("({active}) || !{name}")
            } else {
                let lower = i64_literal(minimum);
                let upper = i64_literal(maximum);
                format!(
                    "(({active}) && {name} >= {lower} && {name} <= {upper}) || (!({active}) && {name} == 0)"
                )
            };
            body.push(Statement::Assume {
                condition: expression(condition)?,
            });
        }
    }
    Ok(())
}

pub(super) struct NominalUnion {
    path: String,
    layout: V2ClauseArgumentGroup,
    rust: ResolvedUnion,
    rust_names: BTreeMap<String, String>,
}

impl NominalUnion {
    #[implements("FR-025-AC-22", "FR-025-AC-23")]
    pub(super) fn bind(
        layout: &V2ClauseArgumentGroup,
        rust: &ResolvedUnion,
        view: Option<&ValueView>,
    ) -> Option<Self> {
        let (_, members) = slots(layout)?;
        let projected = union_layout(rust, view).ok()?;
        if members.len() != projected.len() {
            return None;
        }
        for member in members {
            let types = projected.get(member.member.as_str())?.payload;
            if member.components.len() != types.len() {
                return None;
            }
            for (slot, rust_type) in member.components.iter().zip(types) {
                let (ty, lower, upper) = domain(&slot.domain)?;
                let compatible = if ty == KaniPrimitiveType::Boolean {
                    rust_type == "bool"
                } else {
                    rust_type
                        .strip_prefix('i')
                        .and_then(|width| width.parse().ok())
                        .is_some_and(|width| fits_width(IntegerRange { lower, upper }, width))
                };
                if !compatible {
                    return None;
                }
            }
        }
        Some(Self {
            path: crate_path(&rust.path),
            layout: layout.clone(),
            rust: rust.clone(),
            rust_names: projected
                .into_iter()
                .map(|(tag, variant)| (tag.to_owned(), variant.rust_name.to_owned()))
                .collect(),
        })
    }

    pub(super) fn argument(&self) -> Result<String, UnsupportedObligation> {
        let (tag, members) = slots(&self.layout).ok_or(UnsupportedObligation::RenderFailed)?;
        let arms = members
            .iter()
            .enumerate()
            .map(|(position, member)| {
                let rust_name = &self.rust_names[&member.member];
                let variant = format!("{}::{rust_name}", self.path);
                let payload = member
                    .components
                    .iter()
                    .zip(&self.rust.variants[rust_name])
                    .map(|(slot, ty)| {
                        if ty == "bool" {
                            slot.draw.clone()
                        } else {
                            format!("{} as {ty}", slot.draw)
                        }
                    })
                    .collect::<Vec<_>>();
                // The selector draw is bounded. Use the final variant for the exhaustive tail.
                let pattern = if position + 1 == members.len() {
                    "_".to_owned()
                } else {
                    position.to_string()
                };
                if payload.is_empty() {
                    format!("{pattern} => {variant}")
                } else {
                    format!("{pattern} => {variant}({})", payload.join(", "))
                }
            })
            .collect::<Vec<_>>();
        Ok(format!("match {tag} {{ {} }}", arms.join(", ")))
    }

    #[implements("FR-025-AC-23")]
    pub(super) fn bind_result(
        &self,
        body: &mut Vec<Statement>,
    ) -> Result<(), UnsupportedObligation> {
        let refused = || UnsupportedObligation::RenderFailed;
        let (tag, members) = slots(&self.layout).ok_or_else(refused)?;
        let patterns = members
            .iter()
            .map(|member| {
                let variant = format!("{}::{}", self.path, self.rust_names[&member.member]);
                if member.components.is_empty() {
                    variant
                } else {
                    format!("{variant}(..)")
                }
            })
            .collect::<Vec<_>>();
        let arms = patterns
            .iter()
            .enumerate()
            .map(|(position, pattern)| format!("{pattern} => {position}_i64"))
            .collect::<Vec<_>>();
        body.push(binding(
            tag,
            Init::Expression(expression(format!(
                "match &subject_result {{ {} }}",
                arms.join(", ")
            ))?),
            false,
        ));
        for member in members {
            for slot in &member.components {
                let (ty, lower, upper) = domain(&slot.domain).ok_or_else(refused)?;
                let variant = format!("{}::{}", self.path, self.rust_names[&member.member]);
                let pattern = (0..member.components.len())
                    .map(|position| {
                        if position == slot.component {
                            "payload"
                        } else {
                            "_"
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let (active, inactive) = if ty == KaniPrimitiveType::Boolean {
                    ("*payload", "false")
                } else {
                    ("i128::from(*payload)", "0_i128")
                };
                let value = format!(
                    "match &subject_result {{ {variant}({pattern}) => {active}, _ => {inactive} }}"
                );
                if ty == KaniPrimitiveType::Boolean {
                    body.push(binding(
                        &slot.draw,
                        Init::Expression(expression(value)?),
                        false,
                    ));
                } else {
                    let wide = format!("{}_wide", slot.draw);
                    body.push(binding(&wide, Init::Expression(expression(value)?), false));
                    body.push(Statement::ProducedResultDomainAssert {
                        condition: expression(format!(
                            "!matches!(&subject_result, {variant}(..)) || ({wide} >= {lower}_i128 && {wide} <= {upper}_i128)"
                        ))?,
                        message: "the returned V2 union payload lies in its admitted domain".to_owned(),
                    });
                    body.push(binding(
                        &slot.draw,
                        Init::Expression(expression(format!("{wide} as i64"))?),
                        false,
                    ));
                }
            }
        }
        Ok(())
    }
}

#[implements("FR-025-AC-22")]
pub(super) fn validate_draws(
    identity: &V2ClauseObligationIdentity,
    body: &[Statement],
    source: &str,
) -> Result<(), UnsupportedObligation> {
    let refused = || UnsupportedObligation::RenderFailed;
    let expected = identity
        .state_fields
        .iter()
        .map(|field| (field.identifier.as_str(), field.minimum, field.maximum))
        .chain(
            identity
                .arguments
                .iter()
                .map(|arg| (arg.identifier.as_str(), arg.minimum, arg.maximum)),
        )
        .map(|(name, minimum, maximum)| {
            let ty = if identity.boolean_draws.iter().any(|draw| draw == name) {
                KaniPrimitiveType::Boolean
            } else {
                KaniPrimitiveType::I64
            };
            (name, ty, (i128::from(minimum), i128::from(maximum)))
        })
        .collect::<Vec<_>>();
    let mut names = std::collections::BTreeSet::new();
    if !expected.iter().all(|(name, _, _)| names.insert(*name)) {
        return Err(refused());
    }
    let actual = body.iter().filter_map(|statement| match statement {
        Statement::Input {
            name, ty, domain, ..
        } => Some((name.as_str(), *ty, *domain)),
        _ => None,
    });
    if !actual.eq(expected.iter().copied()) {
        return Err(refused());
    }
    if !source_draws_match(source, expected.iter().map(|(name, ty, _)| (*name, *ty))) {
        return Err(refused());
    }
    let mut group_positions = std::collections::BTreeMap::new();
    for group in &identity.argument_groups {
        let Some((tag, members)) = slots(group) else {
            continue;
        };
        let V2ClauseArgumentGroup::Union {
            parameter,
            parameter_slot: Some(_),
            parameter_node_id: Some(_),
            members: labels,
            ..
        } = group
        else {
            return Err(refused());
        };
        if !members.iter().map(|member| &member.member).eq(labels)
            || !members.iter().any(|member| !member.components.is_empty())
        {
            return Err(refused());
        }
        let position = expected
            .iter()
            .position(|(name, _, _)| *name == tag)
            .ok_or_else(refused)?;
        if group_positions.insert(parameter, position).is_some() {
            return Err(refused());
        }
        let mut draws = expected[position..].iter();
        let maximum = i128::try_from(members.len().checked_sub(1).ok_or_else(refused)?)
            .map_err(|_| refused())?;
        if draws.next() != Some(&(tag, KaniPrimitiveType::I64, (0, maximum))) {
            return Err(refused());
        }
        for member in members {
            for (component, slot) in member.components.iter().enumerate() {
                let (ty, min, max) = domain(&slot.domain).ok_or_else(refused)?;
                if slot.component != component
                    || draws.next()
                        != Some(&(
                            slot.draw.as_str(),
                            ty,
                            (min.min(0).into(), max.max(0).into()),
                        ))
                {
                    return Err(refused());
                }
            }
        }
    }
    if !group_positions.values().is_sorted() {
        return Err(refused());
    }
    Ok(())
}

fn source_draws_match<'a>(
    source: &str,
    schema: impl Iterator<Item = (&'a str, KaniPrimitiveType)>,
) -> bool {
    let rendered = source
        .lines()
        .map(str::trim)
        .filter(|line| is_draw_statement(line));
    rendered.eq(schema.map(|(name, ty)| draw_statement(name, ty)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FSpec-FR-450-AC-14", "FR-025-AC-23")]
    #[test]
    fn binding_nominal_outcomes_use_rust_variants_for_construction_and_observation() {
        let layout = V2ClauseArgumentGroup::Union {
            parameter: "result".to_owned(),
            draw: "tag".to_owned(),
            declaration: filament_contract_model::CheckedNodeId {
                package: "sample".into(),
                path: vec![],
                ordinal: 0,
            },
            members: vec!["short".to_owned(), "success".to_owned()],
            parameter_node_id: None,
            parameter_slot: None,
            payloads: Some(vec![
                V2ClauseUnionPayloadMember {
                    member: "short".to_owned(),
                    components: Vec::new(),
                },
                V2ClauseUnionPayloadMember {
                    member: "success".to_owned(),
                    components: vec![crate::kani::identity::V2ClauseUnionPayloadComponent {
                        component: 0,
                        draw: "delta".to_owned(),
                        domain: SymbolicBounds::Integer {
                            minimum: 0,
                            maximum: 4,
                        },
                    }],
                },
            ]),
        };
        let mut rust = ResolvedUnion {
            path: vec!["Outcome".to_owned()],
            variants: BTreeMap::from([
                ("Unchanged".to_owned(), Vec::new()),
                ("Changed".to_owned(), vec!["i8".to_owned()]),
            ]),
            outcomes: Some(BTreeMap::from([
                ("short".to_owned(), "Unchanged".to_owned()),
                ("success".to_owned(), "Changed".to_owned()),
            ])),
        };
        let linked = NominalUnion::bind(&layout, &rust, None).expect("a bijective outcome mapping");
        assert!(linked
            .argument()
            .unwrap()
            .contains("Outcome::Changed(delta as i8)"));
        assert!(linked.argument().unwrap().contains("Outcome::Unchanged"));
        let mut body = Vec::new();
        linked.bind_result(&mut body).unwrap();
        assert!(format!("{body:?}").contains("Outcome::Changed"));
        assert!(format!("{body:?}").contains("Outcome::Unchanged"));

        rust.outcomes
            .as_mut()
            .unwrap()
            .insert("success".to_owned(), "Wrong".to_owned());
        assert!(NominalUnion::bind(&layout, &rust, None).is_none());
    }

    #[trace("FR-025-AC-22", "TC-036")]
    #[test]
    fn payload_union_producer_checks_source_bindings_before_sealing() {
        let schema = [
            ("tag", KaniPrimitiveType::I64),
            ("payload", KaniPrimitiveType::Boolean),
        ];
        let good = "let tag: i64 = kani::any();\nlet payload: bool = kani::any();";
        assert!(source_draws_match(good, schema.into_iter()));
        for invalid in [
            good.replace("tag", "payload"),
            good.replace("payload", "foreign"),
            good.replace("bool", "i64"),
            good.lines().rev().collect::<Vec<_>>().join("\n"),
            format!("{good}\nlet extra = kani::any::<i64>();"),
        ] {
            assert!(
                !source_draws_match(&invalid, schema.into_iter()),
                "{invalid}"
            );
        }
    }
}
