// SPDX-License-Identifier: AGPL-3.0-or-later

use std::cell::Cell;
use std::{ffi::OsString, num::NonZeroUsize, time::Duration};

use filament_checked::model::observation::Observation;
use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest,
};
use ix_trace_rs::trace;

use super::*;
use crate::lower::{Rule, Rules};

const PASS_TRUE: &str = "if self.number < 1000 { self.number += 1; true } else { false }";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Verdict {
    Verified,
    PostconditionRejected,
    PreconditionRejected,
    InvariantRejected,
    TerminationRejected,
    AssertionRejected,
    ArithmeticRejected,
}

fn verify(directory: &Path, source: &str, method: &str) -> Verdict {
    verify_with_count(directory, source, method, true)
}

fn verify_with_count(
    directory: &Path,
    source: &str,
    method: &str,
    require_one_function: bool,
) -> Verdict {
    let file = directory.join("annotated.rs");
    fs::write(&file, source).unwrap();
    let executable = std::env::var_os("CODEGEN_TEST_VERUS")
        .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
    let mut arguments = vec![file.into_os_string()];
    arguments.extend(
        [
            "--crate-type=lib",
            "--edition=2021",
            "--num-threads",
            "1",
            "--rlimit",
            "5",
            "--verify-only-module",
            "store",
            "--verify-function",
            method,
            "--output-json",
        ]
        .map(OsString::from),
    );
    let outcome = run_bounded_process(ProcessRequest {
        executable: executable.into(),
        arguments,
        stdin: Vec::new(),
        limits: ProcessLimits {
            input_bytes: NonZeroUsize::new(1).unwrap(),
            wall_clock: Duration::from_secs(30),
            output_bytes: NonZeroUsize::new(128 * 1024).unwrap(),
            memory_bytes: None,
        },
        cancel: Cancel::new(),
    })
    .expect("run explicitly selected Verus in its owned process group");
    let Some(stdout) = outcome.stdout.as_deref() else {
        panic!("{outcome:?}")
    };
    let Some(stderr) = outcome.stderr.as_deref() else {
        panic!("{outcome:?}")
    };
    let stderr = std::str::from_utf8(stderr).expect("complete verifier diagnostics");
    let ProcessOutcome::Completed { success, .. } = outcome.outcome else {
        panic!("{outcome:?}")
    };
    let json: serde_json::Value = serde_json::from_slice(stdout).unwrap_or_else(|error| {
        panic!("Verus did not produce a verification summary: {error}\n{stderr}")
    });
    let results = &json["verification-results"];
    assert_eq!(
        results["is-verifying-entire-crate"], false,
        "{json}\n{stderr}"
    );
    if success {
        if require_one_function {
            assert_eq!(results["verified"], 1, "{json}\n{stderr}");
        } else {
            assert!(
                results["verified"].as_u64().is_some_and(|count| count >= 1),
                "{json}\n{stderr}"
            );
        }
        assert_eq!(results["errors"], 0, "{json}\n{stderr}");
        return Verdict::Verified;
    }
    assert_eq!(results["verified"], 0, "{json}\n{stderr}");
    assert!(
        results["errors"].as_u64().is_some_and(|count| count > 0),
        "{json}\n{stderr}"
    );
    assert!(stderr.contains("annotated.rs:"), "{stderr}");
    if stderr.contains("could not prove termination") {
        Verdict::TerminationRejected
    } else if stderr.contains("invariant not satisfied") {
        Verdict::InvariantRejected
    } else if stderr.contains("assertion failed") {
        Verdict::AssertionRejected
    } else if stderr.contains("possible arithmetic underflow/overflow") {
        Verdict::ArithmeticRejected
    } else if stderr.contains("postcondition not satisfied") {
        Verdict::PostconditionRejected
    } else if stderr.contains("precondition not satisfied") {
        Verdict::PreconditionRejected
    } else {
        panic!("the selected function must fail a contract obligation: {stderr}");
    }
}

fn annotated(body: &str, directory: &Path, rules: &impl Rules) -> VerusArtifact {
    let root = directory.join("lib.rs");
    fs::write(&root, implementation(body)).unwrap();
    let occurrence = occurrence(fixture(), "VersionAdvances");
    let bound = bindings(fixture(), &occurrence);
    super::generate_rules_test(post_request(fixture(), &occurrence, &bound, &root), rules)
        .expect("generate an attributable Verus artifact")
}

