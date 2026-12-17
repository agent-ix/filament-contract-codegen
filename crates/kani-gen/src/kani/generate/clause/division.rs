//! V2 clause native term lowering, including checked plain-i128 division.

use super::*;

pub(super) fn native_term(
    term: &ClauseTerm,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
) -> Option<NativeTerm> {
    match term {
        ClauseTerm::Binder { binder } => scope
            .iter()
            .rev()
            .find_map(|(bound, value)| (bound == binder).then(|| value.clone())),
        ClauseTerm::Let {
            binder,
            value,
            body,
        } => {
            let value = native_term(value, bindings, scope, arithmetic, overflow, view, clause)?;
            let mut inner = scope.to_vec();
            inner.push((*binder, value));
            native_term(body, bindings, &inner, arithmetic, overflow, view, clause)
        }
        ClauseTerm::If {
            condition,
            then,
            other,
        } => {
            let selector = native_term(
                condition, bindings, scope, arithmetic, overflow, view, clause,
            )?
            .clone_boolean()?;
            let first_then = arithmetic.len();
            let then = native_term(then, bindings, scope, arithmetic, overflow, view, clause)?;
            let first_other = arithmetic.len();
            let other = native_term(other, bindings, scope, arithmetic, overflow, view, clause)?;
            for probe in &mut arithmetic[first_then..first_other] {
                probe.guard = format!("({}) && ({selector})", probe.guard);
            }
            for probe in &mut arithmetic[first_other..] {
                probe.guard = format!("({}) && !({selector})", probe.guard);
            }
            // The expectation is an expression text that may hold no block, so the selection is a
            // `match` over the condition.
            select_native(
                format!("match {selector}"),
                [("true".to_owned(), then), ("false".to_owned(), other)],
            )
        }
        ClauseTerm::Case { scrutinee, arms } => {
            let selector = bindings
                .iter()
                .find(|binding| {
                    binding.side == ClauseInputSide::Parameter && binding.name == scrutinee.name
                })?
                .symbolic;
            let mut selected = Vec::with_capacity(arms.len());
            for (member, arm) in arms.iter().enumerate() {
                let first = arithmetic.len();
                let value = native_term(arm, bindings, scope, arithmetic, overflow, view, clause)?;
                for probe in &mut arithmetic[first..] {
                    probe.guard = format!("({}) && ({selector} == {member}_i64)", probe.guard);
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
            if let Some(division) = lower(
                identity,
                arguments,
                *result_bound,
                bindings,
                scope,
                arithmetic,
                overflow,
                view,
                clause,
            ) {
                return Some(division);
            }
            if identity == "filament.op.numeric.narrow" {
                let literal = crate::oracle::clause::admitted_literal_narrow(term)?;
                return native_term(literal, bindings, scope, arithmetic, overflow, view, clause);
            }
            if let [left, right] = arguments.as_slice() {
                let gate = match identity.as_str() {
                    "filament.op.boolean.and" | "filament.op.boolean.implies" => Some(false),
                    "filament.op.boolean.or" => Some(true),
                    _ => None,
                };
                if let Some(invert) = gate {
                    let left =
                        native_term(left, bindings, scope, arithmetic, overflow, view, clause)?
                            .clone_boolean()?;
                    let first_right = arithmetic.len();
                    let right =
                        native_term(right, bindings, scope, arithmetic, overflow, view, clause)?
                            .clone_boolean()?;
                    let condition = if invert {
                        format!("!({left})")
                    } else {
                        left.clone()
                    };
                    for probe in &mut arithmetic[first_right..] {
                        probe.guard = format!("({}) && ({condition})", probe.guard);
                    }
                    let expression = match identity.as_str() {
                        "filament.op.boolean.and" => format!("({left} && {right})"),
                        "filament.op.boolean.or" => format!("({left} || {right})"),
                        "filament.op.boolean.implies" => format!("(!{left} || {right})"),
                        _ => return None,
                    };
                    return Some(NativeTerm::Boolean(expression));
                }
            }
            let values = arguments
                .iter()
                .map(|argument| {
                    native_term(
                        argument, bindings, scope, arithmetic, overflow, view, clause,
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            match (identity.as_str(), values.as_slice()) {
                ("filament.op.boolean.not", [value]) => Some(NativeTerm::Boolean(format!(
                    "(!{})",
                    value.clone_boolean()?
                ))),
                ("filament.op.boolean.and", [left, right]) => Some(NativeTerm::Boolean(format!(
                    "({} && {})",
                    left.clone_boolean()?,
                    right.clone_boolean()?
                ))),
                ("filament.op.boolean.or", [left, right]) => Some(NativeTerm::Boolean(format!(
                    "({} || {})",
                    left.clone_boolean()?,
                    right.clone_boolean()?
                ))),
                ("filament.op.boolean.implies", [left, right]) => Some(NativeTerm::Boolean(
                    format!("(!{} || {})", left.clone_boolean()?, right.clone_boolean()?),
                )),
                ("filament.op.integer.negate", [value]) => {
                    let (expression, lower, upper, small) = value.clone_integer()?;
                    let operand_bounds = vec![(lower, upper)];
                    let expected = format!("(-{expression})");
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
                    let small_expression =
                        if i64::try_from(lower).is_ok() && i64::try_from(upper).is_ok() {
                            small.as_ref().map(|value| format!("(-{value})"))
                        } else {
                            None
                        };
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
                        small_expression,
                    })
                }
                (
                    "filament.op.integer.add"
                    | "filament.op.integer.sub"
                    | "filament.op.integer.mul",
                    [left, right],
                ) => {
                    let (a, al, ah, a_small) = left.clone_integer()?;
                    let (b, bl, bh, b_small) = right.clone_integer()?;
                    let (operator, operation, capacity) = match identity.as_str() {
                        "filament.op.integer.add" => {
                            let Some(bounds) = al.checked_add(bl).zip(ah.checked_add(bh)) else {
                                *overflow = Some(identity.clone());
                                return None;
                            };
                            ("+", "Add", bounds)
                        }
                        "filament.op.integer.sub" => {
                            let Some(bounds) = al.checked_sub(bh).zip(ah.checked_sub(bl)) else {
                                *overflow = Some(identity.clone());
                                return None;
                            };
                            ("-", "Subtract", bounds)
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
                            let corners = [corners.0 .0, corners.0 .1, corners.1 .0, corners.1 .1];
                            (
                                "*",
                                "Multiply",
                                (*corners.iter().min()?, *corners.iter().max()?),
                            )
                        }
                        _ => return None,
                    };
                    let bounds = result_bound.map_or(capacity, |(minimum, maximum)| {
                        (capacity.0.max(minimum), capacity.1.min(maximum))
                    });
                    if bounds.0 > bounds.1 {
                        return None;
                    }
                    let expected = format!("({a} {operator} {b})");
                    let small_expression =
                        if i64::try_from(bounds.0).is_ok() && i64::try_from(bounds.1).is_ok() {
                            a_small
                                .as_ref()
                                .zip(b_small.as_ref())
                                .map(|(a, b)| format!("({a} {operator} {b})"))
                        } else {
                            None
                        };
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
                        small_expression,
                    })
                }
                (
                    "filament.op.integer.lt"
                    | "filament.op.integer.le"
                    | "filament.op.integer.gt"
                    | "filament.op.integer.ge",
                    [left, right],
                ) => {
                    let (a, _, _, _) = left.clone_integer()?;
                    let (b, _, _, _) = right.clone_integer()?;
                    let operator = match identity.as_str() {
                        "filament.op.integer.lt" => "<",
                        "filament.op.integer.le" => "<=",
                        "filament.op.integer.gt" => ">",
                        "filament.op.integer.ge" => ">=",
                        _ => return None,
                    };
                    Some(NativeTerm::Boolean(format!("({a} {operator} {b})")))
                }
                ("filament.op.integer.eq" | "filament.op.integer.ne", [left, right]) => {
                    let (a, _, _, _) = left.clone_integer()?;
                    let (b, _, _, _) = right.clone_integer()?;
                    let operator = if identity == "filament.op.integer.eq" {
                        "=="
                    } else {
                        "!="
                    };
                    Some(NativeTerm::Boolean(format!("({a} {operator} {b})")))
                }
                _ => None,
            }
        }
    }
}

fn lower(
    identity: &str,
    arguments: &[ClauseTerm],
    result_bound: Option<(i128, i128)>,
    bindings: &[NativeBinding<'_>],
    scope: &[(usize, NativeTerm)],
    arithmetic: &mut Vec<ArithmeticProbe>,
    overflow: &mut Option<String>,
    view: Option<&ClauseGraphView<'_>>,
    clause: Option<&CheckedNodeId>,
) -> Option<NativeTerm> {
    let operation = match identity {
        "filament.op.integer.div" => "div",
        "filament.op.integer.rem" => "rem",
        "filament.op.integer.mod" => "mod",
        _ => return None,
    };
    let (view, clause) = (view?, clause?);
    let (_, _, _, profile) = super::clause_operation_features(clause, view)
        .ok()?
        .into_iter()
        .find(|(operation_id, _, _, _)| operation_id == identity)?;
    let profile = match profile? {
        "truncating" => filament_exact::DivisionProfile::Truncating,
        "floor" => filament_exact::DivisionProfile::Floor,
        "euclidean" => filament_exact::DivisionProfile::Euclidean,
        _ => return None,
    };
    let [left, right] = arguments else {
        return None;
    };
    let left = native_term(
        left,
        bindings,
        scope,
        arithmetic,
        overflow,
        Some(view),
        Some(clause),
    )?
    .clone_integer()?;
    let right = native_term(
        right,
        bindings,
        scope,
        arithmetic,
        overflow,
        Some(view),
        Some(clause),
    )?
    .clone_integer()?;
    let (a, a_low, a_high, _) = left;
    let (b, b_low, b_high, _) = right;

    // Keep a typed refusal when the checked input range allows zero. The current term model does
    // not carry path-sensitive divisor refinements into this arithmetic expression.
    if b_low <= 0 && b_high >= 0 {
        return None;
    }
    if a_low <= i128::MIN && i128::MIN <= a_high && b_low <= -1 && -1 <= b_high {
        return None;
    }
    let q = format!("({a} / {b})");
    let r = format!("({a} % {b})");
    let expression = match (operation, profile) {
        ("div", filament_exact::DivisionProfile::Truncating) => q.clone(),
        ("div", filament_exact::DivisionProfile::Floor) => {
            format!("if {r} != 0 && (({a} < 0) != ({b} < 0)) {{ {q} - 1 }} else {{ {q} }}")
        }
        ("div", filament_exact::DivisionProfile::Euclidean) => {
            format!("if {r} < 0 {{ {q} - if {b} < 0 {{ -1 }} else {{ 1 }} }} else {{ {q} }}")
        }
        ("rem", filament_exact::DivisionProfile::Truncating) => r.clone(),
        ("rem", filament_exact::DivisionProfile::Floor) => {
            format!("if {r} != 0 && (({a} < 0) != ({b} < 0)) {{ {r} + {b} }} else {{ {r} }}")
        }
        ("rem", filament_exact::DivisionProfile::Euclidean)
        | ("mod", filament_exact::DivisionProfile::Euclidean) => {
            format!("if {r} < 0 {{ {r} + ({b}).abs() }} else {{ {r} }}")
        }
        _ => return None,
    };
    let max_a = a_low.checked_abs()?.max(a_high.checked_abs()?);
    let max_b = b_low.checked_abs()?.max(b_high.checked_abs()?);
    let reach = max_b.checked_sub(1)?;
    let capacity = if operation == "div" {
        (-max_a, max_a)
    } else if operation == "rem" && profile != filament_exact::DivisionProfile::Euclidean {
        (-reach, reach)
    } else {
        (0, reach)
    };
    let (lower, upper) = result_bound.map_or(capacity, |(low, high)| {
        (capacity.0.max(low), capacity.1.min(high))
    });
    if lower > upper {
        return None;
    }
    arithmetic.push(ArithmeticProbe {
        operation_identity: identity.to_owned(),
        operation: if operation == "div" {
            "Divide"
        } else if operation == "rem" {
            "Remainder"
        } else {
            "Modulo"
        },
        expected: expression.clone(),
        operand_bounds: vec![(a_low, a_high), (b_low, b_high)],
        semantic_domain: result_bound,
        guard: "true".to_owned(),
    });
    let _ = DEFINED_PROBE;
    Some(NativeTerm::Integer {
        expression,
        lower,
        upper,
        small_expression: None,
    })
}
