// SPDX-License-Identifier: AGPL-3.0-or-later
//! Generate obligations from the same rows and expressions as user proofs.
#[path = "../../crates/kani-gen/src/kani/generate/machine.rs"]
mod machine;
#[path = "../../crates/kani-gen/src/kani/generate/proof_table.rs"]
mod table;
use table::{Domain, PROOFS};

fn main() {
    println!("cargo:rerun-if-changed=../../crates/kani-gen/src/kani/generate/machine.rs");
    println!("cargo:rerun-if-changed=../../crates/kani-gen/src/kani/generate/proof_table.rs");
    let mut source = String::new();
    for &(op, domain, name) in PROOFS {
        let expr = machine::expression(op, "a", "b").expect("table must name a real operation");
        let body = obligation(op, domain, &expr);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }
    for &(op, exact_operation, _, _, name, _) in table::DECIMAL_PROOFS {
        let expr =
            machine::expression(op, "a", "b").expect("Decimal row must name a real operation");
        let body = decimal_obligation(op, exact_operation, &expr);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }
    for &(op, name) in table::CONTROLS {
        let (_, domain, _) = PROOFS.iter().find(|row| row.0 == op).unwrap();
        let expr = machine::expression(op, "a", "b").unwrap();
        let wrong = match domain {
            Domain::Add => format!("({expr} ^ 1)"),
            Domain::I128Unary | Domain::Narrow => format!("({expr} ^ 1_i128)"),
            Domain::Bool | Domain::I128 => format!("!{expr}"),
            _ => panic!("no deliberate mutant for {op} in {domain:?}"),
        };
        let body = obligation(op, *domain, &wrong);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }
    for &(op, name) in table::DECIMAL_CONTROLS {
        let expr = machine::expression(op, "a", "b").unwrap();
        let wrong = match op {
            "decimal.add" => format!("({expr} + 1)"),
            "decimal.sub" => format!("({expr} - 1)"),
            "decimal.negate" => format!("({expr} + 1)"),
            "decimal.compare" => format!("({expr}).reverse()"),
            _ => panic!("no deliberate Decimal mutant for {op}"),
        };
        let exact_operation = table::DECIMAL_PROOFS
            .iter()
            .find(|&&(key, _, _, _, _, _)| key == op)
            .expect("Decimal control must have a row")
            .1;
        let body = decimal_obligation(op, exact_operation, &wrong);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("proofs.rs"),
        source,
    )
    .unwrap();
}

fn decimal_obligation(op: &str, exact_operation: &str, expr: &str) -> String {
    match op {
        "decimal.add" | "decimal.sub" => {
            let expected_exact = if op == "decimal.add" {
                "add"
            } else {
                "subtract"
            };
            assert_eq!(exact_operation, expected_exact);
            let (left, right) = if op == "decimal.add" {
                ("i64::MIN", "i64::MIN")
            } else {
                ("i64::MIN", "i64::MAX")
            };
            format!(
                r#"
                let a:i64 = kani::any();
                let b:i64 = kani::any();
                let owner = filament_exact::kani_decimal::{exact_operation}(&a.into(), &b.into());
                let owner = filament_exact::kani_decimal::coefficient(&owner);
                let plain:i128 = {expr};
                assert_eq!(owner, Some(plain), "machine agrees with Exact");
                kani::cover!(a == {left} && b == {right});
                kani::cover!(a == i64::MAX && b == i64::MAX);
                "#
            )
        }
        "decimal.negate" => {
            assert_eq!(exact_operation, "negate");
            format!(
                r#"
            let a:i64 = kani::any();
            let owner = filament_exact::kani_decimal::negate(&a.into());
            let owner = filament_exact::kani_decimal::coefficient(&owner);
            let plain:i128 = {expr};
            assert_eq!(owner, Some(plain), "machine agrees with Exact");
            kani::cover!(a == i64::MIN);
            kani::cover!(a == i64::MAX);
            "#
            )
        }
        "decimal.compare" => {
            assert_eq!(exact_operation, "compare");
            format!(
                r#"
            let a:i64 = kani::any();
            let b:i64 = kani::any();
            let owner = filament_exact::kani_decimal::compare(&a.into(), &b.into());
            let plain = {expr};
            assert_eq!(plain, owner, "machine agrees with Exact");
            kani::cover!(a < b);
            kani::cover!(a >= b);
            "#
            )
        }
        _ => panic!("no Decimal obligation for {op}"),
    }
}