fn annotated_with_precondition(condition: &str, body: &str, directory: &Path) -> VerusArtifact {
    let root = directory.join("lib.rs");
    fs::write(&root, implementation(body)).unwrap();
    let package = preconditioned(condition);
    let post = occurrence(&package, "VersionAdvances");
    let post_bindings = bindings(&package, &post);
    let requires = occurrence(&package, "AttemptPre");
    let requires_bindings = bindings(&package, &requires);
    super::generate_test(post_request_with_pre(
        &package,
        &post,
        &post_bindings,
        &requires,
        &requires_bindings,
        &root,
    ))
    .expect("generate exact selected precondition")
}

fn annotated_withdrawal(
    body: &str,
    precondition: &str,
    postcondition: &str,
    directory: &Path,
    rules: &impl Rules,
) -> VerusArtifact {
    let package = package_from_withdrawal(&withdrawal_unit(precondition, postcondition));
    let root = directory.join("withdrawal.rs");
    fs::write(&root, withdrawal_implementation(body)).unwrap();
    let post = occurrence(&package, "Debited");
    let pre = occurrence(&package, "CanAfford");
    let post_bindings = bindings(&package, &post);
    let pre_bindings = bindings(&package, &pre);
    super::generate_rules_test(
        post_request_with_pre(&package, &post, &post_bindings, &pre, &pre_bindings, &root),
        rules,
    )
    .expect("generate checked Unit withdrawal contract")
}

fn caller_at(artifact: &VerusArtifact, value: i64, function: &str) -> String {
    let addition = format!(
        "pub mod store {{\n    ::vstd::prelude::verus! {{\n        fn {function}() {{\n            let mut version = Version {{ number: {value}_i64 }};\n            version.attempt_update();\n        }}\n    }}\n"
    );
    artifact
        .rust()
        .contents
        .replacen("pub mod store {", &addition, 1)
}

fn check_precondition(condition: &str, body: &str) -> Verdict {
    let directory = tempfile::tempdir().unwrap();
    let artifact = annotated_with_precondition(condition, body, directory.path());
    verify(
        directory.path(),
        &artifact.rust().contents,
        &artifact.function()[2],
    )
}

fn check(body: &str, rules: &impl Rules) -> Verdict {
    let directory = tempfile::tempdir().unwrap();
    let artifact = annotated(body, directory.path(), rules);
    assert_eq!(artifact.function(), ["store", "Version", "attempt_update"]);
    verify(
        directory.path(),
        &artifact.rust().contents,
        &artifact.function()[2],
    )
}

fn check_standalone(source: &str, function: &str) -> Verdict {
    let directory = tempfile::tempdir().unwrap();
    verify_with_count(directory.path(), source, function, false)
}

#[trace("FSpec-FR-350-AC-11", "FSpec-FR-350-AC-12")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn standalone_templates_prove_loop_termination_recursive_hints_numeric_scope_and_erasure() {
    let source = include_str!("fixtures/ir-32-template-positive.rs");
    for function in [
        "count_down",
        "recursive_count_is_n",
        "bounded_add",
        "ordinary_getter",
        "mutable_postcondition",
        "add_with_ghost_hint",
        "ghost_helper_erasure",
    ] {
        assert_eq!(
            check_standalone(source, function),
            Verdict::Verified,
            "{function}"
        );
    }
}

#[trace("FSpec-FR-350-AC-11", "FSpec-FR-350-AC-12")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn standalone_negative_templates_reject_bad_hints_scope_invariants_and_recursion() {
    let source = include_str!("fixtures/ir-32-template-negative.rs");
    assert_eq!(
        check_standalone(source, "broken_exact_scope"),
        Verdict::ArithmeticRejected
    );
    assert_eq!(
        check_standalone(source, "broken_ghost_hint"),
        Verdict::AssertionRejected
    );
    assert_eq!(
        check_standalone(source, "broken_loop_invariant"),
        Verdict::InvariantRejected
    );
    assert_eq!(
        check_standalone(source, "wrong_after_ghost_hint"),
        Verdict::PostconditionRejected
    );
    assert_eq!(
        check_standalone(source, "broken_mutable_postcondition"),
        Verdict::PostconditionRejected
    );

    assert_eq!(
        check_standalone(
            include_str!("fixtures/ir-32-template-nonterminating.rs"),
            "non_terminating_recursion"
        ),
        Verdict::TerminationRejected
    );
}

struct ChangedRule(Rule);

