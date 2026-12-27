//! Scalar division checks the selected oracle against a separate general Exact call.
//! The reference reconstructs the law, member and bounded domain from the lowered claim.
use super::{LoweredScalarClaim, ScalarOperation};
use crate::kani::{
    abi::{i64_literal, KaniPrimitiveType, KaniSolver},
    generate::{
        outcome::{KaniObligationRequest, UnsupportedObligation},
        record::{harness_path, record},
        render,
        spec::{
            Argument, Cover, ExprText, HarnessSpec, Init, LetBinding, LetType, ProofKind, Statement,
        },
    },
    identity::{
        DivisionScalarIdentity, KaniScalarObligationHarness, ScalarObligationArgument,
        ScalarObligationIdentity,
    },
};

fn outcome_mapping(
    operation: ScalarOperation,
    lower: i64,
    upper: i64,
    native: bool,
) -> Result<String, UnsupportedObligation> {
    let call = match operation {
        ScalarOperation::Divide(profile) | ScalarOperation::Remainder(profile) => {
            let member = if matches!(operation, ScalarOperation::Divide(_)) {
                "Quotient"
            } else {
                "Remainder"
            };
            format!(
                "rt::divide(rt::DivisionProfile::{profile:?}, rt::DivisionMember::{member}, &a, &b, &domain, &reference_bounds, &reference_storage)"
            )
        }
        ScalarOperation::Modulo => {
            "rt::modulo(&a, &b, &domain, &reference_bounds, &reference_storage)".to_owned()
        }
        _ => return Err(UnsupportedObligation::RenderFailed),
    };
    let (carrier, equal) = if native {
        ("nx::NativeInteger", "&value.to_integer() == expected")
    } else {
        ("rt::Integer", "value == expected")
    };
    let limits = crate::kani::abi::scalar_limit_fields(&crate::kani::abi::SCALAR_HARNESS_LIMITS)
        .map(|(name, value)| format!("{name}: {value}_u64"))
        .collect::<Vec<_>>()
        .join(", ");
    let lower = i64_literal(lower);
    let upper = i64_literal(upper);
    Ok(format!(
        r#"
fn outcome_agrees<E>(left: i64, right: i64, outcome: &Result<rt::Outcome<{carrier}>, E>) -> bool {{
    let a = rt::Integer::from(left);
    let b = rt::Integer::from(right);
    let reference_bounds = rt::Bounds::new(rt::ValueLimits {{ {limits} }}, rt::Cancel::new());
    let reference_storage = rt::StorageBudget::new(rt::StorageClass::Workspace, {storage_bytes});
    let Ok(interval) = rt::IntegerInterval::construct(rt::Integer::from({lower}), rt::Integer::from({upper}), &reference_bounds, &reference_storage) else {{ return false }};
    let domain = rt::IntegerDomain::Bounded(interval);
    let reference = {call};
    // The proof observes this outcome through its final assertion. Destruction
    // of the reference's retained stop payload is outside that observation.
    #[cfg(kani)]
    let reference = core::mem::ManuallyDrop::new(reference);
    #[cfg(kani)]
    let reference = &*reference;
    #[cfg(not(kani))]
    let reference = &reference;
    match (outcome, reference) {{
        (Ok(rt::Outcome::Completed(value)), rt::Outcome::Completed(expected)) => {equal},
        (Ok(rt::Outcome::Stopped(rt::Stop::Semantic(rt::SemanticStop::Undefined(rt::Undefined::DivisionByZero)))), rt::Outcome::Stopped(rt::Stop::Semantic(rt::SemanticStop::Undefined(rt::Undefined::DivisionByZero)))) => true,
        (Ok(rt::Outcome::Stopped(rt::Stop::Semantic(rt::SemanticStop::Refused(actual)))), rt::Outcome::Stopped(rt::Stop::Semantic(rt::SemanticStop::Refused(expected @ (rt::Refusal::DivisionOutOfDomain {{ .. }} | rt::Refusal::ModuloOutOfDomain {{ .. }}))))) => actual == expected,
        _ => false,
    }}
}}
"#,
        storage_bytes = crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
    ))
}

