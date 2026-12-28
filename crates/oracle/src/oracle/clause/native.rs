// SPDX-License-Identifier: AGPL-3.0-or-later
//! Kernel admission and rendering policy for the shared checked clause plan.

use filament_exact::{NativeIntegerInterval, NativeIntegerOperation, NativeIntegerPlan};

use super::{
    EqualityOperandKind, ExactScalarOperation, NativeClauseCapabilityReason, Step, StepTerm,
    V2ClauseRefusal,
};
use crate::core::native_integer::{NativeIntegerOperationDecision, NativeIntegerSelection};
use crate::oracle::operator_catalog::IntegerOperator;
use filament_contract_model::CheckedNodeId;
use filament_exact::{DivisionMember, IntegerDomain, OrderingOperator};

fn refusal(
    plan: &[Step],
    node_id: &CheckedNodeId,
    step: usize,
    reason: NativeClauseCapabilityReason,
) -> V2ClauseRefusal {
    V2ClauseRefusal::NativeCapability {
        node_id: node_id.clone(),
        step,
        reason,
        operands: Vec::new(),
        operation_identity: plan.get(step).and_then(|step| match &step.term {
            StepTerm::Operation { identity, .. } => Some(identity.clone()),
            _ => None,
        }),
    }
}

fn interval_source(interval: NativeIntegerInterval) -> String {
    format!(
        "nx::NativeIntegerInterval::new({}, {}).map_err(OracleStop::NativeAdmission)?",
        crate::core::rust_literal::i128_literal(interval.lower()),
        crate::core::rust_literal::i128_literal(interval.upper())
    )
}