impl Rules for ChangedRule {
    fn apply(&self, rule: Rule, exact: String) -> String {
        if rule != self.0 {
            return exact;
        }
        match rule {
            Rule::And => exact.replacen(" && ", " || ", 1),
            Rule::Implies => exact.replacen(" ==> ", " && ", 1),
            Rule::Not => exact.replacen('!', "", 1),
            Rule::Result => format!("(!{exact})"),
            Rule::Equal => exact.replacen(" == ", " != ", 1),
            Rule::Add => exact.replacen(" + 1int", "", 1),
            Rule::One => "2int".to_owned(),
            Rule::Convert => format!("(if 128int <= {exact} {{ 0int }} else {{ {exact} }})"),
            Rule::Pre => exact.replace("::vstd::prelude::old(self)", "final(self)"),
            Rule::Field(_) => "0int".to_owned(),
            Rule::EntryRange => exact.replace("1000int", "999int"),
            Rule::ExitRange => exact.replace("1000int", "1001int"),
            Rule::LessThan => exact.replacen(" < ", " <= ", 1),
            Rule::LessOrEqual => exact.replacen(" <= ", " < ", 1),
            Rule::Subtract => exact.replacen(" - ", " + ", 1),
            Rule::Literal => exact.replacen("37int", "36int", 1),
            Rule::Parameter => exact.replace("amount as ::vstd::prelude::int", "0int"),
        }
    }
}

struct ChangedFirstLiteral(Cell<bool>);

impl Rules for ChangedFirstLiteral {
    fn apply(&self, rule: Rule, exact: String) -> String {
        if rule == Rule::Literal && exact == "37int" && !self.0.replace(true) {
            "36int".to_owned()
        } else {
            exact
        }
    }
}

struct ChangedOrder(&'static str);

impl Rules for ChangedOrder {
    fn apply(&self, rule: Rule, exact: String) -> String {
        if rule == Rule::LessOrEqual {
            exact.replacen(" <= ", self.0, 1)
        } else {
            exact
        }
    }
}

struct ChangedFirstParameter(Cell<bool>);

impl Rules for ChangedFirstParameter {
    fn apply(&self, rule: Rule, exact: String) -> String {
        if rule == Rule::Parameter
            && exact == "(amount as ::vstd::prelude::int)"
            && !self.0.replace(true)
        {
            "0int".to_owned()
        } else {
            exact
        }
    }
}

#[trace("FR-059-AC-1", "FR-059-AC-3", "FSpec-FR-350-AC-7")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn real_verus_rejects_changed_implementations_for_each_supported_rule() {
    assert_eq!(check("false", &lower::ExactRules), Verdict::Verified);
    assert_eq!(check(PASS_TRUE, &lower::ExactRules), Verdict::Verified);
    for (rule, body) in [
        (Rule::And, "if self.number == 3 { self.number = 2; } false"),
        (
            Rule::Implies,
            "if self.number == 2 { self.number = 0; true } else { false }",
        ),
        (Rule::Not, "if self.number == 1 { self.number = 2; } false"),
        (Rule::Result, "true"),
        (
            Rule::Equal,
            "if self.number == 0 { self.number = 1; } false",
        ),
        (
            Rule::Add,
            "if self.number == 4 { self.number = 3; true } else { false }",
        ),
        (
            Rule::One,
            "if self.number == 5 { self.number = 7; true } else { false }",
        ),
        (
            Rule::Convert,
            "if self.number == 127 { self.number = 0; true } else { false }",
        ),
        (
            Rule::Pre,
            "if self.number == 6 { self.number = 1; true } else { false }",
        ),
        (
            Rule::Field(Observation::Pre),
            "if self.number == 8 { self.number = 1; true } else { false }",
        ),
        (
            Rule::Field(Observation::Post),
            "if self.number == 7 { true } else { false }",
        ),
    ] {
        assert_eq!(
            check(body, &lower::ExactRules),
            Verdict::PostconditionRejected,
            "{rule:?}"
        );
        println!("{rule:?}: changed implementation was rejected at the selected postcondition");
    }
}

