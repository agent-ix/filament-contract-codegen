//! Controls for the `kani-mutations` target (FR-055, TC-069). A stand-in `cargo-kani` on `PATH`
//! and a stand-in test runner exercise the target's control flow; the installed-Kani run
//! (FR-055-AC-7, and AC-1 against real proofs) is made separately in the Kani lane.

use ix_trace_rs::trace;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_SANDBOX: AtomicU64 = AtomicU64::new(0);

/// The stand-in runner receives the owning proof as its last argument and judges it by name:
/// `ok` rejects the injected defect, `survive` verifies it, `silent` exits non-zero without the
/// rejection marker (a compile error), `diagnostic` prints a prefixed marker from a failing
/// diagnostic, and `hang` never finishes. It also requires that the mutant replacement reached
/// the scratch copy it runs in.
const RUNNER: &str = r##"#!/usr/bin/env bash
proof="${@: -1}"
[ -n "$RUNNER_LOG" ] && echo "$proof" >> "$RUNNER_LOG"
[ -n "$RUNNER_PID" ] && echo "$$" > "$RUNNER_PID"
grep -q 'MUTATED' src/lib.rs || { echo 'replacement was not injected'; exit 9; }
case "$proof" in
  *ok*) echo 'VERIFICATION:- FAILED'; exit 101 ;;
  *survive*) echo 'VERIFICATION:- SUCCESSFUL'; exit 0 ;;
  *silent*) echo 'error[E0425]: cannot find value'; exit 101 ;;
  *diagnostic*) echo 'running 1 test'; cat "$DIAGNOSTIC_FILE"; echo 'test result: FAILED. 0 passed; 1 failed'; exit 101 ;;
  *zero*) echo 'running 0 tests'; echo 'test result: ok. 0 passed'; exit 0 ;;
  *embed*) echo 'running 1 test'; echo "panicked: ProofNotVerified { tail: \"CBMC failed\nVERIFICATION:- FAILED\" } VERIFICATION:- FAILED"; echo 'test result: FAILED. 0 passed; 1 failed'; exit 101 ;;
  *ranbuild*) echo 'running 1 test'; echo "panicked at x: error[E0308] could not compile"; exit 101 ;;
  *huge*) echo 'running 1 test'; head -c 100000 /dev/zero | tr '\0' 'x'; echo; exit 101 ;;
  *panic*) echo 'running 1 test'; for i in $(seq 1 100); do echo "line $i"; done; echo "thread 'x' panicked at tests/it/k.rs:1:1:"; echo 'test result: FAILED. 0 passed; 1 failed'; exit 101 ;;
  *hang*) sleep 60 ;;
  *weak*) if grep -q TRIVIAL src/harness.txt; then echo 'VERIFICATION:- SUCCESSFUL'; exit 0; fi; echo 'VERIFICATION:- FAILED'; exit 101 ;;
esac
"##;