fn obligation(op: &str, domain: Domain, expr: &str) -> String {
    match (op, domain) {
        ("integer.mul", Domain::I64Product) => format!(
            r#"
            let x:i64 = kani::any();
            let y:i64 = kani::any();
            kani::assume(x.checked_mul(y).is_some());
            let (lo,hi,domain) = bounds();
            let (a,b) = (i128::from(x),i128::from(y));
            let exact = evaluate_native_integer_multiply_i64(NativeInteger::new(a),NativeInteger::new(b),Some(domain),&mut meter()).unwrap();
            check(exact,{expr},lo,hi);"#
        ),
        ("integer.add", Domain::Add)
        | ("integer.sub", Domain::Sub)
        | ("integer.negate", Domain::Negate) => {
            let (kind, capacity) = match domain {
                Domain::Add => ("Add", "a.checked_add(b).is_some()"),
                Domain::Sub => ("Subtract", "a.checked_sub(b).is_some()"),
                Domain::Negate => ("Negate", "a != i128::MIN"),
                _ => unreachable!(),
            };
            let (intervals, operands) = if domain == Domain::Negate {
                ("operand:left", "Unary {operand: NativeInteger::new(a)}")
            } else {
                (
                    "left,right",
                    "Binary {left: NativeInteger::new(a),right: NativeInteger::new(b)}",
                )
            };
            format!(
                r#"
                let a:i128 = kani::any();
                let b:i128 = kani::any();
                kani::assume({capacity});
                let (lo,hi,domain) = bounds();
                let left = NativeIntegerInterval::new(a,a).unwrap();
                let right = NativeIntegerInterval::new(b,b).unwrap();
                let plan = NativeIntegerPlan::new(NativeIntegerOperation::{kind} {{{intervals}}},Some(domain)).unwrap();
                let op = plan.admit(NativeIntegerOperands::{operands}).unwrap();
                let exact = evaluate_native_integer_non_division(op.into_non_division().unwrap(), &mut meter());
                check(exact,{expr},lo,hi);"#
            )
        }
        ("numeric.convert", Domain::I128Unary) => format!(
            r#"
            let a:i128 = kani::any();
            let exact = std::mem::ManuallyDrop::new(Integer::from(a));
            let plain:i128 = {expr};
            let rendered = std::mem::ManuallyDrop::new(Integer::from(plain));
            assert!(*exact == *rendered, "machine agrees with Exact");
            kani::cover!(a == i128::MIN);
            kani::cover!(a == i128::MAX);"#
        ),
        ("numeric.narrow", Domain::Narrow) => format!(
            r#"
            let a:i128 = kani::any();
            let (lo,hi,_) = bounds();
            let interval = IntegerInterval::new(Integer::from(lo),Integer::from(hi)).unwrap();
            let exact = std::mem::ManuallyDrop::new(interval.admit(Integer::from(a)));
            let plain:i128 = {expr};
            let rendered = std::mem::ManuallyDrop::new(Integer::from(plain));
            let in_plain_interval = {};
            let agrees = match &*exact {{
                Ok(bounded) => in_plain_interval && bounded.value() == &*rendered,
                Err(_) => !in_plain_interval,
            }};
            assert!(agrees, "machine agrees with Exact");
            kani::cover!(in_plain_interval);
            kani::cover!(!in_plain_interval);"#,
            machine::inclusive_membership("plain", "lo", "hi")
        ),
        (_, Domain::I128) => {
            let exact = match op {
                "integer.eq" | "integer.ne" => {
                    "evaluate_native_integer_equality(left,right,&mut meter())".to_owned()
                }
                _ => {
                    let kind = match op {
                        "integer.lt" => "Less",
                        "integer.le" => "LessOrEqual",
                        "integer.gt" => "Greater",
                        "integer.ge" => "GreaterOrEqual",
                        _ => panic!("no comparison reference for {op}"),
                    };
                    format!("evaluate_native_integer_ordering(OrderingOperator::{kind},left,right,&mut meter())")
                }
            };
            let invert = op == "integer.ne";
            format!(
                r#"
                let a:i128 = kani::any();
                let b:i128 = kani::any();
                let (left,right) = (NativeInteger::new(a),NativeInteger::new(b));
                truth({exact},{expr},{invert});"#
            )
        }
        (_, Domain::Bool) => {
            let exact = match op {
                "boolean.eq" | "boolean.ne" => {
                    "evaluate_native_boolean_equality(a,b,&mut meter())".to_owned()
                }
                _ => {
                    let kind = match op {
                        "boolean.and" => "And(a,b)",
                        "boolean.or" => "Or(a,b)",
                        "boolean.implies" => "Implies(a,b)",
                        "boolean.not" => "Not(a)",
                        _ => panic!("no Boolean reference for {op}"),
                    };
                    format!("evaluate_boolean(BooleanConnective::{kind},&mut meter())")
                }
            };
            let invert = op == "boolean.ne";
            format!(
                "let a:bool=kani::any(); let b:bool=kani::any(); truth({exact},{expr},{invert});"
            )
        }
        _ => panic!("invalid proof domain for {op}"),
    }
}