#[trace("FR-059-AC-1", "FR-059-AC-3", "FSpec-FR-350-AC-7")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn real_verus_detects_the_wrong_translation_rules() {
    for (rule, body) in [
        (Rule::Implies, "false"),
        (Rule::Not, PASS_TRUE),
        (Rule::Result, "false"),
        (Rule::Equal, "false"),
        (Rule::Add, PASS_TRUE),
        (Rule::One, PASS_TRUE),
        (Rule::Convert, PASS_TRUE),
        (Rule::Pre, PASS_TRUE),
        (Rule::Field(Observation::Pre), PASS_TRUE),
        (Rule::Field(Observation::Post), PASS_TRUE),
    ] {
        assert_eq!(
            check(body, &ChangedRule(rule)),
            Verdict::PostconditionRejected,
            "{rule:?}"
        );
        println!("{rule:?}: changed rule rejected the healthy implementation");
    }
    let breaks_false_branch = "if self.number == 3 { self.number = 2; } false";
    assert_eq!(
        check(breaks_false_branch, &lower::ExactRules),
        Verdict::PostconditionRejected
    );
    assert_eq!(
        check(breaks_false_branch, &ChangedRule(Rule::And)),
        Verdict::Verified
    );
    println!("And: weakened rule falsely accepted a failing implementation");
}

#[trace("FR-059-AC-3", "FSpec-FR-350-AC-7")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn real_verus_checks_both_entry_endpoints_and_the_independent_exit_range() {
    let directory = tempfile::tempdir().unwrap();
    let positive = annotated(PASS_TRUE, directory.path(), &lower::ExactRules);
    let narrowed = annotated(PASS_TRUE, directory.path(), &ChangedRule(Rule::EntryRange));
    let caller = |artifact: &VerusArtifact| {
        artifact.rust().contents.replacen(
            "pub mod store {",
            r#"pub mod store {
    ::vstd::prelude::verus! {
        fn entry_endpoints() {
            let mut lower = Version { number: 0_i64 };
            let mut upper = Version { number: 1000_i64 };
            lower.attempt_update();
            upper.attempt_update();
        }
    }"#,
            1,
        )
    };
    assert_eq!(
        verify(directory.path(), &caller(&positive), "entry_endpoints"),
        Verdict::Verified
    );
    assert_eq!(
        verify(directory.path(), &caller(&narrowed), "entry_endpoints"),
        Verdict::PreconditionRejected
    );

    let increments_past_endpoint = "self.number += 1; true";
    assert_eq!(
        check(increments_past_endpoint, &lower::ExactRules),
        Verdict::PostconditionRejected
    );
    assert_eq!(
        check(increments_past_endpoint, &ChangedRule(Rule::ExitRange)),
        Verdict::Verified
    );
    println!(
        "Entry narrowing rejected 1000 at the caller. Exit widening falsely accepted 1000 → 1001."
    );
}

#[trace("FR-059-AC-7")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn real_verus_checks_selected_authored_preconditions_and_callers() {
    let body = "self.number += 1; true";
    assert_eq!(
        check_precondition("self.versionNumber < 1000", body),
        Verdict::Verified
    );
    assert_eq!(
        check_precondition("self.versionNumber < 1001", body),
        Verdict::PostconditionRejected
    );
    assert_eq!(
        check_precondition("self.versionNumber < 999", body),
        Verdict::Verified
    );

    let directory = tempfile::tempdir().unwrap();
    let valid = annotated_with_precondition("self.versionNumber < 1000", body, directory.path());
    assert_eq!(
        verify(
            directory.path(),
            &caller_at(&valid, 999, "caller_at_999"),
            "caller_at_999"
        ),
        Verdict::Verified
    );
    assert_eq!(
        verify(
            directory.path(),
            &caller_at(&valid, 1000, "caller_at_1000"),
            "caller_at_1000"
        ),
        Verdict::PreconditionRejected
    );

    let narrower = annotated_with_precondition("self.versionNumber < 999", body, directory.path());
    assert_eq!(
        verify(
            directory.path(),
            &caller_at(&narrower, 998, "narrow_caller_at_998"),
            "narrow_caller_at_998"
        ),
        Verdict::Verified
    );
    assert_eq!(
        verify(
            directory.path(),
            &caller_at(&narrower, 999, "narrow_caller_at_999"),
            "narrow_caller_at_999"
        ),
        Verdict::PreconditionRejected
    );
}