struct Sandbox {
    root: PathBuf,
    bin: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cg-kani-mutations-{}-{}",
            std::process::id(),
            NEXT_SANDBOX.fetch_add(1, Ordering::Relaxed)
        ));
        let bin = root.join("bin");
        fs::create_dir_all(&bin).expect("stand-in directory");
        fs::create_dir_all(root.join("src")).expect("source directory");
        fs::write(
            root.join("src/lib.rs"),
            "fn a() { ORIGINAL }\nfn b() { OTHER }\n",
        )
        .expect("source");
        let sandbox = Self { root, bin };
        fs::write(
            sandbox.root.join("src/harness.txt"),
            "assert!(real_proposition)\n",
        )
        .expect("harness");
        sandbox.executable("cargo-kani", "#!/bin/sh\nexit 0\n");
        sandbox.executable("runner", RUNNER);
        sandbox
    }

    fn executable(&self, name: &str, contents: &str) {
        let path = self.bin.join(name);
        fs::write(&path, contents).expect("write stand-in");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    fn declare(&self, entries: &[(&str, &str)]) {
        let rows: Vec<String> = entries
            .iter()
            .map(|(anchor, proof)| {
                format!(
                    r#"{{"file":"src/lib.rs","anchor":"{anchor}","replacement":"MUTATED","proof":"{proof}"}}"#
                )
            })
            .collect();
        fs::write(
            self.root.join("mutants.json"),
            format!("[{}]", rows.join(",")),
        )
        .expect("declaration");
    }

    fn run(&self, timeout: u32, budget: u32, with_kani: bool) -> Output {
        let path = if with_kani {
            format!("{}:/usr/bin:/bin", self.bin.display())
        } else {
            "/usr/bin:/bin".into()
        };
        Command::new(env!("CARGO_BIN_EXE_cg_gates"))
            .args([
                "kani-mutations",
                "mutants.json",
                &timeout.to_string(),
                &budget.to_string(),
                "--",
            ])
            .arg(self.bin.join("runner"))
            .env("PATH", path)
            .env("RUNNER_LOG", self.root.join("invocations"))
            .env("RUNNER_PID", self.root.join("pid"))
            .env("DIAGNOSTIC_FILE", self.root.join("diagnostic.txt"))
            .current_dir(&self.root)
            .output()
            .expect("run the target")
    }

    fn invocations(&self) -> String {
        fs::read_to_string(self.root.join("invocations")).unwrap_or_default()
    }

    fn source(&self) -> String {
        fs::read_to_string(self.root.join("src/lib.rs")).expect("source")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn three_ok(sandbox: &Sandbox) {
    sandbox.declare(&[
        ("ORIGINAL", "m::ok_1"),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
}

#[trace("FR-055-AC-1", "FR-055-AC-2", "TC-069")]
#[test]
fn every_rejected_mutant_passes_is_listed_and_leaves_the_tree_untouched() {
    let sandbox = Sandbox::new();
    three_ok(&sandbox);
    let before = sandbox.source();
    let output = sandbox.run(30, 120, true);
    assert!(output.status.success(), "{}{}", out(&output), err(&output));
    let text = out(&output);
    for proof in ["m::ok_1", "m::ok_2", "m::ok_3"] {
        let line = text
            .lines()
            .find(|l| l.contains(&format!("harness={proof} ")))
            .unwrap_or_else(|| panic!("a line for {proof}: {text}"));
        assert!(
            line.contains("mutant=src/lib.rs") && line.ends_with("outcome=pass"),
            "{line}"
        );
    }
    assert!(
        text.contains("total=3 pass=3 fail=0 malformed=0 unavailable=0"),
        "{text}"
    );
    assert_eq!(
        sandbox.source(),
        before,
        "the working tree is byte-identical"
    );
    assert!(!sandbox.source().contains("MUTATED"));
}

#[trace("FR-055-AC-3", "TC-069")]
#[test]
fn ci_does_not_reach_kani_mutations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dry = Command::new("make")
        .args(["-n", "ci"])
        .current_dir(root)
        .output()
        .expect("make dry run");
    assert!(dry.status.success(), "{}", err(&dry));
    assert!(!out(&dry).contains("kani-mutations"));
    let makefile = fs::read_to_string(root.join("Makefile")).expect("Makefile");
    let ci = makefile
        .lines()
        .find(|l| l.starts_with("ci:"))
        .expect("ci target");
    assert!(!ci.contains("kani-mutations"));
    let target = Command::new("make")
        .args(["-n", "kani-mutations"])
        .current_dir(root)
        .output()
        .expect("make dry run");
    assert!(out(&target).contains("kani-mutations"), "the target exists");
}

#[trace("FR-055-AC-4", "TC-069")]
#[test]
fn a_surviving_mutant_is_fail_and_exits_non_zero() {
    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::ok_1"),
        ("OTHER", "m::survive_2"),
        ("fn a", "m::ok_3"),
    ]);
    let output = sandbox.run(30, 120, true);
    assert!(!output.status.success());
    let text = out(&output);
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::survive_2 ") && l.ends_with("outcome=fail")),
        "{text}"
    );
    assert!(text.contains("total=3 pass=2 fail=1"), "{text}");
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn absent_or_repeated_anchors_are_malformed_and_other_failures_are_fail() {
    let sandbox = Sandbox::new();
    // `fn` occurs twice in the source; `ABSENT` never.
    sandbox.declare(&[
        ("ABSENT", "m::ok_1"),
        ("fn ", "m::ok_2"),
        ("ORIGINAL", "m::silent_3"),
    ]);
    let output = sandbox.run(30, 120, true);
    assert_eq!(output.status.code(), Some(1));
    let text = out(&output);
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::ok_1 ") && l.ends_with("outcome=malformed")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::ok_2 ") && l.ends_with("outcome=malformed")),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::silent_3 ") && l.ends_with("outcome=fail")),
        "{text}"
    );
    assert!(text.contains("total=3 pass=0 fail=1 malformed=2"), "{text}");
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn a_missing_listed_source_file_is_malformed_and_fails_without_running_the_proof() {
    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::ok_1"),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
    let declaration = sandbox.root.join("mutants.json");
    let text = fs::read_to_string(&declaration).expect("declaration");
    fs::write(&declaration, text.replace("src/lib.rs", "src/missing.rs"))
        .expect("replace listed source path");

    let output = sandbox.run(30, 120, true);
    assert_eq!(output.status.code(), Some(1), "{}", out(&output));
    let text = out(&output);
    assert_eq!(text.matches("outcome=malformed").count(), 3, "{text}");
    assert!(text.contains("total=3 pass=0 fail=0 malformed=3"), "{text}");
    assert_eq!(sandbox.invocations(), "", "no proof ran for a missing file");
}

