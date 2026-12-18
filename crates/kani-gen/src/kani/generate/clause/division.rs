//! V2 clause machine lowering. Unproved division-family nodes decline this route.

use super::*;
use crate::kani::generate::agreement;
use crate::kani::generate::enum_value::EnumRustAdapter;
use ix_trace_rs::implements;

#[implements("FR-015-AC-182", "FR-015-AC-190")]
pub(super) fn native_term(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
    helpers: &mut FunctionHelpers,
) -> Option<NativeTerm> {
    visit(
        term, bindings, scope, arithmetic, overflow, view, clause, helpers,
    )
}

fn visit(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
    helpers: &mut FunctionHelpers,
) -> Option<NativeTerm> {
    match term {
        ClauseTerm::IntegerDivision { .. } => None,
        ClauseTerm::RecursionBound {
            function_name,
            result_boolean,
            return_bound,
            ..
        } => {
            let message = format!("bounded recursion expansion for {function_name} is unreachable");
            let expression = format!("unreachable!({message:?})");
            if *result_boolean {
                Some(NativeTerm::Boolean(expression))
            } else {
                let (lower, upper) = return_bound.as_ref()?;
                Some(NativeTerm::Integer {
                    expression,
                    lower: *lower,
                    upper: *upper,
                    small_expression: None,
                })
            }
        }
        ClauseTerm::FunctionCall {
            call_node_id,
            function_node_id,
            function_package_id,
            function_name,
            helper_name,
            parameters,
            result_boolean,
            return_bound,
            body,
            recursion,
            arguments,
        } => {
            let actuals = arguments
                .iter()
                .map(|argument| {
                    visit(
                        argument, bindings, scope, arithmetic, overflow, view, clause, helpers,
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            let function_identity = (function_package_id.clone(), function_node_id.clone());
            if body.is_none() {
                let recursion = (*recursion)?;
                let measure_name = &parameters.get(recursion.measure_parameter)?.0;
                let before = bindings
                    .iter()
                    .find(|binding| binding.name == measure_name)?
                    .symbolic;
                let locals = actuals
                    .iter()
                    .zip(parameters)
                    .enumerate()
                    .map(|(index, (actual, (_, boolean, _, _)))| {
                        let expression = if *boolean {
                            actual.clone_boolean()?
                        } else {
                            actual.clone_integer()?.0
                        };
                        Some((format!("__fsl_recursive_arg_{index}"), expression, *boolean))
                    })
                    .collect::<Option<Vec<_>>>()?;
                let next = locals.get(recursion.measure_parameter)?.0.as_str();
                let mut block = String::from("{\n");
                for (name, expression, boolean) in &locals {
                    block.push_str(&format!(
                        "    let {name}: {} = {expression};\n",
                        if *boolean { "bool" } else { "i128" }
                    ));
                }
                block.push_str(&format!(
                    "    assert!({next} < {before}, \"function {function_name} decreases on every recursive edge\");\n    {helper_name}({})\n}}",
                    locals.iter().map(|(name, _, _)| name.as_str()).collect::<Vec<_>>().join(", ")
                ));
                return if *result_boolean {
                    Some(NativeTerm::Boolean(block))
                } else {
                    let (lower, upper) = helpers.integer_bounds.get(&function_identity)?;
                    Some(NativeTerm::Integer {
                        expression: block,
                        lower: *lower,
                        upper: *upper,
                        small_expression: None,
                    })
                };
            }
            if !helpers.source.contains_key(&function_identity) {
                if let Some(bounds) = return_bound {
                    helpers
                        .integer_bounds
                        .insert(function_identity.clone(), *bounds);
                }
                if let Some(recursion) = recursion {
                    let unwind = recursion.maximum.checked_add(1)?;
                    if unwind > crate::kani::generate::outcome::MAX_OBLIGATION_UNWIND {
                        return None;
                    }
                    helpers.recursion_unwind = Some(
                        helpers
                            .recursion_unwind
                            .map_or(unwind, |current| current.max(unwind)),
                    );
                    // Reserve the exact identity before visiting its body so the self-call emits
                    // a recursive Rust call instead of recursively regenerating this helper.
                    helpers.source.insert(
                        function_identity.clone(),
                        (helper_name.clone(), String::new()),
                    );
                }
                let parameter_names = parameters
                    .iter()
                    .enumerate()
                    .map(|(index, _)| format!("__fsl_arg_{index}"))
                    .collect::<Vec<_>>();
                let function_bindings = parameters
                    .iter()
                    .zip(&parameter_names)
                    .map(|((name, _, _, _), symbolic)| NativeBinding::parameter(name, symbolic))
                    .collect::<Vec<_>>();
                let mut function_arithmetic = Vec::new();
                let mut function_overflow = None;
                let body_value = visit(
                    body.as_deref()?,
                    &function_bindings,
                    &[],
                    &mut function_arithmetic,
                    &mut function_overflow,
                    view,
                    clause,
                    helpers,
                )?;
                if let Some(operation) = function_overflow {
                    *overflow = Some(operation);
                    return None;
                }
                let (return_type, return_expression, bounds) = if *result_boolean {
                    ("bool", body_value.clone_boolean()?, None)
                } else {
                    let (expression, lower, upper, _) = body_value.clone_integer()?;
                    ("i128", expression, Some((lower, upper)))
                };
                let parameter_source = parameters
                    .iter()
                    .zip(&parameter_names)
                    .map(|((_, boolean, _, _), name)| {
                        format!("{name}: {}", if *boolean { "bool" } else { "i128" })
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut checks = String::new();
                for probe in &function_arithmetic {
                    if probe.operation == DEFINED_PROBE {
                        checks.push_str(&format!(
                            "    assert!(!({}) || ({}), \"function {} requires a defined option read\");\n",
                            probe.guard, probe.expected, function_name
                        ));
                    } else if let Some((lower, upper)) = probe.semantic_domain {
                        checks.push_str(&format!(
                            "    assert!(!({}) || (({}) >= {} && ({}) <= {}), \"function {} intermediate is in its declared domain\");\n",
                            probe.guard,
                            probe.expected,
                            crate::core::rust_literal::i128_literal(lower),
                            probe.expected,
                            crate::core::rust_literal::i128_literal(upper),
                            function_name
                        ));
                    }
                }
                let call_locus = call_node_id
                    .as_ref()
                    .map(|id| format!("{id:?}"))
                    .unwrap_or_else(|| "embedded-call".to_owned());
                let source = format!(
                    "// checked function declaration {function_node_id:?}; call occurrence {call_locus}; source name {function_name}\n#[inline(never)]\nfn {helper_name}({parameter_source}) -> {return_type} {{\n{checks}    {return_expression}\n}}\n"
                );
                helpers
                    .source
                    .insert(function_identity.clone(), (helper_name.clone(), source));
                if let Some((lower, upper)) = bounds {
                    helpers
                        .integer_bounds
                        .insert(function_identity.clone(), (lower, upper));
                }
            }
            let argument_source = actuals
                .iter()
                .zip(parameters)
                .map(|(actual, (_, boolean, _, _))| {
                    if *boolean {
                        actual.clone_boolean()
                    } else {
                        actual
                            .clone_integer()
                            .map(|(expression, _, _, _)| expression)
                    }
                })
                .collect::<Option<Vec<_>>>()?
                .join(", ");
            let expression = format!("{helper_name}({argument_source})");
            if *result_boolean {
                Some(NativeTerm::Boolean(expression))
            } else {
                let (lower, upper) = helpers.integer_bounds.get(&function_identity)?;
                Some(NativeTerm::Integer {
                    expression,
                    lower: *lower,
                    upper: *upper,
                    small_expression: None,
                })
            }
        }
        ClauseTerm::Enum { declaration, rank } => {
            use crate::core::ir::clause::ClauseEnumRank;
            let (expression, domain) = match rank {
                ClauseEnumRank::Input(input) => {
                    let binding = bindings.iter().find(|binding| {
                        binding.side == input.side
                            && binding.name == input.name
                            && binding.leaf == input.leaf
                    })?;
                    (binding.symbolic.to_owned(), binding.enumeration?)
                }
                ClauseEnumRank::Member(rank) => (
                    format!("{rank}_i64"),
                    bindings
                        .iter()
                        .filter_map(|binding| binding.enumeration)
                        .find(|domain| domain.declaration() == declaration)?,
                ),
            };
            (domain.declaration() == declaration).then(|| NativeTerm::Enum {
                expression,
                domain: Box::new(domain.clone()),
            })
        }
        ClauseTerm::Binder { binder } => scope
            .iter()
            .rev()
            .find_map(|(bound, value)| (bound == binder).then(|| value.clone())),
        ClauseTerm::Let {
            binder,
            value,
            body,
        } => {
            let value = visit(
                value, bindings, scope, arithmetic, overflow, view, clause, helpers,
            )?;
            let mut inner = scope.to_vec();
            inner.push((*binder, value));
            visit(
                body, bindings, &inner, arithmetic, overflow, view, clause, helpers,
            )
        }
        ClauseTerm::If {
            condition,
            then,
            other,
        } => {
            let selector = visit(
                condition, bindings, scope, arithmetic, overflow, view, clause, helpers,
            )?
            .clone_boolean()?;
            let first_then = arithmetic.len();
            let then = visit(
                then, bindings, scope, arithmetic, overflow, view, clause, helpers,
            )?;
            let first_other = arithmetic.len();
            let other = visit(
                other, bindings, scope, arithmetic, overflow, view, clause, helpers,
            )?;
            for probe in &mut arithmetic[first_then..first_other] {
                probe.guard = format!("({selector}) && ({})", probe.guard);
            }
            for probe in &mut arithmetic[first_other..] {
                probe.guard = format!("!({selector}) && ({})", probe.guard);
            }
            // The expectation is an expression text that may hold no block, so the selection is a
            // `match` over the condition.
            select_native(
                format!("match {selector}"),
                [("true".to_owned(), then), ("false".to_owned(), other)],
            )
        }
        ClauseTerm::Case {
            scrutinee,
            payloads,
            arms,
        } => {
            let selector = bindings
                .iter()
                .find(|binding| {
                    binding.side == scrutinee.side
                        && binding.name == scrutinee.name
                        && binding.leaf == ClauseLeaf::Whole
                })?
                .symbolic;
            let mut selected = Vec::with_capacity(arms.len());
            for (member, arm) in arms.iter().enumerate() {
                let mut arm_scope = scope.to_vec();
                for (binder, input) in arm.binders.iter().zip(&payloads[member]) {
                    let value = visit(
                        &ClauseTerm::Input(input.clone()),
                        bindings,
                        scope,
                        arithmetic,
                        overflow,
                        view,
                        clause,
                        helpers,
                    )?;
                    arm_scope.push((*binder, value));
                }
                let first = arithmetic.len();
                let value = visit(
                    &arm.body, bindings, &arm_scope, arithmetic, overflow, view, clause, helpers,
                )?;
                for probe in &mut arithmetic[first..] {
                    probe.guard = format!("({selector} == {member}_i64) && ({})", probe.guard);
                }
                selected.push((format!("{member}_i64"), value));
            }
            let (last, leading) = selected.split_last()?;
            let mut arms = leading.to_vec();
            arms.push(("_".to_owned(), last.1.clone()));
            select_native_vec(format!("match {selector}"), arms)
        }
        ClauseTerm::Boolean(value) => Some(NativeTerm::Boolean(value.to_string())),
        ClauseTerm::Integer(value) => {
            let parsed = value.parse::<i128>().ok()?;
            Some(NativeTerm::Integer {
                expression: crate::core::rust_literal::i128_literal(parsed),
                lower: parsed,
                upper: parsed,
                small_expression: i64::try_from(parsed)
                    .ok()
                    .map(|value| format!("{value}i64")),
            })
        }
        ClauseTerm::Input(input) => {
            let binding = bindings.iter().find(|binding| {
                binding.side == input.side
                    && binding.name == input.name
                    && binding.leaf == input.leaf
            })?;
            if input.boolean {
                return Some(NativeTerm::Boolean(binding.symbolic.to_owned()));
            }
            if input.lower > input.upper
                || i64::try_from(input.lower).is_err()
                || i64::try_from(input.upper).is_err()
            {
                return None;
            }
            Some(NativeTerm::Integer {
                expression: format!("i128::from({})", binding.symbolic),
                lower: input.lower,
                upper: input.upper,
                small_expression: Some(binding.symbolic.to_owned()),
            })
        }
        ClauseTerm::OptionValue { presence, payload } => {
            let symbolic = |input: &ClauseInput| {
                bindings
                    .iter()
                    .find(|binding| {
                        binding.side == input.side
                            && binding.name == input.name
                            && binding.leaf == input.leaf
                    })
                    .map(|binding| binding.symbolic)
            };
            let presence = symbolic(presence)?;
            let payload_symbol = symbolic(payload)?;
            // The read is defined only where the presence draw is true: a probe whose guard the
            // enclosing short-circuit connectives narrow, as for an arithmetic probe.
            arithmetic.push(ArithmeticProbe {
                operation_identity: OPTION_VALUE.to_owned(),
                operation: DEFINED_PROBE,
                expected: presence.to_owned(),
                operand_bounds: Vec::new(),
                semantic_domain: None,
                guard: "true".to_owned(),
            });
            if payload.boolean {
                Some(NativeTerm::Boolean(payload_symbol.to_owned()))
            } else {
                Some(NativeTerm::Integer {
                    expression: format!("i128::from({payload_symbol})"),
                    lower: payload.lower,
                    upper: payload.upper,
                    small_expression: Some(payload_symbol.to_owned()),
                })
            }
        }

        ClauseTerm::Operation {
            identity,
            arguments,
            result_bound,
        } => {
            if identity == "filament.op.numeric.narrow" {
                if let Some(literal) = crate::oracle::clause::admitted_literal_narrow(term) {
                    return visit(
                        literal, bindings, scope, arithmetic, overflow, view, clause, helpers,
                    );
                }
                if matches!(arguments.as_slice(), [ClauseTerm::Integer(_)]) {
                    return None;
                }
            }
            if let [left, right] = arguments.as_slice() {
                let gate = match identity.as_str() {
                    "filament.op.boolean.and" | "filament.op.boolean.implies" => Some(false),
                    "filament.op.boolean.or" => Some(true),
                    _ => None,
                };
                if let Some(invert) = gate {
                    let left = visit(
                        left, bindings, scope, arithmetic, overflow, view, clause, helpers,
                    )?
                    .clone_boolean()?;
                    let first_right = arithmetic.len();
                    let right = visit(
                        right, bindings, scope, arithmetic, overflow, view, clause, helpers,
                    )?
                    .clone_boolean()?;
                    let condition = if invert {
                        format!("!({left})")
                    } else {
                        left.clone()
                    };
                    for probe in &mut arithmetic[first_right..] {
                        probe.guard = format!("({condition}) && ({})", probe.guard);
                    }
                    let expression = agreement::expression(identity, &[], &left, &right)?;
                    return Some(NativeTerm::Boolean(expression));
                }
            }
            let values = arguments
                .iter()
                .map(|argument| {
                    visit(
                        argument, bindings, scope, arithmetic, overflow, view, clause, helpers,
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            if let [NativeTerm::Enum {
                expression: left,
                domain,
            }, NativeTerm::Enum {
                expression: right,
                domain: right_domain,
            }] = values.as_slice()
            {
                if domain != right_domain {
                    return None;
                }
                let (_, operator, _) = super::super::enum_scalar::OPERATORS
                    .into_iter()
                    .find(|(operator, _, _)| operator == identity)?;
                return domain
                    .compare_ranks(operator, left, right)
                    .ok()
                    .map(NativeTerm::Boolean);
            }
            match (identity.as_str(), values.as_slice()) {
                ("filament.op.numeric.convert", [value @ NativeTerm::Integer { .. }]) => {
                    let (expression, lower, upper, small_expression) = value.clone_integer()?;
                    let expression =
                        agreement::expression(identity, &[(lower, upper)], &expression, "")?;
                    Some(NativeTerm::Integer {
                        expression,
                        lower,
                        upper,
                        small_expression,
                    })
                }
                ("filament.op.numeric.narrow", [value @ NativeTerm::Integer { .. }]) => {
                    let (expression, lower, upper, small_expression) = value.clone_integer()?;
                    let target = (*result_bound)?;
                    let expression = agreement::expression(
                        identity,
                        &[(lower, upper), target],
                        &expression,
                        "",
                    )?;
                    let minimum = crate::core::rust_literal::i128_literal(target.0);
                    let maximum = crate::core::rust_literal::i128_literal(target.1);
                    arithmetic.push(ArithmeticProbe {
                        operation_identity: identity.clone(),
                        operation: DEFINED_PROBE,
                        expected: agreement::inclusive_membership(&expression, &minimum, &maximum),
                        operand_bounds: Vec::new(),
                        semantic_domain: None,
                        guard: "true".to_owned(),
                    });
                    let (lower, upper) =
                        crate::oracle::clause::conversion_range((lower, upper), Some(target));
                    Some(NativeTerm::Integer {
                        expression,
                        lower,
                        upper,
                        small_expression,
                    })
                }
                ("filament.op.boolean.not", [value]) => Some(NativeTerm::Boolean(
                    agreement::expression(identity, &[], &value.clone_boolean()?, "")?,
                )),
                ("filament.op.boolean.eq" | "filament.op.boolean.ne", [left, right]) => {
                    Some(NativeTerm::Boolean(agreement::expression(
                        identity,
                        &[],
                        &left.clone_boolean()?,
                        &right.clone_boolean()?,
                    )?))
                }
                ("filament.op.integer.negate", [value]) => {
                    let (expression, lower, upper, _) = value.clone_integer()?;
                    let operand_bounds = vec![(lower, upper)];
                    let Some((capacity_lower, capacity_upper)) =
                        upper.checked_neg().zip(lower.checked_neg())
                    else {
                        *overflow = Some(identity.clone());
                        return None;
                    };
                    let (lower, upper) = result_bound.map_or(
                        (capacity_lower, capacity_upper),
                        |(minimum, maximum)| {
                            (capacity_lower.max(minimum), capacity_upper.min(maximum))
                        },
                    );
                    if lower > upper {
                        return None;
                    }
                    let expected =
                        agreement::expression(identity, &operand_bounds, &expression, "")?;
                    arithmetic.push(ArithmeticProbe {
                        operation_identity: identity.clone(),
                        operation: "Negate",
                        operand_bounds,
                        expected: expected.clone(),
                        semantic_domain: *result_bound,
                        guard: "true".to_owned(),
                    });
                    Some(NativeTerm::Integer {
                        expression: expected,
                        lower,
                        upper,
                        small_expression: None,
                    })
                }
                (
                    "filament.op.integer.add"
                    | "filament.op.integer.sub"
                    | "filament.op.integer.mul",
                    [left, right],
                ) => {
                    let (a, al, ah, _) = left.clone_integer()?;
                    let (b, bl, bh, _) = right.clone_integer()?;
                    let (operation, capacity) = match identity.as_str() {
                        "filament.op.integer.add" => {
                            let Some(bounds) = al.checked_add(bl).zip(ah.checked_add(bh)) else {
                                *overflow = Some(identity.clone());
                                return None;
                            };
                            ("Add", bounds)
                        }
                        "filament.op.integer.sub" => {
                            let Some(bounds) = al.checked_sub(bh).zip(ah.checked_sub(bl)) else {
                                *overflow = Some(identity.clone());
                                return None;
                            };
                            ("Subtract", bounds)
                        }
                        "filament.op.integer.mul" => {
                            let Some(corners) = al
                                .checked_mul(bl)
                                .zip(al.checked_mul(bh))
                                .zip(ah.checked_mul(bl).zip(ah.checked_mul(bh)))
                            else {
                                *overflow = Some(identity.clone());
                                return None;
                            };
                            let corners = [corners.0.0, corners.0.1, corners.1.0, corners.1.1];
                            ("Multiply", (*corners.iter().min()?, *corners.iter().max()?))
                        }
                        _ => return None,
                    };
                    let bounds = result_bound.map_or(capacity, |(minimum, maximum)| {
                        (capacity.0.max(minimum), capacity.1.min(maximum))
                    });
                    if bounds.0 > bounds.1 {
                        return None;
                    }
                    let expected = agreement::expression(identity, &[(al, ah), (bl, bh)], &a, &b)?;
                    arithmetic.push(ArithmeticProbe {
                        operation_identity: identity.clone(),
                        operation,
                        operand_bounds: vec![(al, ah), (bl, bh)],
                        expected: expected.clone(),
                        semantic_domain: *result_bound,
                        guard: "true".to_owned(),
                    });
                    Some(NativeTerm::Integer {
                        expression: expected,
                        lower: bounds.0,
                        upper: bounds.1,
                        small_expression: None,
                    })
                }
                (
                    "filament.op.integer.lt"
                    | "filament.op.integer.le"
                    | "filament.op.integer.gt"
                    | "filament.op.integer.ge"
                    | "filament.op.integer.eq"
                    | "filament.op.integer.ne",
                    [left, right],
                ) => {
                    let (a, al, ah, _) = left.clone_integer()?;
                    let (b, bl, bh, _) = right.clone_integer()?;
                    Some(NativeTerm::Boolean(agreement::expression(
                        identity,
                        &[(al, ah), (bl, bh)],
                        &a,
                        &b,
                    )?))
                }
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    #[test]
    #[trace("FR-038-AC-4")]
    fn unproved_nested_division_cannot_enter_a_plain_clause() {
        for name in ["div", "rem", "mod"] {
            let apply = |left| ClauseTerm::Operation {
                identity: format!("filament.op.integer.{name}"),
                arguments: vec![left, ClauseTerm::Integer("2".to_owned())],
                result_bound: None,
            };
            let term = apply(apply(ClauseTerm::Integer("-7".to_owned())));
            assert!(
                native_term(
                    &term,
                    &[],
                    &[],
                    &mut Vec::new(),
                    &mut None,
                    None,
                    None,
                    &mut FunctionHelpers::default()
                )
                .is_none()
            );
        }
    }
}