#[trace("FR-059-AC-8")]
#[test]
#[ignore = "requires a selected installed Verus executable via CODEGEN_TEST_VERUS"]
fn real_verus_proves_unit_withdrawal_and_rejects_body_and_translation_mutants() {
    const HEALTHY: &str = "let balance = &mut self.balance; *balance -= amount;";
    const PRE: &str = "amount <= self.balance";
    const POST: &str = "self.balance = pre(self.balance) - amount";
    let directory = tempfile::tempdir().unwrap();
    let healthy = annotated_withdrawal(HEALTHY, PRE, POST, directory.path(), &lower::ExactRules);
    assert_eq!(
        verify(directory.path(), &healthy.rust().contents, "withdraw"),
        Verdict::Verified
    );
    let healthy_boundary = healthy.rust().contents.replacen(
        "pub mod store {",
        "pub mod store { ::vstd::prelude::verus! { fn caller_at_equal_balance() { let mut account = Account { balance: 100_i64 }; account.withdraw(100_i64); } }",
        1,
    );
    assert_eq!(
        verify(
            directory.path(),
            &healthy_boundary,
            "caller_at_equal_balance"
        ),
        Verdict::Verified
    );
    let out_of_model_caller = healthy.rust().contents.replacen(
        "pub mod store {",
        "pub mod store { ::vstd::prelude::verus! { fn caller_out_of_model() { let mut account = Account { balance: 100_i64 }; account.withdraw(101_i64); } }",
        1,
    );
    assert_eq!(
        verify(
            directory.path(),
            &out_of_model_caller,
            "caller_out_of_model"
        ),
        Verdict::PreconditionRejected
    );

    let under_debit = annotated_withdrawal(
        "let balance = &mut self.balance; *balance -= if amount > 0 { amount - 1 } else { 0 };",
        PRE,
        POST,
        directory.path(),
        &lower::ExactRules,
    );
    assert_eq!(
        verify(directory.path(), &under_debit.rust().contents, "withdraw"),
        Verdict::PostconditionRejected
    );

    for rule in [Rule::Subtract] {
        let translated =
            annotated_withdrawal(HEALTHY, PRE, POST, directory.path(), &ChangedRule(rule));
        assert_eq!(
            verify(directory.path(), &translated.rust().contents, "withdraw"),
            Verdict::PostconditionRejected,
            "{rule:?}"
        );
    }
    let wrong_parameter = annotated_withdrawal(
        HEALTHY,
        PRE,
        POST,
        directory.path(),
        &ChangedFirstParameter(Cell::new(false)),
    );
    let wrong_parameter_source = &wrong_parameter.rust().contents;
    let (requires, ensures) = wrong_parameter_source.split_once("ensures ").unwrap();
    assert!(requires
        .contains("(amount as ::vstd::prelude::int) <= (::vstd::prelude::old(self).balance"));
    assert!(ensures.contains("- 0int"));
    assert_eq!(
        verify(directory.path(), wrong_parameter_source, "withdraw"),
        Verdict::PostconditionRejected
    );

    let strict = annotated_withdrawal(
        HEALTHY,
        PRE,
        POST,
        directory.path(),
        &ChangedRule(Rule::LessOrEqual),
    );
    let boundary_caller = strict.rust().contents.replacen(
        "pub mod store {",
        "pub mod store { ::vstd::prelude::verus! { fn caller_at_equal_balance() { let mut account = Account { balance: 100_i64 }; account.withdraw(100_i64); } }",
        1,
    );
    assert_eq!(
        verify(
            directory.path(),
            &boundary_caller,
            "caller_at_equal_balance"
        ),
        Verdict::PreconditionRejected
    );
    let reversed =
        annotated_withdrawal(HEALTHY, PRE, POST, directory.path(), &ChangedOrder(" >= "));
    let (_, healthy_ensures) = healthy.rust().contents.split_once("ensures ").unwrap();
    let (_, reversed_ensures) = reversed.rust().contents.split_once("ensures ").unwrap();
    assert_eq!(reversed_ensures, healthy_ensures);
    assert_eq!(
        verify(directory.path(), &reversed.rust().contents, "withdraw"),
        Verdict::PostconditionRejected
    );

    const OFFSET_POST: &str = "self.balance + 37 = (pre(self.balance) - amount) + 37";
    let offset = annotated_withdrawal(
        HEALTHY,
        PRE,
        OFFSET_POST,
        directory.path(),
        &lower::ExactRules,
    );
    assert_eq!(
        verify(directory.path(), &offset.rust().contents, "withdraw"),
        Verdict::Verified
    );
    let changed_literal = annotated_withdrawal(
        HEALTHY,
        PRE,
        OFFSET_POST,
        directory.path(),
        &ChangedFirstLiteral(Cell::new(false)),
    );
    assert_eq!(
        verify(
            directory.path(),
            &changed_literal.rust().contents,
            "withdraw"
        ),
        Verdict::PostconditionRejected
    );
}