#[trace("FR-055-AC-10", "TC-069")]
#[test]
fn a_mutant_past_the_timeout_and_a_run_past_the_budget_are_fail() {
    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::hang_1"),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
    let output = sandbox.run(1, 120, true);
    assert!(!output.status.success());
    let text = out(&output);
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::hang_1 ") && l.ends_with("outcome=fail")),
        "{text}"
    );
    assert!(text.contains("total=3 pass=2 fail=1"), "{text}");

    // A budget of zero is spent before any mutant runs, so every one is a fail.
    three_ok(&sandbox);
    let output = sandbox.run(30, 0, true);
    assert!(!output.status.success());
    assert!(
        out(&output).contains("total=3 pass=0 fail=3"),
        "{}",
        out(&output)
    );
}

#[trace("FR-055-AC-6", "TC-069")]
#[test]
fn without_cargo_kani_every_mutant_is_unavailable_and_nothing_runs() {
    let sandbox = Sandbox::new();
    three_ok(&sandbox);
    let output = sandbox.run(30, 120, false);
    assert!(!output.status.success());
    let text = out(&output);
    assert_eq!(
        text.lines()
            .filter(|l| l.ends_with("outcome=unavailable"))
            .count(),
        3,
        "{text}"
    );
    assert!(
        text.contains("total=3 pass=0 fail=0 malformed=0 unavailable=3"),
        "{text}"
    );
    assert_eq!(sandbox.invocations(), "", "the runner was never invoked");
}

#[trace("FR-055-AC-8", "TC-069")]
#[test]
fn the_target_is_documented_as_a_standalone_gate_beside_kani_gate() {
    let makefile = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Makefile"))
        .expect("Makefile");
    assert!(makefile.contains("make kani-mutations   - Require every declared mutant"));
    assert!(makefile.contains("standalone, never part of `make ci`, a Kani-affecting merge gate"));
}

#[trace("FR-055-AC-9", "TC-069")]
#[test]
fn fewer_than_three_declared_mutants_is_refused_with_exit_two_and_runs_nothing() {
    let sandbox = Sandbox::new();
    for entries in [
        &[][..],
        &[("ORIGINAL", "m::ok_1"), ("OTHER", "m::ok_2")][..],
    ] {
        sandbox.declare(entries);
        let output = sandbox.run(30, 120, true);
        assert_eq!(output.status.code(), Some(2), "{}", err(&output));
        assert!(err(&output).contains("refused"), "{}", err(&output));
        assert!(!out(&output).contains("outcome="), "nothing ran");
        assert_eq!(sandbox.invocations(), "", "the runner was never invoked");
    }
}

