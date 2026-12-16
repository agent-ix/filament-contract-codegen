// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{ffi::OsString, num::NonZeroUsize, time::Duration};

use filament_checked::model::observation::Observation;
use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest,
};

use super::*;
use crate::lower::{Rule, Rules};

const PASS_TRUE: &str = "if self.number < 1000 { self.number += 1; true } else { false }";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Verdict {
    Verified,
    PostconditionRejected,
    PreconditionRejected,
}

fn verify(directory: &Path, source: &str, method: &str) -> Verdict {
    let file = directory.join("annotated.rs");
    fs::write(&file, source).unwrap();
    let executable = std::env::var_os("CODEGEN_TEST_VERUS")
        .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
    let mut arguments = vec![file.into_os_string()];
    arguments.extend(
        [
            "--crate-type=lib",
            "--edition=2021",
            "--no-cheating",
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
        assert_eq!(results["verified"], 1, "{json}\n{stderr}");
        assert_eq!(results["errors"], 0, "{json}\n{stderr}");
        return Verdict::Verified;
    }
    assert_eq!(results["verified"], 0, "{json}\n{stderr}");
    assert!(
        results["errors"].as_u64().is_some_and(|count| count > 0),
        "{json}\n{stderr}"
    );
    assert!(
        stderr.contains("annotated.rs:") && stderr.contains(method),
        "{stderr}"
    );
    if stderr.contains("postcondition not satisfied") {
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
    generate(
        post_request(fixture(), &occurrence, &bound, &root),
        &mut Allowance::new(None),
        rules,
    )
    .expect("generate an attributable Verus artifact")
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
            Rule::Add => exact.replacen(" + ", " - ", 1),
            Rule::One => "2int".to_owned(),
            Rule::Convert => format!("({exact} % 128int)"),
            Rule::Pre => exact.replace("old(self)", "final(self)"),
            Rule::Field(_) => "0int".to_owned(),
            Rule::EntryRange => exact.replace("1000int", "999int"),
            Rule::ExitRange => exact.replace("1000int", "1001int"),
        }
    }
}

#[trace("FR-059-AC-1", "FR-059-AC-3", "FR-059-AC-5", "FSpec-FR-350-AC-7")]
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

#[trace("FR-059-AC-1", "FR-059-AC-3", "FR-059-AC-5", "FSpec-FR-350-AC-7")]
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

#[trace("FR-059-AC-3", "FR-059-AC-5", "FSpec-FR-350-AC-7")]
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