/// Renders the harness of one lowered division claim.
pub(super) fn render(
    request: &KaniObligationRequest<'_>,
    lowered: &LoweredScalarClaim,
) -> Result<KaniScalarObligationHarness, UnsupportedObligation> {
    let expr = |text: &str| ExprText::new(text.to_owned());
    let binding = |name: &str, ty, init| LetBinding {
        name: name.to_owned(),
        ty,
        mutable: false,
        init,
    };
    let scalar_limits = crate::kani::abi::SCALAR_HARNESS_LIMITS;
    let operation = lowered.operation;
    let native = lowered.native_integer_selection.is_some();
    let mut body = Vec::new();
    for (name, (minimum, maximum)) in operation.operand_names().iter().zip(&lowered.operands) {
        body.push(Statement::Input {
            name: (*name).to_owned(),
            ty: KaniPrimitiveType::I64,
            domain: (i128::from(*minimum), i128::from(*maximum)),
            then: vec![
                binding(
                    &format!("{name}_native"),
                    None,
                    Init::Expression(expr(name)?),
                ),
                binding(
                    name,
                    None,
                    Init::Expression(expr(&if native {
                        format!("nx::NativeInteger::new(i128::from({name}))")
                    } else {
                        format!("rt::Integer::from({name})")
                    })?),
                ),
            ],
        });
    }
    let rendered_guards = lowered.rendered_guards()?;
    body.extend(super::guard_statements(&rendered_guards)?);
    body.push(Statement::Let(LetBinding {
        name: "execution_owner".to_owned(),
        ty: None,
        mutable: false,
        init: Init::ExecutionOwner {
            limits: scalar_limits,
            storage_bytes: crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES,
        },
    }));
    let mut args = operation
        .operand_names()
        .iter()
        .map(|name| Argument::Borrow((*name).to_owned()))
        .collect::<Vec<_>>();
    args.push(Argument::BorrowTupleField {
        base: "execution_owner".to_owned(),
        index: 0,
    });
    args.push(Argument::BorrowTupleField {
        base: "execution_owner".to_owned(),
        index: 1,
    });
    body.push(Statement::Call {
        result: "outcome".to_owned(),
        callee: lowered.oracle_symbol.clone(),
        args,
    });
    body.push(Statement::Let(binding(
        "agrees",
        Some(LetType::Boolean),
        Init::Expression(expr("outcome_agrees(left_native, right_native, &outcome)")?),
    )));
    body.push(Statement::Assert {
        condition: expr("agrees")?,
        message: format!(
            "the oracle must agree with the independent {} expectation: DivisionByZero at a zero divisor, the member when it lies in the checked domain, and the typed out-of-domain refusal otherwise",
            lowered.operation_identity
        ),
    });
    body.push(Statement::Let(binding(
        "completed",
        None,
        Init::Expression(expr("matches!(outcome, Ok(rt::Outcome::Completed(_)))")?),
    )));
    if native {
        // The bounds and the outcome hold symbolic-discriminant sum types, one with a heap arm. The
        // native proof never drops them; the cover reads the plain `bool` above and stays last.
        body.push(Statement::Forget("execution_owner".to_owned()));
        body.push(Statement::Forget("outcome".to_owned()));
    }
    let support = outcome_mapping(operation, lowered.lower, lowered.upper, native)?;
    let spec = HarnessSpec::new(
        format!(
            "exact-scalar {} `{}`",
            super::super::clause::message_safe_node_label(&format!("{:?}", lowered.node_id)),
            lowered.operation_identity
        ),
        harness_path(&lowered.module_symbol, &lowered.harness_symbol)?,
        format!("{}{support}", lowered.oracle_source),
        ProofKind::Proof,
        body,
        vec![Cover {
            condition: expr("completed")?,
            message: "the generated oracle's Ok(Outcome::Completed(_)) branch is reachable within its checked domain".to_owned(),
        }],
        request.unwind,
        KaniSolver::Cadical,
    )?;
    let rust = render::render(&spec)?;
    let profile = match operation {
        ScalarOperation::Divide(profile) | ScalarOperation::Remainder(profile) => {
            Some(profile.definition_identity().to_owned())
        }
        _ => None,
    };
    let identity = ScalarObligationIdentity {
        integer_representation: if native {
            crate::kani::identity::ScalarIntegerRepresentation::Native
        } else {
            crate::kani::identity::ScalarIntegerRepresentation::General
        },
        native_integer_selection: lowered.native_integer_selection.clone(),
        ceilings: request.ceilings,
        node_id: lowered.node_id.clone(),
        operation_identity: lowered.operation_identity.clone(),
        oracle_symbol: lowered.oracle_symbol.clone(),
        module_symbol: spec.path().module.clone(),
        harness_symbol: spec.path().harness.clone(),
        arguments: operation
            .operand_names()
            .iter()
            .zip(&lowered.operands)
            .map(|(name, (minimum, maximum))| ScalarObligationArgument {
                identifier: (*name).to_owned(),
                minimum: *minimum,
                maximum: *maximum,
            })
            .collect(),
        inferred_operands: lowered.inferred_operands.clone(),
        requirement_occurrence: lowered.requirement_occurrence.clone(),
        path_condition: lowered.path_condition(),
        guard_inputs: rendered_guards
            .inputs
            .iter()
            .map(|input| input.identity.clone())
            .collect(),
        enum_scalar: None,
        float_scalar: None,
        division_scalar: Some(DivisionScalarIdentity {
            profile,
            result_minimum: lowered.lower,
            result_maximum: lowered.upper,
        }),
        solver: spec.solver(),
        unwind: spec.unwind(),
        options: spec.options().to_vec(),
        witness_options: spec.witness_options().to_vec(),
    };
    let record = record(&lowered.module_symbol, &identity, &rust)?;
    Ok(KaniScalarObligationHarness::generated_with_scalar_limits(
        identity,
        rust,
        record,
        scalar_limits,
    ))
}
