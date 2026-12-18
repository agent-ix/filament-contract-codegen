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

    let composed = machine::composite_equality_step("prefix_eq", "field_eq");
    for (name, expression) in [
        (table::COMPOSITE_EQUALITY_STEP, composed),
        (
            table::COMPOSITE_EQUALITY_STEP_CONTROL,
            "prefix_eq".to_owned(),
        ),
    ] {
        let body = composite_equality_step_obligation(&expression);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }
    for (name, left, right) in [
        (table::ENUM_RANK_AGREEMENT, "left_rank", "right_rank"),
        (
            table::ENUM_RANK_AGREEMENT_CONTROL,
            "right_rank",
            "left_rank",
        ),
    ] {
        let body = enum_rank_agreement_obligation(left, right);
        source.push_str(&format!("#[kani::proof]\nfn {name}() {{ {body} }}\n"));
    }

    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("proofs.rs"),
        source,
    )
    .unwrap();
}

fn enum_rank_agreement_obligation(left: &str, right: &str) -> String {
    format!(
        r#"
        let operator_index: u8 = kani::any();
        kani::assume(operator_index < 6);
        let operator = match operator_index {{
            0 => ComparisonOperator::Equal,
            1 => ComparisonOperator::NotEqual,
            2 => ComparisonOperator::Less,
            3 => ComparisonOperator::LessOrEqual,
            4 => ComparisonOperator::Greater,
            _ => ComparisonOperator::GreaterOrEqual,
        }};
        let ordered: bool = kani::any();
        kani::assume(ordered || !operator.is_ordering());
        let count: u32 = kani::any();
        let left_rank: u32 = kani::any();
        let right_rank: u32 = kani::any();
        kani::assume(left_rank < count && right_rank < count);
        let left = NativeEnum::from_index(0, ordered, left_rank, count)
            .expect("left rank belongs to its admitted enum");
        let right = NativeEnum::from_index(0, ordered, right_rank, count)
            .expect("right rank belongs to its admitted enum");
        let direct = compare_admitted_enum_ranks(
            operator, ordered, count, i64::from({left}), i64::from({right}),
        );
        let mut meter = std::mem::ManuallyDrop::new(enum_agreement_meter());
        let exact = std::mem::ManuallyDrop::new(
            compare_native_enum(operator, &left, &right, &mut meter)
        );
        let Ok(Outcome::Completed(expected)) = &*exact else {{
            panic!("Exact completes every admitted enum comparison");
        }};
        assert!(*expected == direct, "machine agrees with Exact");
        kani::cover!(direct);
        kani::cover!(!direct);
    "#
    )
}

fn composite_equality_step_obligation(expression: &str) -> String {
    format!(
        r#"
        let prefix_eq: bool = kani::any();
        let field_eq: bool = kani::any();
        truth(
            evaluate_boolean(BooleanConnective::And(prefix_eq, field_eq), &mut composite_meter()),
            {expression},
            false,
        );
        "#
    )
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
                    format!(
                        "evaluate_native_integer_ordering(OrderingOperator::{kind},left,right,&mut meter())"
                    )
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