#[trace("FR-055-AC-9", "TC-069")]
#[test]
fn the_shipped_declaration_holds_at_least_three_complete_entries_with_unique_anchors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(root.join("scripts/kani-mutants.json")).expect("declaration");
    let entries: Vec<serde_json::Value> = serde_json::from_str(&text).expect("declaration JSON");
    assert!(entries.len() >= 3);
    for entry in &entries {
        let field = |name| {
            entry[name]
                .as_str()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| panic!("{name} in {entry}"))
        };
        let source = fs::read_to_string(root.join(field("file"))).expect("mutant source file");
        assert_eq!(
            source.matches(field("anchor")).count(),
            1,
            "anchor occurs once: {entry}"
        );
        assert_ne!(field("anchor"), field("replacement"));
        field("proof");
    }
}

#[trace("FR-055-AC-7", "TC-069")]
#[test]
fn a_weakened_harness_makes_its_mutant_fail_and_restoring_it_returns_zero() {
    // Control flow only: the stand-in verifies the mutant exactly while the harness is trivial.
    // The same flow through installed Kani runs in the Kani lane.
    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::weak_1"),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
    let harness = sandbox.root.join("src/harness.txt");
    let healthy = fs::read_to_string(&harness).expect("harness");

    fs::write(&harness, "assert!(TRIVIAL)\n").expect("weaken");
    let weakened = sandbox.run(30, 120, true);
    assert!(!weakened.status.success());
    assert!(
        out(&weakened)
            .lines()
            .any(|l| l.contains("harness=m::weak_1 ") && l.ends_with("outcome=fail")),
        "{}",
        out(&weakened)
    );

    fs::write(&harness, healthy).expect("restore");
    let restored = sandbox.run(30, 120, true);
    assert!(restored.status.success(), "{}", out(&restored));
}

#[trace("FR-055-AC-1", "TC-069")]
#[test]
fn a_termination_signal_kills_the_runner_group_and_removes_the_scratch() {
    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::hang_1"),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
    let tmp = sandbox.root.join("tmp");
    fs::create_dir(&tmp).expect("tmp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_cg_gates"))
        .args(["kani-mutations", "mutants.json", "60", "600", "--"])
        .arg(sandbox.bin.join("runner"))
        .env("PATH", format!("{}:/usr/bin:/bin", sandbox.bin.display()))
        .env("TMPDIR", &tmp)
        .env("RUNNER_PID", sandbox.root.join("pid"))
        .current_dir(&sandbox.root)
        .spawn()
        .expect("start the target");
    let pid_file = sandbox.root.join("pid");
    let started = std::time::Instant::now();
    while !pid_file.exists() {
        assert!(started.elapsed().as_secs() < 30, "the runner started");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let runner: String = fs::read_to_string(&pid_file)
        .expect("pid")
        .trim()
        .to_owned();
    Command::new("kill")
        .arg(child.id().to_string())
        .status()
        .expect("kill");
    let status = child.wait().expect("exit");
    assert!(!status.success());
    assert_eq!(
        fs::read_dir(&tmp).expect("tmp").count(),
        0,
        "the scratch root was removed"
    );
    let gone = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        !Path::new(&format!("/proc/{runner}")).exists()
    });
    assert!(gone, "the runner process was killed");
}

