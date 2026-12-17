// SPDX-License-Identifier: AGPL-3.0-or-later
//! Generate each plain expression with the very same renderer used by the user harness.
#[path = "../../crates/kani-gen/src/kani/generate/machine.rs"]
mod machine;
use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=../../crates/kani-gen/src/kani/generate/machine.rs");
    let mut source = String::new();
    writeln!(
        source,
        "fn plain_mul(a:i128,b:i128) -> i128 {{ {} }}",
        machine::expression("integer.mul", "a", "b").unwrap()
    )
    .unwrap();
    for (name, kind, capacity) in [
        ("add", "Add", "a.checked_add(b).is_some()"),
        ("sub", "Subtract", "a.checked_sub(b).is_some()"),
        ("negate", "Negate", "a != i128::MIN"),
        ("bad_add", "Add", "a.checked_add(b).is_some()"),
    ] {
        let op = name.strip_prefix("bad_").unwrap_or(name);
        let expr = machine::expression(&format!("integer.{op}"), "a", "b").unwrap();
        let expr = if name == "bad_add" {
            format!("({expr} ^ 1)")
        } else {
            expr
        };
        let ty = "i128";
        let operands = if op == "negate" {
            "Unary {operand: NativeInteger::new(a)}"
        } else {
            "Binary {left: NativeInteger::new(a), right: NativeInteger::new(b)}"
        };
        let intervals = if op == "negate" {
            "operand:left"
        } else {
            "left,right"
        };
        writeln!(source,r#"
        #[kani::proof]
        fn {name}() {{
            let a = i128::from(kani::any::<{ty}>());
            let b = i128::from(kani::any::<{ty}>());
            kani::assume({capacity});
            let (lo,hi,domain) = bounds();
            let left = NativeIntegerInterval::new(a,a).unwrap();
            let right = NativeIntegerInterval::new(b,b).unwrap();
            let plan = NativeIntegerPlan::new(NativeIntegerOperation::{kind} {{{intervals}}},Some(domain)).unwrap();
            let op = plan.admit(NativeIntegerOperands::{operands}).unwrap();
            let exact = evaluate_native_integer_non_division(op.into_non_division().unwrap(), &mut meter());
            let plain = {expr};
            check(exact,plain,lo,hi);
        }}
        "#).unwrap();
    }
    for (name, kind) in [
        ("lt", "Less"),
        ("le", "LessOrEqual"),
        ("gt", "Greater"),
        ("ge", "GreaterOrEqual"),
        ("eq", "Equal"),
        ("ne", "NotEqual"),
        ("bad_lt", "Less"),
    ] {
        let op = name.strip_prefix("bad_").unwrap_or(name);
        let expr = machine::expression(&format!("integer.{op}"), "a", "b").unwrap();
        let exact = if op == "ne" || op == "eq" {
            "evaluate_native_integer_equality(left,right,&mut meter())".to_owned()
        } else {
            format!("evaluate_native_integer_ordering(OrderingOperator::{kind}, left,right,&mut meter())")
        };
        let wrong = name == "bad_lt";
        let invert = op == "ne";
        writeln!(
            source,
            r#"
        #[kani::proof]
        fn {name}() {{
            let a: i128 = kani::any();
            let b: i128 = kani::any();
            let (left,right) = (NativeInteger::new(a),NativeInteger::new(b));
            truth({exact},{expr} ^ {wrong},{invert});
        }}"#
        )
        .unwrap();
    }
    for (name, kind) in [
        ("and", "And(a,b)"),
        ("or", "Or(a,b)"),
        ("implies", "Implies(a,b)"),
        ("not", "Not(a)"),
        ("eq", ""),
        ("ne", ""),
        ("bad_and", "And(a,b)"),
    ] {
        let op = name.strip_prefix("bad_").unwrap_or(name);
        let expr = machine::expression(&format!("boolean.{op}"), "a", "b").unwrap();
        let exact = if kind.is_empty() {
            "evaluate_native_boolean_equality(a,b,&mut meter())".to_owned()
        } else {
            format!("evaluate_boolean(BooleanConnective::{kind},&mut meter())")
        };
        let wrong = name == "bad_and";
        let invert = op == "ne";
        writeln!(
            source,
            r#"
        #[kani::proof]
        fn boolean_{name}() {{
            let a: bool = kani::any();
            let b: bool = kani::any();
            truth({exact},{expr} ^ {wrong},{invert});
        }}"#
        )
        .unwrap();
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("proofs.rs"),
        source,
    )
    .unwrap();
}
