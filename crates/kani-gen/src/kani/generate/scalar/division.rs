//! Integer division, remainder and modulo harnesses use checked plain-i128 operations. Exact
//! agreement is tested separately so arbitrary-precision evaluation does not affect proof cost.

use filament_exact::DivisionProfile;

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
    let mut body = Vec::new();
    for (name, (minimum, maximum)) in operation.operand_names().iter().zip(&lowered.operands) {
        body.push(Statement::Input {
            name: (*name).to_owned(),
            ty: KaniPrimitiveType::I64,
            domain: (i128::from(*minimum), i128::from(*maximum)),
            then: Vec::new(),
        });
    }
    let rendered_guards = lowered.rendered_guards();
    body.extend(super::guard_statements(&rendered_guards)?);
    let args = operation
        .operand_names()
        .iter()
        .map(|name| Argument::Borrow((*name).to_owned()))
        .collect::<Vec<_>>();
    body.push(Statement::Call {
        result: "actual".to_owned(),
        callee: "machine_division".to_owned(),
        args,
    });
    body.push(Statement::Let(binding(
        "expected",
        Some(LetType::Boolean),
        Init::Expression(expr("expected_division(&left, &right, actual)")?),
    )));
    body.push(Statement::Assert {
        condition: expr("actual == expected")?,
        message: format!(
            "the machine i128 {} translation matches its profile expectation",
            lowered.operation_identity
        ),
    });
    body.push(Statement::Let(binding(
        "completed",
        Some(LetType::Boolean),
        Init::Expression(expr("actual.is_some()")?),
    )));
    let support = format!(
        "\n{}\n{}",
        machine_division(operation, lowered.lower, lowered.upper),
        expected_division(operation, lowered.lower, lowered.upper)
    );
    let spec = HarnessSpec::new(
        format!(
            "machine-integer scalar {} `{}`",
            super::super::clause::message_safe_node_label(&lowered.node_id),
            lowered.operation_identity
        ),
        harness_path(&lowered.module_symbol, &lowered.harness_symbol)?,
        support,
        ProofKind::Proof,
        body,
        vec![Cover {
            condition: expr("completed")?,
            message: "the checked machine result is reachable within its result bounds".to_owned(),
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
        integer_representation: crate::kani::identity::ScalarIntegerRepresentation::General,
        native_integer_selection: None,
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

fn profile_result(operation: ScalarOperation, quotient: &str, remainder: &str) -> String {
    match operation {
        ScalarOperation::Divide(DivisionProfile::Truncating) => "q",
        ScalarOperation::Divide(DivisionProfile::Floor) => {
            "if r != 0 && ((a < 0) != (b < 0)) { q - 1 } else { q }"
        }
        ScalarOperation::Divide(DivisionProfile::Euclidean) => {
            "if r < 0 { q - if b < 0 { -1 } else { 1 } } else { q }"
        }
        ScalarOperation::Remainder(DivisionProfile::Truncating) => "r",
        ScalarOperation::Remainder(DivisionProfile::Floor) => {
            "if r != 0 && ((a < 0) != (b < 0)) { r + b } else { r }"
        }
        ScalarOperation::Remainder(DivisionProfile::Euclidean) | ScalarOperation::Modulo => {
            "if r < 0 { r + b.abs() } else { r }"
        }
        _ => unreachable!("only division operations reach this renderer"),
    }
    .replace("q", quotient)
    .replace("r", remainder)
    .to_owned()
}

fn machine_division(operation: ScalarOperation, lower: i64, upper: i64) -> String {
    let result = profile_result(operation, "q", "r");
    format!("fn machine_division(left: &i64, right: &i64) -> Option<i128> {{\n    let a = i128::from(*left);\n    let b = i128::from(*right);\n    if b == 0 {{ return None; }}\n    let q = a.checked_div(b)?;\n    let r = a.checked_rem(b)?;\n    let value = {result};\n    (value >= i128::from({}) && value <= i128::from({})).then_some(value)\n}}", i64_literal(lower), i64_literal(upper))
}

fn expected_division(operation: ScalarOperation, lower: i64, upper: i64) -> String {
    let b = "i128::from(*right)";
    let a = "i128::from(*left)";
    if let ScalarOperation::Divide(profile) = operation {
        let window = match profile {
            DivisionProfile::Truncating => "if a >= 0 { (0, reach) } else { (-reach, 0) }",
            DivisionProfile::Floor => "if b > 0 { (0, reach) } else { (-reach, 0) }",
            DivisionProfile::Euclidean => "(0, reach)",
        };
        return format!("fn expected_window(a: i128, b: i128) -> (i128, i128) {{\n    let reach = b.abs() - 1;\n    {window}\n}}\nfn expected_admitted(a: i128, b: i128) -> bool {{\n    let (low, high) = expected_window(a, b);\n    let at_lower = a - i128::from({lower}) * b;\n    let at_upper = a - i128::from({upper}) * b;\n    if b > 0 {{ at_lower >= low && at_upper <= high }} else {{ at_lower <= high && at_upper >= low }}\n}}\nfn expected_member(a: i128, b: i128, q: i128) -> bool {{\n    let (low, high) = expected_window(a, b);\n    let r = a - q * b;\n    r >= low && r <= high\n}}\nfn expected_division(left: &i64, right: &i64, actual: Option<i128>) -> bool {{\n    let a = {a};\n    let b = {b};\n    if b == 0 {{ return actual.is_none(); }}\n    let admitted = expected_admitted(a, b);\n    match actual {{ Some(q) => admitted && expected_member(a, b, q), None => !admitted }}\n}}", lower = i64_literal(lower), upper = i64_literal(upper), a = a, b = b);
    }
    let profile = match operation {
        ScalarOperation::Remainder(profile) => profile,
        ScalarOperation::Modulo => DivisionProfile::Euclidean,
        _ => unreachable!("only division operations reach this renderer"),
    };
    let window = match profile {
        DivisionProfile::Truncating => "if a >= 0 { (0, reach) } else { (-reach, 0) }",
        DivisionProfile::Floor => "if b > 0 { (0, reach) } else { (-reach, 0) }",
        DivisionProfile::Euclidean => "(0, reach)",
    };
    let euclidean = "if right == -1 { 0_i128 } else { i128::from(left.rem_euclid(right)) }";
    format!("fn expected_window(a: i128, b: i128) -> (i128, i128) {{\n    let reach = b.abs() - 1;\n    {window}\n}}\nfn expected_remainder(left: i64, right: i64) -> i128 {{\n    let a = i128::from(left);\n    let b = i128::from(right);\n    let euclid = {euclidean};\n    let (low, high) = expected_window(a, b);\n    if euclid >= low && euclid <= high {{ euclid }} else {{ euclid - b.abs() }}\n}}\nfn expected_division(left: &i64, right: &i64, actual: Option<i128>) -> bool {{\n    let b = *right;\n    if b == 0 {{ return actual.is_none(); }}\n    let expected = expected_remainder(*left, b);\n    match actual {{ Some(value) => value == expected && value >= i128::from({}) && value <= i128::from({}), None => expected < i128::from({}) || expected > i128::from({}) }}\n}}", i64_literal(lower), i64_literal(upper), i64_literal(lower), i64_literal(upper))
}