#[trace("FR-055-AC-9", "TC-069")]
#[test]
fn no_shipped_anchor_lies_in_cfg_test_code() {
    struct TestRanges(Vec<(usize, usize)>);
    impl<'ast> syn::visit::Visit<'ast> for TestRanges {
        fn visit_item(&mut self, item: &'ast syn::Item) {
            use syn::spanned::Spanned;
            let attrs: &[syn::Attribute] = match item {
                syn::Item::Mod(i) => &i.attrs,
                syn::Item::Fn(i) => &i.attrs,
                syn::Item::Impl(i) => &i.attrs,
                _ => &[],
            };
            if attrs.iter().any(|a| {
                a.path().is_ident("cfg")
                    && quote::ToTokens::to_token_stream(a)
                        .to_string()
                        .contains("test")
            }) {
                let span = item.span();
                self.0.push((span.start().line, span.end().line));
            } else {
                syn::visit::visit_item(self, item);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(root.join("scripts/kani-mutants.json")).expect("declaration");
    let entries: Vec<serde_json::Value> = serde_json::from_str(&text).expect("declaration JSON");
    for entry in &entries {
        let file = entry["file"].as_str().expect("file");
        let source = fs::read_to_string(root.join(file)).expect("source");
        let offset = source
            .find(entry["anchor"].as_str().expect("anchor"))
            .expect("anchor present");
        let line = source[..offset].matches('\n').count() + 1;
        let mut ranges = TestRanges(Vec::new());
        syn::visit::Visit::visit_file(&mut ranges, &syn::parse_file(&source).expect("parse"));
        assert!(
            ranges
                .0
                .iter()
                .all(|(start, end)| line < *start || line > *end),
            "{file}:{line} is inside cfg(test) code, which a production build never compiles"
        );
    }
}

fn stderr_of_fail(sandbox: &Sandbox, proof: &str) -> String {
    sandbox.declare(&[
        ("ORIGINAL", proof),
        ("OTHER", "m::ok_2"),
        ("fn a", "m::ok_3"),
    ]);
    let output = sandbox.run(30, 120, true);
    assert!(!output.status.success());
    err(&output)
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn a_fail_row_names_its_cause_exit_status_and_the_tail_of_the_output() {
    let sandbox = Sandbox::new();
    let survive = stderr_of_fail(&sandbox, "m::survive_1");
    assert!(
        survive.contains("surviving mutant") && survive.contains("exited exit status: 0"),
        "{survive}"
    );

    let compile = stderr_of_fail(&sandbox, "m::silent_1");
    assert!(
        compile.contains("did not compile") && compile.contains("error[E0425]"),
        "{compile}"
    );
    assert!(compile.contains("exited exit status: 101"), "{compile}");

    let zero = stderr_of_fail(&sandbox, "m::zero_1");
    assert!(zero.contains("matched no test"), "{zero}");

    let panic = stderr_of_fail(&sandbox, "m::panic_1");
    assert!(
        panic.contains("test ran and failed without Kani's rejection verdict"),
        "{panic}"
    );
    assert!(
        panic.contains("line 100") && panic.contains("panicked at"),
        "the tail is shown: {panic}"
    );
    assert!(
        !panic.contains("line 1\n") && !panic.contains("line 50\n"),
        "only the last 40 lines: {panic}"
    );
}

fn declared() -> Vec<serde_json::Value> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(root.join("scripts/kani-mutants.json")).expect("declaration");
    serde_json::from_str(&text).expect("declaration JSON")
}

#[trace("FR-055-AC-9", "TC-069")]
#[test]
fn every_shipped_mutant_still_parses_as_rust_once_injected() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for entry in declared() {
        let source =
            fs::read_to_string(root.join(entry["file"].as_str().expect("file"))).expect("source");
        let mutated = source.replacen(
            entry["anchor"].as_str().expect("anchor"),
            entry["replacement"].as_str().expect("replacement"),
            1,
        );
        syn::parse_file(&mutated).unwrap_or_else(|error| panic!("{entry} does not parse: {error}"));
    }
}

#[trace("FR-055-AC-1", "TC-069")]
#[test]
fn every_owning_proof_is_an_ignored_lane_test_that_prints_the_verdict_on_failure() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for entry in declared() {
        let proof = entry["proof"].as_str().expect("proof");
        let (module, name) = proof.rsplit_once("::").expect("module::test");
        // A packaged entry names a unit test of that crate; the others name an `it` module.
        let path = entry["package"].as_str().map_or_else(
            || format!("tests/it/{module}.rs"),
            |package| {
                format!(
                    "crates/{}/src/{}.rs",
                    package.trim_start_matches("filament-codegen-"),
                    module.replace("::", "/")
                )
            },
        );
        let source = fs::read_to_string(root.join(path)).expect("test module");
        let start = source
            .find(&format!("fn {name}()"))
            .unwrap_or_else(|| panic!("{proof} exists"));
        let head = &source[..start];
        assert!(
            head[head.len().saturating_sub(300)..].contains("#[ignore"),
            "{proof} is a lane test"
        );
        let body = &source[start..start + source[start..].find("\n}\n").expect("end of the test")];
        assert!(
            entry["expected_failure"].as_str().is_some()
                || body.contains("verified_or_print_verdict")
                || body.contains("assert_native_generator_mutant_falsified"),
            "{proof} prints Kani's verdict when the proof fails"
        );
        assert!(
            !body.contains(".expect(\"verified proof"),
            "{proof} has no bare expect on the proof"
        );
    }
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn marker_inside_a_prefixed_failing_diagnostic_never_earns_mutation_credit() {
    const MARKER: &str = "VERIFICATION:- FAILED";

    let sandbox = Sandbox::new();
    sandbox.declare(&[
        ("ORIGINAL", "m::diagnostic_1"),
        ("OTHER", "m::diagnostic_2"),
        ("fn a", "m::diagnostic_3"),
    ]);
    let diagnostic = crate::integer_division_harness::prefix_kani_diagnostic(
        "Kani stdout",
        "CBMC failed\nVERIFICATION:- FAILED",
    );
    assert!(
        diagnostic.contains("  | VERIFICATION:- FAILED"),
        "{diagnostic}"
    );
    assert!(
        !diagnostic.lines().any(|line| line.trim_end() == MARKER),
        "a diagnostic line must not equal the gate marker: {diagnostic}"
    );
    fs::write(sandbox.root.join("diagnostic.txt"), diagnostic).expect("diagnostic output");

    let output = sandbox.run(30, 120, true);
    let text = out(&output);
    assert_eq!(output.status.code(), Some(1), "{}{}", text, err(&output));
    assert!(
        text.contains("total=3 pass=0 fail=3 malformed=0 unavailable=0"),
        "{text}"
    );
    assert!(
        text.lines()
            .filter(|line| line.contains("outcome="))
            .all(|line| line.ends_with("outcome=fail")),
        "{text}"
    );
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn only_a_line_that_is_exactly_the_verdict_rejects_a_mutant() {
    let sandbox = Sandbox::new();
    // A panic line quoting Kani's console, which ends with the same words, is not a rejection.
    let embedded = stderr_of_fail(&sandbox, "m::embed_1");
    assert!(
        embedded.contains("test ran and failed without Kani's rejection verdict"),
        "{embedded}"
    );
    let text = out(&sandbox.run(30, 120, true));
    assert!(
        text.lines()
            .any(|l| l.contains("harness=m::embed_1 ") && l.ends_with("outcome=fail")),
        "{text}"
    );
    // libtest prints `test name ... ` unterminated before the test's output, so the test starts a line.
    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/kani_obligations.rs"),
    )
    .expect("source");
    assert!(source.contains("println!();\n        println!(\"{verdict}\");"));
}

#[trace("FR-055-AC-5", "TC-069")]
#[test]
fn a_test_that_ran_is_not_reported_as_a_compile_failure_and_the_tail_is_bounded() {
    let sandbox = Sandbox::new();
    let ran = stderr_of_fail(&sandbox, "m::ranbuild_1");
    assert!(
        ran.contains("the test ran and failed") && !ran.contains("did not compile"),
        "{ran}"
    );
    let huge = stderr_of_fail(&sandbox, "m::huge_1");
    assert!(
        huge.len() < 12_000,
        "the tail is bounded by bytes: {}",
        huge.len()
    );
}