pub(super) fn helpers(
    plan: &[Step],
    node_id: &CheckedNodeId,
    value_clause: bool,
) -> Result<(String, NativeIntegerSelection), V2ClauseRefusal> {
    let booleans = plan
        .iter()
        .enumerate()
        .filter_map(|(index, step)| match &step.term {
            StepTerm::Operation {
                identity,
                operation:
                    operation @ (ExactScalarOperation::Boolean { .. }
                    | ExactScalarOperation::Equality {
                        operands: EqualityOperandKind::Boolean,
                        ..
                    }),
                ..
            } => Some((format!("scalar_{index}"), identity.clone(), operation)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut source =
        crate::oracle::scalar::render::render_clause_native_operation_helpers(&booleans)
            .map_err(|_| V2ClauseRefusal::Render)?;
    source.push_str("\nuse filament_exact as nx;\n");
    let mut selected = NativeIntegerSelection::new();
    let mut ranges = Vec::<Option<NativeIntegerInterval>>::with_capacity(plan.len());
    for (index, step) in plan.iter().enumerate() {
        let range = match &step.term {
            StepTerm::Boolean(_)
            | StepTerm::DecimalLiteral { .. }
            | StepTerm::DecimalInput { .. }
            | StepTerm::DecimalArithmetic { .. }
            | StepTerm::DecimalEquality { .. } => None,
            // The primary clause renderer emits this as an owner-carrying typed stop; it has no
            // completed integer interval to admit into the kernel plan.
            StepTerm::RecursionBound { .. } => None,
            StepTerm::Integer(value) => {
                let value = value.parse::<i128>().map_err(|_| {
                    refusal(
                        plan,
                        node_id,
                        index,
                        NativeClauseCapabilityReason::EndpointNotRepresentable,
                    )
                })?;
                Some(
                    NativeIntegerInterval::new(value, value)
                        .map_err(|_| V2ClauseRefusal::Render)?,
                )
            }
            StepTerm::Input(input) if input.boolean => None,
            StepTerm::Input(input) => Some(
                NativeIntegerInterval::new(input.lower, input.upper)
                    .map_err(|_| V2ClauseRefusal::Render)?,
            ),
            StepTerm::OptionValue { payload, .. } if payload.boolean => None,
            StepTerm::OptionValue { payload, .. } => Some(
                NativeIntegerInterval::new(payload.lower, payload.upper)
                    .map_err(|_| V2ClauseRefusal::Render)?,
            ),
            StepTerm::Binder { source, .. } => ranges.get(*source).copied().flatten(),
            StepTerm::IntegerConversion { operand, target } => {
                let operand = ranges
                    .get(*operand)
                    .copied()
                    .flatten()
                    .ok_or(V2ClauseRefusal::Render)?;
                let (lower, upper) =
                    super::conversion_range((operand.lower(), operand.upper()), *target);
                Some(
                    NativeIntegerInterval::new(lower, upper)
                        .map_err(|_| V2ClauseRefusal::Render)?,
                )
            }
            StepTerm::Let { body, .. } => ranges.get(*body).copied().flatten(),
            StepTerm::If { then, other, .. } => hull(&[
                ranges.get(*then).copied().flatten(),
                ranges.get(*other).copied().flatten(),
            ]),
            StepTerm::Case { arms, .. } => hull(
                &arms
                    .iter()
                    .map(|arm| ranges.get(*arm).copied().flatten())
                    .collect::<Vec<_>>(),
            ),
            StepTerm::Operation {
                identity,
                operation,
                arguments,
            } => {
                let operand = |position| {
                    arguments
                        .get(position)
                        .and_then(|child| ranges.get(*child))
                        .copied()
                        .flatten()
                        .ok_or(V2ClauseRefusal::Render)
                };
                match operation {
                    ExactScalarOperation::Boolean { .. }
                    | ExactScalarOperation::Equality {
                        operands: EqualityOperandKind::Boolean,
                        ..
                    } => None,
                    ExactScalarOperation::Equality {
                        operator,
                        operands: EqualityOperandKind::Integer,
                    } if value_clause
                        || arguments.iter().any(|argument| {
                            matches!(
                                plan.get(*argument).map(|step| &step.term),
                                Some(StepTerm::IntegerConversion { .. })
                            )
                        }) =>
                    {
                        let equal = matches!(
                            operator,
                            filament_semantic_value::declaration::EqualityOperator::Equal
                        );
                        let operands = vec![operand(0)?.into(), operand(1)?.into()];
                        selected.operations.push(NativeIntegerOperationDecision {
                            node_id: node_id.clone(),
                            step: index,
                            operation_identity: identity.clone(),
                            operands,
                            capacity: None,
                            semantic_domain: None,
                            division_profile: None,
                        });
                        source.push_str(&format!("\n/// `{identity}`.\npub fn scalar_{index}(left: &nx::NativeInteger, right: &nx::NativeInteger, bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<rt::Outcome<bool>, OracleStop> {{\n    Ok(match nx::evaluate_native_integer_equality(*left, *right, bounds) {{\n        rt::Outcome::Completed(related) => rt::Outcome::Completed(related == {equal}),\n        outcome => outcome,\n    }})\n}}\n"));
                        None
                    }
                    ExactScalarOperation::Ordering { operator, .. } => {
                        let operator = match operator {
                            OrderingOperator::Less => "Less",
                            OrderingOperator::LessOrEqual => "LessOrEqual",
                            OrderingOperator::Greater => "Greater",
                            OrderingOperator::GreaterOrEqual => "GreaterOrEqual",
                        };
                        let operands = vec![operand(0)?.into(), operand(1)?.into()];
                        selected.operations.push(NativeIntegerOperationDecision {
                            node_id: node_id.clone(),
                            step: index,
                            operation_identity: identity.clone(),
                            operands,
                            capacity: None,
                            semantic_domain: None,
                            division_profile: None,
                        });
                        source.push_str(&format!("\n/// `{identity}`.\npub fn scalar_{index}(left: &nx::NativeInteger, right: &nx::NativeInteger, bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<rt::Outcome<bool>, OracleStop> {{\n    Ok(nx::evaluate_native_integer_ordering(nx::OrderingOperator::{operator}, *left, *right, bounds))\n}}\n"));
                        None
                    }
                    ExactScalarOperation::IntegerDivision { profile, domain } => {
                        let dividend = operand(0)?;
                        let divisor = operand(1)?;
                        let domain = match domain {
                            IntegerDomain::Mathematical => None,
                            IntegerDomain::Bounded(domain) => {
                                Some(NativeIntegerInterval::try_from(domain).map_err(|_| {
                                    refusal(
                                        plan,
                                        node_id,
                                        index,
                                        NativeClauseCapabilityReason::EndpointNotRepresentable,
                                    )
                                })?)
                            }
                        };
                        let operation = NativeIntegerOperation::Divide {
                            profile: *profile,
                            member: DivisionMember::Quotient,
                            dividend,
                            divisor,
                        };
                        let operands = vec![dividend.into(), divisor.into()];
                        let admitted = NativeIntegerPlan::new(operation, domain).map_err(|_| {
                            let mut reason = refusal(
                                plan,
                                node_id,
                                index,
                                NativeClauseCapabilityReason::CapacityExceeded,
                            );
                            if let V2ClauseRefusal::NativeCapability {
                                operands: refused, ..
                            } = &mut reason
                            {
                                *refused = operands.clone();
                            }
                            reason
                        })?;
                        let capacity = admitted.capacity();
                        selected.operations.push(NativeIntegerOperationDecision {
                            node_id: node_id.clone(),
                            step: index,
                            operation_identity: identity.clone(),
                            operands,
                            capacity: Some(capacity.into()),
                            semantic_domain: domain.map(Into::into),
                            division_profile: Some(profile.definition_identity().to_owned()),
                        });
                        let (dividend, divisor) =
                            (interval_source(dividend), interval_source(divisor));
                        let domain_source = domain.map_or_else(
                            || "None".to_owned(),
                            |value| format!("Some({})", interval_source(value)),
                        );
                        source.push_str(&format!("\n/// `{identity}`.\npub fn scalar_{index}(left: &nx::NativeInteger, right: &nx::NativeInteger, bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<rt::Outcome<nx::NativeInteger>, OracleStop> {{\n    let operation = nx::NativeIntegerOperation::Divide {{ profile: nx::DivisionProfile::{profile:?}, member: nx::DivisionMember::Quotient, dividend: {dividend}, divisor: {divisor} }};\n    let plan = nx::NativeIntegerPlan::new(operation, {domain_source}).map_err(OracleStop::NativeAdmission)?;\n    let admitted = plan.admit(nx::NativeIntegerOperands::Binary {{ left: *left, right: *right }}).map_err(OracleStop::NativeAdmission)?;\n    Ok(nx::evaluate_native_integer_arithmetic(admitted, bounds, storage))\n}}\n"));
                        Some(completed_interval(capacity, domain))
                    }
                    ExactScalarOperation::IntegerArithmetic { operator, domain } => {
                        let left = operand(0)?;
                        let left_source = interval_source(left);
                        let (native, native_source, parameters, payloads) = match operator {
                            IntegerOperator::Negate => (
                                NativeIntegerOperation::Negate { operand: left },
                                format!(
                                    "nx::NativeIntegerOperation::Negate {{ operand: {left_source} }}"
                                ),
                                "operand: &nx::NativeInteger",
                                "nx::NativeIntegerOperands::Unary { operand: *operand }",
                            ),
                            operator => {
                                let right = operand(1)?;
                                let (native, variant) = match operator {
                                    IntegerOperator::Add => {
                                        (NativeIntegerOperation::Add { left, right }, "Add")
                                    }
                                    IntegerOperator::Subtract => (
                                        NativeIntegerOperation::Subtract { left, right },
                                        "Subtract",
                                    ),
                                    IntegerOperator::Multiply => (
                                        NativeIntegerOperation::Multiply { left, right },
                                        "Multiply",
                                    ),
                                    _ => {
                                        return Err(refusal(
                                            plan,
                                            node_id,
                                            index,
                                            NativeClauseCapabilityReason::UnsupportedOperation,
                                        ));
                                    }
                                };
                                (
                                    native,
                                    format!(
                                        "nx::NativeIntegerOperation::{variant} {{ left: {left_source}, right: {} }}",
                                        interval_source(right)
                                    ),
                                    "left: &nx::NativeInteger, right: &nx::NativeInteger",
                                    "nx::NativeIntegerOperands::Binary { left: *left, right: *right }",
                                )
                            }
                        };
                        let domain = match domain {
                            IntegerDomain::Mathematical => None,
                            IntegerDomain::Bounded(interval) => {
                                Some(NativeIntegerInterval::try_from(interval).map_err(|_| {
                                    refusal(
                                        plan,
                                        node_id,
                                        index,
                                        NativeClauseCapabilityReason::EndpointNotRepresentable,
                                    )
                                })?)
                            }
                        };
                        let operands = if *operator == IntegerOperator::Negate {
                            vec![left.into()]
                        } else {
                            vec![left.into(), operand(1)?.into()]
                        };
                        let admitted = NativeIntegerPlan::new(native, domain).map_err(|_| {
                            let mut error = refusal(
                                plan,
                                node_id,
                                index,
                                NativeClauseCapabilityReason::CapacityExceeded,
                            );
                            if let V2ClauseRefusal::NativeCapability {
                                operands: refused, ..
                            } = &mut error
                            {
                                *refused = operands.clone();
                            }
                            error
                        })?;
                        selected.operations.push(NativeIntegerOperationDecision {
                            node_id: node_id.clone(),
                            step: index,
                            operation_identity: identity.clone(),
                            operands,
                            capacity: Some(admitted.capacity().into()),
                            semantic_domain: domain.map(Into::into),
                            division_profile: None,
                        });
                        let domain_source = domain.map_or_else(
                            || "None".to_owned(),
                            |value| format!("Some({})", interval_source(value)),
                        );
                        source.push_str(&format!("\n/// `{identity}` with kernel-admitted complete interval capacity.\npub fn scalar_{index}({parameters}, bounds: &rt::Bounds, storage: &rt::StorageBudget) -> Result<rt::Outcome<nx::NativeInteger>, OracleStop> {{\n    let plan = nx::NativeIntegerPlan::new({native_source}, {domain_source}).map_err(OracleStop::NativeAdmission)?;\n    let operation = plan.admit({payloads}).map_err(OracleStop::NativeAdmission)?;\n    Ok(nx::evaluate_native_integer_arithmetic(operation, bounds, storage))\n}}\n"));
                        // Following nodes can only execute after a successful semantic-domain
                        // check. A disjoint domain has no successful value; retain the whole
                        // capacity conservatively rather than inventing a narrowed population.
                        let capacity = admitted.capacity();
                        Some(completed_interval(capacity, domain))
                    }
                    _ => {
                        return Err(refusal(
                            plan,
                            node_id,
                            index,
                            NativeClauseCapabilityReason::UnsupportedOperation,
                        ));
                    }
                }
            }
        };
        ranges.push(range);
    }
    source.push_str(&selected.annotation().ok_or(V2ClauseRefusal::Render)?);
    Ok((source, selected))
}

/// The smallest interval holding every branch interval, or `None` when a branch has none (a Boolean).
fn hull(branches: &[Option<NativeIntegerInterval>]) -> Option<NativeIntegerInterval> {
    let mut lower = i128::MAX;
    let mut upper = i128::MIN;
    for branch in branches {
        let branch = (*branch)?;
        lower = lower.min(branch.lower());
        upper = upper.max(branch.upper());
    }
    NativeIntegerInterval::new(lower, upper).ok()
}

// Only values that completed the real prior semantic-domain check reach the next
// operation. Empty successful populations conservatively retain the full image.
fn completed_interval(
    capacity: NativeIntegerInterval,
    domain: Option<NativeIntegerInterval>,
) -> NativeIntegerInterval {
    if let Some(domain) = domain {
        NativeIntegerInterval::new(
            capacity.lower().max(domain.lower()),
            capacity.upper().min(domain.upper()),
        )
        .unwrap_or(capacity)
    } else {
        capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_exact::{
        evaluate_native_integer_arithmetic, Bounds, Cancel, NativeInteger, NativeIntegerOperands,
        Outcome, Refusal, SemanticStop, Stop, StorageBudget, StorageClass, ValueLimits,
    };
    use ix_trace_rs::trace;

    fn interval(lower: i128, upper: i128) -> NativeIntegerInterval {
        NativeIntegerInterval::new(lower, upper).unwrap()
    }

    fn limits() -> ValueLimits {
        ValueLimits {
            integer_bits: 10000,
            decimal_digits: 10000,
            scale_expansion: 10000,
            text_input_bytes: 10000,
            text_scalars: 10000,
            normalized_scalars: 10000,
            unit_edges: 10000,
            value_occurrences: 10000,
        }
    }

    #[trace("FR-015-AC-125")]
    #[test]
    fn completed_prefix_bounds_preserve_the_original_semantic_refusal() {
        let maximum = i128::from(i32::MAX);
        let domain = interval(0, maximum);
        let add = NativeIntegerPlan::new(
            NativeIntegerOperation::Add {
                left: domain,
                right: interval(1, 1),
            },
            Some(domain),
        )
        .unwrap();
        assert_eq!(
            (add.capacity().lower(), add.capacity().upper()),
            (1, maximum + 1)
        );
        let completed = completed_interval(add.capacity(), Some(domain));
        assert_eq!((completed.lower(), completed.upper()), (1, maximum));
        let multiply = NativeIntegerPlan::new(
            NativeIntegerOperation::Multiply {
                left: completed,
                right: interval(0, 0),
            },
            None,
        )
        .unwrap();
        let bounds = Bounds::new(limits(), Cancel::new());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let stopped = evaluate_native_integer_arithmetic(
            add.admit(NativeIntegerOperands::Binary {
                left: NativeInteger::new(maximum),
                right: NativeInteger::new(1),
            })
            .unwrap(),
            &bounds,
            &storage,
        );
        assert!(matches!(
            stopped,
            Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(
                Refusal::IntegerOutOfDomain { .. }
            )))
        ));
        let bounds = Bounds::new(limits(), Cancel::new());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let Outcome::Completed(value) = evaluate_native_integer_arithmetic(
            add.admit(NativeIntegerOperands::Binary {
                left: NativeInteger::new(maximum - 1),
                right: NativeInteger::new(1),
            })
            .unwrap(),
            &bounds,
            &storage,
        ) else {
            panic!("the original in-domain prefix completes");
        };
        let outcome = evaluate_native_integer_arithmetic(
            multiply
                .admit(NativeIntegerOperands::Binary {
                    left: value,
                    right: NativeInteger::new(0),
                })
                .unwrap(),
            &bounds,
            &storage,
        );
        assert_eq!(outcome, Outcome::Completed(NativeInteger::new(0)));
    }

    #[trace("FR-015-AC-125")]
    #[test]
    fn a_fitting_semantic_result_or_zero_product_cannot_repair_multiply_capacity() {
        let wide = interval(i128::from(i32::MAX) + 1, i128::from(i32::MAX) + 1);
        assert!(NativeIntegerPlan::new(
            NativeIntegerOperation::Multiply {
                left: wide,
                right: interval(0, 0),
            },
            Some(interval(0, 0))
        )
        .is_err());
        // A wholly disjoint semantic result has no completed population. Keeping
        // the full conservative image avoids manufacturing a native capability.
        assert_eq!(completed_interval(wide, Some(interval(0, 0))), wide);
    }
}
