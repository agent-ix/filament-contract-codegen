//! FR-015-AC-132 and FR-015-AC-151: the controls of the V2 clause fixture
//! `result = (amount < 1000 implies amount + 1 <= 1000)` over `amount: Int[0, 1000]`.
//!
//! The package is compiled from the FSL source of `Twin::with_bounded_amount_implication`; the
//! sealed harness is what `negotiate_kani_native_obligations` generates for it. The default lane
//! runs the exhaustive host enumeration of all 1001 values (no Kani launch), the sealed
//! `amount_current = 999` playback and the enumeration-record checks. The `kani` lane
//! (`#[ignore]`, run one at a time by `make kani`, whose `kani_obligations` filter this module's
//! name matches) runs the installed controls through CG's runner, the two-phase run of
//! FR-017-AC-63. The installed AC-119 selectors stage the operation function from its FSL-authored
//! checked node, check its Exact lock offline, and link the generated subject crate into the clause
//! harness; they do not use the older handwritten subject stand-in.
//!
//! The owner mutants are made in isolated copies of the locked `filament-exact` and
//! `filament-contract-runtime` checkouts under the scratch directory; the shared checkouts are never
//! edited.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use filament_contract_codegen::oracle::function::kani_harness::{
    KaniBodyResources, KaniFunctionSource, KaniReaderEvidence, KaniSourceUnit,
};
use filament_contract_codegen::{
    execute_kani_concrete_playback, execute_kani_obligation, generate_kani_function_harness,
    negotiate_kani_native_obligations, KaniConcretePlayback, KaniConcretePlaybackOutcome,
    KaniExecutionRequest, KaniFunctionRequest, KaniInconclusiveReason, KaniInstallation,
    KaniObligationOutcome, KaniObligationRequest, KaniRunOutcome, KaniV2ClauseObligationHarness,
    MemoryObservation, MemoryUnit, ObligationItem, PeakMemorySource, PeakReading, ProofCeilings,
};
use filament_contract_model::{
    CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    OperationBody,
};
use fsl_replay_base::bounds::ReplayLimits;
use ix_trace_rs::trace;

use super::kani_obligations_state_frame::native_twin::Twin;
use crate::scratch_crate::{
    agreement_target, lock_agreement_build, resolve_seeded_lock, runtime_dependency,
    write_manifest, TemporaryDirectory,
};

const DOMAIN_SIZE: usize = 1001;
const IR917_MIXED_CONDITION: &str =
    "result = ((amount < 1000 implies amount + 1 <= 1000) and self.balance >= 0)";
const HEALTHY_SUBJECT: &str = "filament_contract_runtime::operators::implies_short_circuit(amount < 1000, || amount + 1 <= 1000)";
const ARITHMETIC_MESSAGE: &str = "arithmetic subterm agrees with independent i128 expectation";
const EXACT_SITE: &str = "left.0.checked_add(right.0)";
const HELPER_SITE: &str =
    "    if antecedent {\n        consequent()\n    } else {\n        R::from(true)\n    }";

/// The ceilings of the installed runs: the 24 GiB cgroup of the measurements and 30 minutes.
const INSTALLED_CEILINGS: ProofCeilings = ProofCeilings {
    memory_bytes: std::num::NonZeroU64::new(24 * 1024 * 1024 * 1024).unwrap(),
    wall_clock: Duration::from_secs(30 * 60),
};

/// The reviewed AC-119 Titan lane: 16 GB is the request's decimal byte amount.
const FUNCTION_PIPELINE_CEILINGS: ProofCeilings = ProofCeilings {
    memory_bytes: std::num::NonZeroU64::new(16_000_000_000).unwrap(),
    wall_clock: Duration::from_secs(180),
};

const AMOUNT_FUNCTION_SOURCE: &str =
    "body DepositBody using v on Bank::Account::deposit(amount) { amount < 1000 implies amount + 1 <= 1000 }\n";

/// The host stand-in for the `kani` crate. `any` yields the bytes `concrete_playback_run`
/// queued, `assume(false)` panics so that it fails its value, and `cover!` does nothing.
pub(crate) const HOST_KANI: &str = r#"
mod kani {
    use std::cell::RefCell;
    thread_local! { static QUEUE: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) }; }
    pub trait Arbitrary: Sized { fn from_bytes(bytes: &[u8]) -> Self; }
    impl Arbitrary for i64 {
        fn from_bytes(bytes: &[u8]) -> Self { i64::from_le_bytes(bytes.try_into().expect("eight bytes")) }
    }
    pub fn any<T: Arbitrary>() -> T {
        QUEUE.with(|queue| T::from_bytes(&queue.borrow_mut().remove(0)))
    }
    pub fn assert(condition: bool, message: &str) { assert!(condition, "{message}"); }
    pub fn assume(condition: bool) { assert!(condition, "kani::assume failed"); }
    pub fn concrete_playback_run(values: Vec<Vec<u8>>, proof: fn()) {
        QUEUE.with(|queue| *queue.borrow_mut() = values);
        proof();
    }
    macro_rules! cover { ($($tokens:tt)*) => {}; }
    pub(crate) use cover;
}
"#;

/// The appended enumeration: every value once, ascending, whatever an earlier value did. Each
/// value runs the unchanged harness body, then the compiled subject against an independent
/// `i128` expectation that calls neither the oracle nor the helper.
const ENUMERATION_TEST: &str = r#"
    #[test]
    fn enumerate_clause_domain() {
        std::panic::set_hook(Box::new(|_| {}));
        for amount_current in 0..=1000_i64 {
            let harness = std::panic::catch_unwind(|| {
                crate::kani::concrete_playback_run(
                    vec![vec![0; 8], vec![0; 8], amount_current.to_le_bytes().to_vec()],
                    prove_clause,
                )
            });
            let subject = std::panic::catch_unwind(|| crate::subject::check(amount_current));
            let expected = !(i128::from(amount_current) < 1000_i128) || (i128::from(amount_current) + 1_i128 <= 1000_i128);
            let agrees = matches!(subject, Ok(result) if result == expected);
            println!("\nENUM {amount_current} harness={} subject={agrees}", harness.is_ok());
        }
    }
"#;

/// The sealed-artifact playback at `amount_current = 999`: the unchanged subject returns
/// normally, then the sealed harness body runs on that value and must fail the generated
/// arithmetic assertion by its message.
fn playback_test() -> String {
    playback_test_with(true)
}

/// The playback test, with or without the preamble that first runs the compiled subject at 999.
fn playback_test_with(subject_preamble: bool) -> String {
    let preamble = if subject_preamble {
        "        assert!(crate::subject::check(999), \"the unchanged subject returns normally at 999\");\n"
    } else {
        ""
    };
    format!(
        "    #[test]\n    #[should_panic(expected = \"{ARITHMETIC_MESSAGE}\")]\n    fn playback_999() {{\n{preamble}        crate::kani::concrete_playback_run(vec![vec![0; 8], vec![0; 8], 999_i64.to_le_bytes().to_vec()], prove_clause);\n    }}\n"
    )
}

/// FR-015-AC-151, the carrier half of the pipeline-compiled subject: the FSL source of the clause
/// fixture, with the authored `deposit` body, compiles to a package whose `operation_bodies` row
/// names the body as a function node of the checked graph. CG has no step that renders that node
/// into the `crate::subject` module yet, so the executed runs keep the test-written subject.
#[trace("FR-015-AC-151", "TC-025")]
#[test]
fn the_fsl_source_of_the_clause_fixture_carries_the_deposit_body_as_a_function_node() {
    use filament_contract_model::OperationBody;
    let (package, _) = Twin::with_bounded_amount_implication()
        .with_model_profile_declaration(
            "body DepositBody using v on Bank::Account::deposit(amount) { amount < 1000 implies amount + 1 <= 1000 }\n",
        )
        .emitted_package("BalanceNeverDrops");
    let rows = package
        .operation_body_rows()
        .expect("the package carries the operation_bodies member");
    let row = rows
        .iter()
        .find(|row| &*row.operation == "deposit")
        .expect("a row for the deposit operation");
    let OperationBody::Function { node } = &row.body else {
        panic!(
            "the authored deposit body is a function node: {:?}",
            row.body
        );
    };
    let graph = package.resolved_graph();
    let body = graph
        .nodes
        .iter()
        .find(|candidate| candidate.node_id == *node)
        .expect("the body node is in the checked graph");
    // The row is the authored operation's: it is declared on the Account type, and the node is
    // the function whose body is the authored implication over the amount parameter.
    let declaring = graph
        .nodes
        .iter()
        .find(|candidate| candidate.node_id == row.declaring)
        .expect("the declaring node is in the checked graph");
    assert!(
        format!("{declaring:?}").contains("Account"),
        "declared on the Account type: {declaring:?}"
    );
    assert_eq!(&*body.node_tag, "function", "{:?}", body.node_tag);
    let content = format!("{:?}", body.body);
    assert!(
        content.contains("filament.op.boolean.implies") && content.contains("Name(\"amount\")"),
        "the body is the authored implication over the amount parameter: {content}"
    );
}

fn fixture() -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_implication_condition(IR917_MIXED_CONDITION);
    fixture_with_link(twin, "BalanceNeverDrops")
}

fn fixture_with_ceilings(ceilings: ProofCeilings) -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_implication_condition(IR917_MIXED_CONDITION);
    fixture_with_relation_and_ceilings(
        twin,
        "BalanceNeverDrops",
        ceilings,
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance" means Int[0, 1000]; audit to "audit" means Int[0, 1000]; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit_by_amount_result" receiver "self" (amount to "amount" means Int[0, 1000]);
}
"#,
    )
}

fn fixture_of(twin: Twin, clause_name: &str) -> KaniV2ClauseObligationHarness {
    let (package, clause) = twin.emitted_package(clause_name);
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: INSTALLED_CEILINGS,
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the clause negotiates");
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the clause fixture emits a harness");
    };
    assert_eq!(v2_clause_harnesses.len(), 1, "one contract harness");
    v2_clause_harnesses.remove(0)
}

fn fixture_with_link(twin: Twin, clause_name: &str) -> KaniV2ClauseObligationHarness {
    fixture_with_link_and_ceilings(twin, clause_name, INSTALLED_CEILINGS)
}

fn fixture_with_link_and_ceilings(
    twin: Twin,
    clause_name: &str,
    ceilings: ProofCeilings,
) -> KaniV2ClauseObligationHarness {
    fixture_with_relation_and_ceilings(
        twin,
        clause_name,
        ceilings,
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit_by_amount_result" receiver "self" (amount to "amount");
}
"#,
    )
}

fn fixture_with_relation_and_ceilings(
    twin: Twin,
    clause_name: &str,
    ceilings: ProofCeilings,
    relation: &str,
) -> KaniV2ClauseObligationHarness {
    let link = super::kani_obligations_state_frame::capture_recipe::bound_link::link_for(
        &twin,
        clause_name,
        relation,
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    );
    let (package, clause) = twin.emitted_package(clause_name);
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: Some(link.as_link()),
        dependencies: None,
    };
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings,
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the linked mixed clause negotiates");
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the linked mixed clause emits a harness");
    };
    assert_eq!(v2_clause_harnesses.len(), 1, "one linked contract harness");
    v2_clause_harnesses.remove(0)
}

fn result_only_without_object() -> KaniObligationOutcome {
    let (package, clause) =
        Twin::with_bounded_result_postcondition().emitted_package("DepositResult");
    let item = ObligationItem::V2Clause {
        package: &package,
        clause: &clause,
        claim: &crate::common::v2_claim::claim_for(&package, &clause),
        link: None,
        dependencies: None,
    };
    negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: INSTALLED_CEILINGS,
            items: &[item],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("an unlinked result-only package is a typed disposition")
}

#[trace("FR-025-AC-11", "FR-025-AC-12", "TC-036")]
#[test]
fn result_only_clause_without_an_object_link_keeps_the_missing_binding_refusal() {
    let outcome = result_only_without_object();
    assert!(matches!(
        &outcome.records()[0].disposition,
        filament_contract_codegen::ObligationDisposition::Unsupported {
            reason: filament_contract_codegen::UnsupportedObligation::RuleFunction { source }
        } if format!("{:?}", source.code) == "MissingBinding"
    ));
    assert!(matches!(
        &outcome,
        KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            ..
        } if v2_clause_harnesses.is_empty()
    ));
}

/// Scratch crates provide the linked operation with the same receiver shape as the admitted
/// FSL export. Its result delegates to the existing subject expression so the legacy mutant
/// controls continue to vary only that expression.
pub(crate) fn linked_account_module() -> &'static str {
    r#"
extern crate self as filament_user_crate;
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account {
    pub fn deposit_by_amount_result(&mut self, amount: i64) -> bool {
        self.balance = self.balance.saturating_add(amount).min(1000);
        crate::subject::check(amount)
    }
}
"#
}

fn linked_account_module_with_factory() -> String {
    r#"
extern crate self as filament_user_crate;
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account {
    pub fn deposit_by_amount_result(&mut self, amount: i64) -> bool {
        self.balance = self.balance.saturating_add(amount).min(1000);
        #[cfg(kani)] {
            use filament_exact::{LimitKind, Meter, Outcome, ScalarLimits, Value};
            let limits = ScalarLimits {
                integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX,
                text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX,
                unit_edges: u64::MAX, value_occurrences: u64::MAX, work_units: u64::MAX,
                result_units: u64::MAX, projection_bytes: u64::MAX,
            };
            let mut meter = Meter::new(limits);
            let result = ir1548_function_oracle::subject::apply(amount, &mut meter)
                .expect("the checked operation BodyFactory applies");
            assert!(meter.consumed(LimitKind::WorkUnits) > 0, "the caller meter funds the body");
            match result {
                Outcome::Completed(Value::Boolean(value)) => value,
                other => panic!("the checked operation returns a typed Boolean Value: {other:?}"),
            }
        }
        #[cfg(not(kani))] {
            crate::subject::check(amount)
        }
    }
}
"#
    .to_owned()
}

pub(crate) fn subject_module(body: &str) -> String {
    format!("\npub mod subject {{\n    pub fn check(amount: i64) -> bool {{ {body} }}\n}}\n")
}

/// `sealed` with `appended` inside the generated module, immediately before its closing brace.
pub(crate) fn append_inside_module(sealed: &str, appended: &str) -> String {
    let close = sealed.rfind('}').expect("the generated module closes");
    format!("{}{appended}{}", &sealed[..close], &sealed[close..])
}

/// `with_appended` less exactly the appended bytes.
pub(crate) fn remove_appended(with_appended: &str, appended: &str) -> String {
    assert_eq!(
        with_appended.matches(appended).count(),
        1,
        "the appended bytes occur once"
    );
    with_appended.replacen(appended, "", 1)
}

/// The sealed text as a host crate source: only the two attribute lines are replaced; the draw,
/// the assumption, the cover and every assertion are the generated ones.
pub(crate) fn host_source(sealed: &str) -> String {
    assert_eq!(sealed.matches("#[cfg(kani)]\n").count(), 1);
    assert_eq!(sealed.matches("#[kani::proof]\n").count(), 1);
    sealed
        .replacen("#[cfg(kani)]\n", "", 1)
        .replacen("#[kani::proof]\n", "", 1)
}

/// A mutation of an owner crate's source file, made in an isolated copy.
pub(crate) struct OwnerMutation {
    package: &'static str,
    file: &'static str,
    original: &'static str,
    mutated: &'static str,
}

const PLUS_ONE: OwnerMutation = OwnerMutation {
    package: "filament-exact",
    file: "src/native_integer.rs",
    original: EXACT_SITE,
    mutated: "left.0.checked_add(right.0)?.checked_add(1)",
};
const LEFT_ONLY: OwnerMutation = OwnerMutation {
    package: "filament-exact",
    file: "src/native_integer.rs",
    original: EXACT_SITE,
    mutated: "Some(left.0)",
};
const HELPER_FALSE: OwnerMutation = OwnerMutation {
    package: "filament-contract-runtime",
    file: "src/operators.rs",
    original: HELPER_SITE,
    mutated: "    let _ = (antecedent, consequent);\n    R::from(false)",
};

fn locked_package_directory(package: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let manifest = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == package)
        .unwrap_or_else(|| panic!("CG's lock names {package}"))["manifest_path"]
        .as_str()
        .unwrap()
        .to_owned();
    Path::new(&manifest).parent().unwrap().to_path_buf()
}

fn copy_directory(from: &Path, to: &Path) {
    let status = Command::new("cp")
        .arg("-r")
        .arg(from)
        .arg(to)
        .status()
        .expect("copy the locked owner checkout");
    assert!(status.success());
    let status = Command::new("chmod")
        .args(["-R", "u+w"])
        .arg(to)
        .status()
        .expect("make the isolated copy writable");
    assert!(status.success());
}

/// One scratch crate: the generated source with a subject, optionally resolved against an
/// isolated, mutated owner checkout.
pub(crate) struct ScratchCrate {
    pub(crate) directory: TemporaryDirectory,
    _generated_function_oracle: Option<TemporaryDirectory>,
}

impl ScratchCrate {
    /// An Exact-free scratch crate for generated machine-integer harnesses whose source has no
    /// runtime or semantic-value imports. Keeping the dependency closure empty is part of the
    /// native Kani control.
    pub(crate) fn new_native(label: &str, lib: &str) -> Self {
        let directory = TemporaryDirectory::new(label);
        let package = format!("ir1669-native-controls-{label}");
        let manifest = format!(
            "[package]\nname = \"{package}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n[workspace]\n"
        );
        write_manifest(&directory.path, &manifest);
        fs::write(
            directory.path.join("build.rs"),
            "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
        )
        .expect("write the native scratch build script");
        fs::write(directory.path.join("src/lib.rs"), lib).expect("write the native scratch source");
        resolve_seeded_lock(&directory.path);
        Self {
            directory,
            _generated_function_oracle: None,
        }
    }

    pub(crate) fn new(label: &str, lib: &str, owner: Option<&OwnerMutation>) -> Self {
        let directory = TemporaryDirectory::new(label);
        let mut patch = String::new();
        if let Some(mutation) = owner {
            let copy = directory.path.join("owner-mutant");
            copy_directory(&locked_package_directory(mutation.package), &copy);
            let file = copy.join(mutation.file);
            let text = fs::read_to_string(&file).expect("owner source");
            assert_eq!(
                text.matches(mutation.original).count(),
                1,
                "the mutation site occurs once in {}",
                mutation.file
            );
            fs::write(&file, text.replacen(mutation.original, mutation.mutated, 1))
                .expect("write the isolated mutant");
            patch = format!(
                "\n[patch.\"https://github.com/agent-ix/{0}\"]\n{0} = {{ path = \"owner-mutant\" }}\n",
                mutation.package
            );
        }
        // Cargo names the test executable and its fingerprint after the package, not its path, so
        // scratch crates sharing a package name would reuse one another's stale executable when a
        // test's sources are older than another's build. Each crate is named after its own label.
        let package = format!("ir1509-clause-controls-{label}");
        let manifest = format!(
            "[package]\nname = \"{package}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[dependencies]\n{}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n{patch}\n[workspace]\n",
            runtime_dependency(&["exact"]),
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::SEMANTIC_VALUE_DEPENDENCY_SOURCE
        );
        write_manifest(&directory.path, &manifest);
        fs::write(
            directory.path.join("build.rs"),
            "fn main() { println!(\"cargo:rustc-check-cfg=cfg(kani)\"); }\n",
        )
        .unwrap();
        fs::write(directory.path.join("src/lib.rs"), lib).unwrap();
        resolve_seeded_lock(&directory.path);
        if let Some(mutation) = owner {
            let resolved = locked_resolution(&directory.path, mutation.package);
            assert_eq!(
                resolved,
                directory.path.join("owner-mutant/Cargo.toml"),
                "{} must resolve to the isolated checkout",
                mutation.package
            );
        }
        Self {
            directory,
            _generated_function_oracle: None,
        }
    }

    /// `cargo test` of this crate on the host, returning its stdout.
    pub(crate) fn host_test(&self, filter: &str) -> (bool, String) {
        let build = lock_agreement_build();
        let output = Command::new(env!("CARGO"))
            .args(["test", "--locked", "--offline", "-j2", "--lib", filter])
            .args(["--", "--nocapture", "--test-threads=1"])
            .env("CARGO_TARGET_DIR", agreement_target())
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .current_dir(&self.directory.path)
            .output()
            .expect("run the host test");
        drop(build);
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        // A run that selected no test checked nothing: report it as a failure.
        (
            output.status.success() && !text.contains("running 0 tests"),
            text,
        )
    }
}

fn locked_resolution(directory: &Path, package: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .current_dir(directory)
        .output()
        .expect("scratch metadata");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let matching: Vec<_> = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["name"] == package)
        .collect();
    assert_eq!(matching.len(), 1, "one {package}");
    PathBuf::from(matching[0]["manifest_path"].as_str().unwrap())
}

/// The visited values and the per-value outcomes the enumeration printed.
#[derive(Debug, PartialEq)]
struct Visit {
    value: i64,
    harness_passed: bool,
    subject_agrees: bool,
}

fn parse_visits(output: &str) -> Vec<Visit> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("ENUM "))
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [value, harness, subject] = fields[..] else {
                panic!("malformed enumeration line `{line}`");
            };
            Visit {
                value: value.parse().expect("visited value"),
                harness_passed: harness.strip_prefix("harness=") == Some("true"),
                subject_agrees: subject.strip_prefix("subject=") == Some("true"),
            }
        })
        .collect()
}

/// The enumeration record of FR-017-AC-64, as printed JSON.
#[derive(Debug, PartialEq)]
struct EnumerationRecord {
    sequence_exact: bool,
    checked: usize,
    passed: usize,
    failing_inputs: Vec<i64>,
    clause: String,
}

fn enumeration_record(visits: &[Visit], clause: &str) -> EnumerationRecord {
    let failing_inputs: Vec<i64> = visits
        .iter()
        .filter(|visit| !(visit.harness_passed && visit.subject_agrees))
        .map(|visit| visit.value)
        .collect();
    let mut failing_inputs_sorted = failing_inputs.clone();
    failing_inputs_sorted.sort_unstable();
    failing_inputs_sorted.dedup();
    EnumerationRecord {
        sequence_exact: visits.iter().map(|visit| visit.value).eq(0..=1000_i64),
        checked: visits.len(),
        passed: visits.len() - failing_inputs.len(),
        failing_inputs: failing_inputs_sorted,
        clause: clause.to_owned(),
    }
}

const BANNED_TOKENS: [&str; 5] = ["Proved", "proved", "Verified", "verified", "Kani proof"];

/// The printed record: the fields and wording of FR-017-AC-64.
fn render_record(record: &EnumerationRecord) -> String {
    let rendered = serde_json::json!({
        "evidence_kind": "exhaustive_concrete_enumeration",
        "symbolic_proof": false,
        "domain": "Int[0, 1000]",
        "domain_size": DOMAIN_SIZE,
        "sequence_exact": record.sequence_exact,
        "checked": record.checked,
        "passed": record.passed,
        "failing_inputs": record.failing_inputs,
        "clause": record.clause,
        "wording": "enumeration evidence",
    });
    serde_json::to_string(&rendered).unwrap()
}

fn assert_record_wording(printed: &str) {
    for token in BANNED_TOKENS {
        assert!(
            !printed.contains(token),
            "the record must not contain `{token}`: {printed}"
        );
    }
    let value: serde_json::Value = serde_json::from_str(printed).expect("record JSON");
    assert_eq!(value["evidence_kind"], "exhaustive_concrete_enumeration");
    assert_eq!(value["symbolic_proof"], false);
    assert_eq!(value["domain"], "Int[0, 1000]");
    assert_eq!(value["domain_size"], 1001);
    assert!(value["wording"]
        .as_str()
        .unwrap()
        .contains("enumeration evidence"));
}

/// The enumeration of one scratch crate: builds it, runs the 1001 values, prints and returns its
/// record.
fn enumerate(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject_body: &str,
    owner: Option<&OwnerMutation>,
) -> EnumerationRecord {
    let sealed = &harness.rust.contents;
    let with_test = append_inside_module(sealed, ENUMERATION_TEST);
    assert_eq!(remove_appended(&with_test, ENUMERATION_TEST), *sealed);
    let lib = format!(
        "{}{HOST_KANI}{}{}",
        host_source(&with_test),
        subject_module(subject_body),
        linked_account_module()
    );
    let scratch = ScratchCrate::new(label, &lib, owner);
    let (success, output) = scratch.host_test("enumerate_clause_domain");
    assert!(success, "the enumeration test runs to completion: {output}");
    let visits = parse_visits(&output);
    assert!(
        !visits.is_empty(),
        "the enumeration visited no value: {output}"
    );
    let record = enumeration_record(&visits, &format!("{:?}", harness.identity.clause));
    let printed = render_record(&record);
    println!("ENUMERATION RECORD {label}: {printed}");
    assert_record_wording(&printed);
    record
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn the_healthy_clause_passes_all_1001_values_in_ascending_order() {
    let harness = fixture();
    let record = enumerate("ir1509-enum-healthy", &harness, HEALTHY_SUBJECT, None);
    assert!(record.sequence_exact);
    assert_eq!((record.checked, record.passed), (DOMAIN_SIZE, DOMAIN_SIZE));
    assert!(record.failing_inputs.is_empty());
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn compiled_subject_mutants_fail_exactly_their_values() {
    let harness = fixture();
    for (label, body, expected) in [
        (
            "ir1509-enum-plus-two",
            "filament_contract_runtime::operators::implies_short_circuit(amount < 1000, || amount + 2 <= 1000)",
            vec![999],
        ),
        (
            "ir1509-enum-strict",
            "filament_contract_runtime::operators::implies_short_circuit(amount < 1000, || amount + 1 < 1000)",
            vec![999],
        ),
        (
            "ir1509-enum-antecedent",
            "filament_contract_runtime::operators::implies_short_circuit(amount <= 1000, || amount + 1 <= 1000)",
            vec![1000],
        ),
    ] {
        let record = enumerate(label, &harness, body, None);
        assert!(record.sequence_exact, "{label}");
        assert_eq!(record.checked, DOMAIN_SIZE, "{label}");
        assert_eq!(record.failing_inputs, expected, "{label}");
        assert_eq!(record.passed, DOMAIN_SIZE - expected.len(), "{label}");
    }
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn the_helper_mutant_fails_every_value_from_zero() {
    let harness = fixture();
    let record = enumerate(
        "ir1509-enum-helper",
        &harness,
        HEALTHY_SUBJECT,
        Some(&HELPER_FALSE),
    );
    assert!(record.sequence_exact);
    assert_eq!(record.failing_inputs, (0..=1000).collect::<Vec<_>>());
    assert_eq!(record.passed, 0);
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn the_kernel_mutants_fail_through_the_generated_probe_at_0_through_999() {
    let harness = fixture();
    for (label, mutation) in [
        ("ir1509-enum-kernel-plus-one", &PLUS_ONE),
        ("ir1509-enum-kernel-left", &LEFT_ONLY),
    ] {
        let record = enumerate(label, &harness, HEALTHY_SUBJECT, Some(mutation));
        assert!(record.sequence_exact, "{label}");
        assert_eq!(record.checked, DOMAIN_SIZE, "{label}");
        assert_eq!(
            record.failing_inputs,
            (0..=999).collect::<Vec<_>>(),
            "{label}"
        );
    }
}

fn visits_of(values: impl IntoIterator<Item = i64>) -> Vec<Visit> {
    values
        .into_iter()
        .map(|value| Visit {
            value,
            harness_passed: true,
            subject_agrees: true,
        })
        .collect()
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn a_mutant_of_the_enumeration_fails_the_sequence_check() {
    let exact = enumeration_record(&visits_of(0..=1000), "clause");
    assert!(exact.sequence_exact);
    assert_eq!((exact.checked, exact.passed), (DOMAIN_SIZE, DOMAIN_SIZE));

    let omits_999 = enumeration_record(
        &visits_of((0..=1000).filter(|value| *value != 999)),
        "clause",
    );
    assert_eq!(omits_999.checked, 1000);
    assert!(!omits_999.sequence_exact);

    let twice_998 = enumeration_record(
        &visits_of((0..=1000).filter(|value| *value != 999).flat_map(|value| {
            if value == 998 {
                vec![998, 998]
            } else {
                vec![value]
            }
        })),
        "clause",
    );
    assert_eq!(twice_998.checked, 1001);
    assert!(!twice_998.sequence_exact);

    let out_of_order = enumeration_record(&visits_of((0..=1000).rev()), "clause");
    assert!(!out_of_order.sequence_exact);
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn a_record_renderer_that_prints_a_banned_token_fails_the_wording_check() {
    let record = enumeration_record(&visits_of(0..=1000), "clause");
    assert_record_wording(&render_record(&record));
    for token in BANNED_TOKENS {
        // The required phrase stays, so only the banned-token check can reject the record.
        let tainted = render_record(&record).replace(
            "enumeration evidence",
            &format!("enumeration evidence, {token}"),
        );
        assert!(tainted.contains("enumeration evidence"));
        let result = std::panic::catch_unwind(|| assert_record_wording(&tainted));
        let message = *result
            .expect_err("a banned token must fail the wording check")
            .downcast::<String>()
            .expect("formatted panic message");
        assert!(
            message.contains("the record must not contain"),
            "`{token}` is rejected by the banned-token check: {message}"
        );
    }
    let symbolic =
        render_record(&record).replace("\"symbolic_proof\":false", "\"symbolic_proof\":true");
    assert!(std::panic::catch_unwind(|| assert_record_wording(&symbolic)).is_err());
}

#[trace("FR-015-AC-151", "FR-015-AC-41", "TC-025")]
#[test]
fn the_sealed_playback_at_999_fails_the_generated_arithmetic_assertion_under_the_plus_one_kernel() {
    let harness = fixture();
    let regenerated = fixture();
    assert_eq!(regenerated.rust.contents, harness.rust.contents);
    assert_eq!(regenerated.record.contents, harness.record.contents);

    let sealed = &harness.rust.contents;
    let appended = playback_test();
    let with_test = append_inside_module(sealed, &appended);
    assert_eq!(remove_appended(&with_test, &appended), *sealed);
    let lib = format!(
        "{}{HOST_KANI}{}{}",
        host_source(&with_test),
        subject_module(HEALTHY_SUBJECT),
        linked_account_module()
    );

    // The plus-one owner mutant: the playback test passes by the arithmetic assertion's message.
    let mutant = ScratchCrate::new("ir1509-playback-plus-one", &lib, Some(&PLUS_ONE));
    let (success, output) = mutant.host_test("playback_999");
    assert!(success, "{output}");
    assert!(
        output.contains("playback_999 - should panic ... ok"),
        "{output}"
    );
    assert!(output.contains("1 passed; 0 failed"), "{output}");

    // The control: the unmutated owner does not fail the arithmetic assertion, so the same
    // expected-panic test fails.
    let healthy = ScratchCrate::new("ir1509-playback-healthy", &lib, None);
    let (success, output) = healthy.host_test("playback_999");
    assert!(
        !success,
        "the healthy owner must fail the playback control: {output}"
    );
    assert!(
        output.contains("playback_999 - should panic ... FAILED"),
        "{output}"
    );
    assert!(
        output.contains("test did not panic as expected"),
        "{output}"
    );

    // A mutant that fails some other check does not satisfy it. The compiled-subject `+ 2` mutant
    // runs the sealed harness body without the preamble, so it reaches the produced-result
    // comparison, which is not the expected arithmetic assertion.
    let appended = playback_test_with(false);
    let with_bare_test = append_inside_module(sealed, &appended);
    assert_eq!(remove_appended(&with_bare_test, &appended), *sealed);
    let other_lib = format!(
        "{}{HOST_KANI}{}{}",
        host_source(&with_bare_test),
        subject_module(
            "filament_contract_runtime::operators::implies_short_circuit(amount < 1000, || amount + 2 <= 1000)"
        ),
        linked_account_module()
    );
    let other = ScratchCrate::new("ir1509-playback-other-check", &other_lib, None);
    let (success, output) = other.host_test("playback_999");
    assert!(!success, "{output}");
    assert!(
        output.contains(
            "the produced V2 Boolean result agrees with the independent checked condition"
        ),
        "the +2 subject fails the produced-result comparison: {output}"
    );
    assert!(
        output.contains("playback_999 - should panic ... FAILED"),
        "{output}"
    );
    assert!(
        output.contains("panic did not contain expected string"),
        "{output}"
    );
}

// ---- kani lane ---------------------------------------------------------------------------

#[trace("FR-015-AC-119", "FR-015-AC-151", "FR-021-AC-44", "TC-025")]
#[test]
fn the_fsl_authored_operation_subject_stages_with_an_offline_locked_function_oracle() {
    let (stage, package) = stage_function_oracle("ir1548-function-oracle-stage", false);
    assert_eq!(package, "filament-exact-function-oracles");
    let subject = fs::read_to_string(stage.path.join("src/subject.rs"))
        .expect("the generated subject source was staged");
    assert!(
        subject.contains(
            "implies_short_circuit((amount < 1000_i64), || ((amount + 1_i64) <= 1000_i64))"
        ),
        "the staged subject is rendered from the selected operation function: {subject}"
    );
    let lib = fs::read_to_string(stage.path.join("src/lib.rs")).unwrap();
    assert!(lib.contains("#[path = \"subject.rs\"]\npub mod subject;"));
    assert!(lib.contains("pub mod body_deposit"), "{lib}");
    assert!(lib.contains("kani_factory_deposit()"), "{lib}");
    assert!(lib.contains("impl BodyFactory for Factory"), "{lib}");
    assert!(
        lib.contains("exact::Integer::from(1000_i128)"),
        "bounded integer descriptor constants use the native constructor under Kani: {lib}"
    );
    assert!(
        !lib.contains("\"1000\".parse::<exact::Integer>()"),
        "the generated descriptor does not emit a runtime decimal parser for 1000: {lib}"
    );
    assert!(subject.contains("pub fn check(amount: i64) -> bool"));
    assert!(subject.contains("pub fn apply(amount: i64, meter: &mut Meter)"));
    assert!(subject.contains("factory.begin()"));
    assert!(subject.contains("meter)?"));
    assert!(
        !subject.contains("pub mod subject"),
        "the path module must expose check directly: {subject}"
    );
    let manifest = fs::read_to_string(stage.path.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("filament-contract-codegen = { path ="));
    assert!(stage.path.join("Cargo.lock").is_file());
    run_function_oracle_body_factory_probe(&stage);
}

fn run_function_oracle_body_factory_probe(stage: &TemporaryDirectory) {
    let library = stage.path.join("src/lib.rs");
    let mut source = fs::read_to_string(&library).expect("generated function-oracle library");
    source.push_str(HOST_KANI);
    source.push_str(
        r#"
#[cfg(kani)]
#[test]
fn kani_probe() {
    use filament_exact::{LimitKind, Meter, Outcome, ScalarLimits, Value};
    let limits = ScalarLimits {
        integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX,
        unit_edges: u64::MAX, value_occurrences: u64::MAX, work_units: u64::MAX,
        result_units: u64::MAX, projection_bytes: u64::MAX,
    };
    let mut caller_meter = Meter::new(limits);
    let outcome = subject::apply(999, &mut caller_meter).expect("BodyFactory application");
    assert!(matches!(outcome, Outcome::Completed(Value::Boolean(true))), "{outcome:?}");
    assert!(caller_meter.consumed(LimitKind::WorkUnits) > 0, "the shared caller meter funds the body");
}
"#,
    );
    fs::write(&library, source).expect("append the BodyFactory application probe");

    let build = lock_agreement_build();
    let compiled = Command::new(env!("CARGO"))
        .args([
            "rustc",
            "--lib",
            "--profile",
            "test",
            "--locked",
            "--offline",
            "--message-format=json",
            "--",
            "--cfg",
            "kani",
            "--check-cfg",
            "cfg(kani)",
        ])
        .env("CARGO_TARGET_DIR", agreement_target())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(&stage.path)
        .output()
        .expect("compile the emitted BodyFactory under the Kani configuration");
    assert!(
        compiled.status.success(),
        "the emitted BodyFactory compiles with cfg(kani):\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let executable = String::from_utf8_lossy(&compiled.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| message["profile"]["test"] == true)
        .find_map(|message| message["executable"].as_str().map(str::to_owned))
        .expect("the BodyFactory probe test executable");
    let run = Command::new(executable)
        .args(["--nocapture", "--test-threads=1", "kani_probe"])
        .output()
        .expect("run the emitted BodyFactory probe");
    drop(build);
    assert!(
        run.status.success(),
        "the BodyFactory returns a typed Value and charges the caller meter:\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

fn kani_crate(
    label: &str,
    owner: Option<&OwnerMutation>,
    subject_body: &str,
) -> (ScratchCrate, KaniV2ClauseObligationHarness) {
    let harness = fixture();
    let lib = format!(
        "{}{}{}",
        harness.rust.contents,
        subject_module(subject_body),
        linked_account_module()
    );
    (ScratchCrate::new(label, &lib, owner), harness)
}

fn generate_amount_function_harness() -> filament_contract_codegen::KaniFunctionHarness {
    let twin = Twin::with_bounded_amount_implication()
        .with_model_profile_declaration(AMOUNT_FUNCTION_SOURCE);
    let package_bytes = serde_json::to_vec(&twin.emitted_wire("BalanceNeverDrops"))
        .expect("serialize the FSL-authored checked package");
    let reader_evidence = KaniReaderEvidence {
        domain_packages: vec![("test/bank".to_owned(), twin.model_document().to_vec())],
        supported_features: vec!["filament.value.complete/v1".to_owned()],
        ..KaniReaderEvidence::default()
    };
    let mut strict_evidence = CheckedPackageEvidence::new();
    strict_evidence
        .insert_domain_package_document("test/bank", twin.model_document().to_vec())
        .expect("the selected domain package is valid evidence");
    strict_evidence.support_feature("filament.value.complete/v1");
    let package = match CheckedPackageV2::read(
        &package_bytes,
        CheckedPackageReadLimits::bounded(),
        &strict_evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        other => panic!("the FSL-authored operation package is admitted: {other:?}"),
    };
    let row = package
        .operation_body_rows()
        .expect("the emitted package carries operation bodies")
        .iter()
        .find(|row| &*row.operation == "deposit")
        .expect("the authored deposit operation has one body");
    let OperationBody::Function { node } = &row.body else {
        panic!(
            "the authored deposit body is a checked function node: {:?}",
            row.body
        );
    };
    let function = node.clone();
    let request = KaniFunctionRequest {
        package_bytes,
        read_limits: CheckedPackageReadLimits::bounded(),
        evidence: reader_evidence,
        source: KaniFunctionSource {
            unit: KaniSourceUnit {
                authority: "agent-ix".to_owned(),
                identity: twin.source_identity().to_owned(),
                path: twin.source_identity().to_owned(),
                bytes: twin.source_unit().to_vec(),
            },
            packages: vec![twin.model_document().to_vec()],
            dependencies: Vec::new(),
            limits: Default::default(),
            replay_input_bytes: ReplayLimits::default().input_bytes,
            body_resources: KaniBodyResources::default(),
        },
        function: function.clone(),
    };
    generate_kani_function_harness(&request).unwrap_or_else(|error| {
        panic!(
            "the FSL-authored operation function generates: {error:?}; package={} function={function:?}",
            package.name()
        )
    })
}

fn stage_function_oracle(label: &str, subject_mutant: bool) -> (TemporaryDirectory, String) {
    let harness = generate_amount_function_harness();
    let directory = TemporaryDirectory::new(label);
    for artifact in &harness.artifacts {
        let path = directory.path.join(&artifact.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create generated artifact directory");
        }
        let contents = if subject_mutant && artifact.path == "src/lib.rs" {
            assert_eq!(
                artifact
                    .contents
                    .matches("let one = exact::Integer::from(1_i64);")
                    .count(),
                1,
                "the generated BodyFactory contains one increment literal"
            );
            artifact.contents.replacen(
                "let one = exact::Integer::from(1_i64);",
                "let one = exact::Integer::from(2_i64);",
                1,
            )
        } else {
            artifact.contents.clone()
        };
        fs::write(path, contents.as_bytes()).expect("stage generated artifact");
    }

    // This local proof pins the generated crate to its exact caller workspace path. Published
    // callers provide their lock-resolved Codegen source/revision to the manifest builder.
    let manifest_path = directory.path.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("generated crate manifest");
    let lock = filament_contract_codegen::core::profile::seed_exact_lockfile(
        None,
        &manifest,
        Some("filament-contract-codegen"),
    )
    .expect("seed one Exact lock through Codegen's shared seeder");
    fs::write(directory.path.join("Cargo.lock"), lock).expect("write seeded lock");

    let canonicalize = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--format-version", "1"])
        .current_dir(&directory.path)
        .output()
        .expect("canonicalize staged generated-crate lock offline");
    assert!(
        canonicalize.status.success(),
        "offline metadata canonicalization failed: {}",
        String::from_utf8_lossy(&canonicalize.stderr)
    );
    let verify = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .current_dir(&directory.path)
        .output()
        .expect("check staged generated-crate lock offline and locked");
    assert!(
        verify.status.success(),
        "offline locked metadata failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    (
        directory,
        filament_contract_codegen::EXACT_FUNCTION_CRATE_NAME.to_owned(),
    )
}

fn generated_kani_crate(
    label: &str,
    owner: Option<&OwnerMutation>,
    subject_mutant: bool,
) -> (ScratchCrate, KaniV2ClauseObligationHarness) {
    let harness = fixture_with_ceilings(FUNCTION_PIPELINE_CEILINGS);
    let (stage, package) =
        stage_function_oracle(&format!("{label}-function-oracle"), subject_mutant);
    let lib = format!(
        "{}#[cfg(not(kani))]\npub mod subject {{ pub use ir1548_function_oracle::subject::check; }}\n{}",
        harness.rust.contents,
        linked_account_module_with_factory()
    );
    let scratch = ScratchCrate::new(label, &lib, owner);
    let manifest_path = scratch.directory.path.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("scratch harness manifest");
    let manifest = manifest.replacen(
        "[dependencies]\n",
        &format!(
            "[dependencies]\nir1548_function_oracle = {{ package = \"{package}\", path = \"{}\" }}\n",
            stage.path.display()
        ),
        1,
    );
    fs::write(&manifest_path, manifest).expect("link the generated function oracle crate");
    resolve_seeded_lock(&scratch.directory.path);
    let mut scratch = scratch;
    scratch._generated_function_oracle = Some(stage);
    (scratch, harness)
}

#[trace("FR-015-AC-119", "FR-015-AC-151", "TC-025")]
#[test]
fn the_pipeline_subject_links_bounded_receiver_and_parameter_views() {
    let (scratch, _) = generated_kani_crate("ir1548-linked-value-views", None, false);
    let manifest = fs::read_to_string(scratch.directory.path.join("Cargo.toml"))
        .expect("the Kani subject fixture manifest is staged");
    assert!(
        manifest.contains("ir1548_function_oracle = {"),
        "{manifest}"
    );
    assert!(scratch.directory.path.join("Cargo.lock").is_file());
    let lib = fs::read_to_string(scratch.directory.path.join("src/lib.rs"))
        .expect("the consumer crate imports the generated subject");
    assert!(
        lib.contains("ir1548_function_oracle::subject::apply(amount, &mut meter)"),
        "the proof consumer applies the generated BodyFactory with its caller meter: {lib}"
    );

    let build = lock_agreement_build();
    let output = Command::new(env!("CARGO"))
        .args(["check", "--locked", "--offline", "-j4"])
        .env("CARGO_TARGET_DIR", agreement_target())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(&scratch.directory.path)
        .output()
        .expect("compile the generated consumer and function-oracle crate");
    drop(build);
    assert!(
        output.status.success(),
        "generated subject module path must compile: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(crate) struct InstalledRun {
    pub(crate) evidence: filament_contract_codegen::KaniExecutionEvidence,
}

pub(crate) fn run_installed(
    scratch: &ScratchCrate,
    harness: &KaniV2ClauseObligationHarness,
) -> InstalledRun {
    let cancel = filament_exact::Cancel::new();
    let installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir1509-kani-target");
    let started = Instant::now();
    let evidence = execute_kani_obligation(&KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: harness.into(),
        crate_directory: &scratch.directory.path,
        target_directory: &target,
        home_directory: None,
    })
    .unwrap_or_else(|refusal| panic!("the run must start: {refusal}"));
    let wall = started.elapsed();
    let receipts = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir1509-evidence");
    fs::create_dir_all(&receipts).unwrap();
    let name = std::thread::current()
        .name()
        .unwrap_or("run")
        .replace("::", "_");
    fs::write(
        receipts.join(format!("{name}.evidence.json")),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    let failed_checks = evidence
        .checks
        .iter()
        .filter(|check| format!("{:?}", check.status) == "Failure")
        .map(|check| format!("{}:{:?}", check.id, check.class))
        .collect::<Vec<_>>();
    println!(
        "IR1509 {name}: outcome={} wall={:.1}s runner_peak_resident={:?} success_checks={} checks={} failed_checks={failed_checks:?} two_phase={} proof_phase_outcome={:?}",
        match &evidence.outcome {
            KaniRunOutcome::Verified => "Verified".to_owned(),
            KaniRunOutcome::Falsified { .. } => "Falsified".to_owned(),
            other => format!("{other:?}"),
        },
        wall.as_secs_f64(),
        evidence.memory.peak_resident_bytes,
        evidence.success_checks,
        evidence.checks.len(),
        evidence.proof_phase.is_some(),
        evidence.proof_phase.as_ref().map(|proof| &proof.outcome)
    );
    InstalledRun { evidence }
}

/// The `i64` values Kani's playback assigns to the receiver fields and operation parameter.
fn playback_values(counterexample: &str) -> Vec<i64> {
    counterexample
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("vec![") && !line.contains("concrete_vals"))
        .map(|line| {
            let bytes = line
                .trim_start_matches("vec![")
                .trim_end_matches("],")
                .split(',')
                .map(|byte| byte.trim().parse::<u8>().expect("a playback byte"))
                .collect::<Vec<_>>();
            i64::from_le_bytes(bytes.try_into().expect("eight bytes"))
        })
        .collect()
}

/// A falsified two-phase run: the verdict and the in-domain playback are the witness phase's,
/// the proof phase's evidence is nested, and one identity covers both.
pub(crate) fn assert_two_phase_falsified(
    run: &InstalledRun,
    harness: &KaniV2ClauseObligationHarness,
    check: &str,
) -> Vec<i64> {
    let counterexample = assert_two_phase_structure(run, harness, check);
    let values = playback_values(counterexample);
    assert!(!values.is_empty(), "a concrete playback: {counterexample}");
    assert!(
        values.iter().all(|value| (0..=1000).contains(value)),
        "in-domain playback: {values:?}"
    );
    let state_draws = harness.identity.state_fields.len();
    let draw_count = state_draws + 1;
    assert_eq!(values.len() % draw_count, 0, "{counterexample}");
    let values = values
        .chunks_exact(draw_count)
        .map(|draws| draws[state_draws])
        .collect::<Vec<_>>();
    println!("IR1509 playback values={values:?} failing check `{check}`");
    values
}

/// The structure of a falsified two-phase run, without reading its playback values: the
/// counterexample text of the witness phase, which names the failing `check`.
pub(crate) fn assert_two_phase_structure<'a>(
    run: &'a InstalledRun,
    harness: &KaniV2ClauseObligationHarness,
    check: &str,
) -> &'a str {
    let evidence = &run.evidence;
    let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
        panic!("expected Falsified, got {:?}", evidence.outcome);
    };
    let proof = evidence
        .proof_phase
        .as_ref()
        .expect("the Falsified verdict comes from a witness phase with a proof phase beneath it");
    assert!(
        evidence
            .arguments
            .iter()
            .any(|argument| argument.contains("concrete-playback")),
        "the witness vector carries concrete playback: {:?}",
        evidence.arguments
    );
    assert!(
        !proof
            .arguments
            .iter()
            .any(|argument| argument.contains("concrete-playback")),
        "the proof vector carries none: {:?}",
        proof.arguments
    );
    assert_eq!(
        evidence.harness_path, proof.harness_path,
        "one harness identity"
    );
    assert_eq!(
        evidence.ceilings, proof.ceilings,
        "equal ceilings across the phases"
    );
    assert_eq!(
        evidence.ceilings.memory_bytes.get(),
        harness
            .identity
            .ceilings
            .memory_bytes
            .get()
            .min(filament_contract_codegen::kani::run::execute::KANI_MEMORY_LIMIT_BYTES),
        "the runner applies the smaller of the requested and product memory ceilings"
    );
    assert_eq!(
        evidence.ceilings.wall_clock, harness.identity.ceilings.wall_clock,
        "the requested wall-clock ceiling is applied"
    );
    assert_eq!(
        proof.outcome,
        KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::FailedWithoutCounterexample
        },
        "the proof vector prints no playback"
    );
    assert!(
        counterexample.contains(check),
        "the failing check names `{check}`:\n{counterexample}"
    );
    counterexample
}

pub(crate) const RESULT_CHECK: &str =
    "the produced V2 Boolean result agrees with the independent checked condition";

#[trace(
    "FR-015-AC-119",
    "FR-015-AC-151",
    "FR-015-AC-126",
    "FR-017-AC-63",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_verifies_the_healthy_clause() {
    let (scratch, harness) = generated_kani_crate("ir1548-kani-healthy", None, false);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence.proof_phase.is_none(),
        "a verified proof makes one launch"
    );
    assert!(run.evidence.success_checks > 0);
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the final cover is satisfied"
    );
}

#[trace("FR-015-AC-119", "FR-015-AC-151", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_falsifies_the_exact_999_subject_mutant_at_999() {
    let (scratch, harness) = generated_kani_crate("ir1548-kani-plus-two", None, true);
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(&run, &harness, RESULT_CHECK);
    assert_eq!(values, vec![999]);
}

#[trace(
    "FR-015-AC-119",
    "FR-015-AC-151",
    "FR-015-AC-41",
    "FR-017-AC-63",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_falsifies_the_plus_one_kernel_mutant_by_the_arithmetic_probe() {
    let (scratch, harness) =
        generated_kani_crate("ir1548-kani-kernel-plus-one", Some(&PLUS_ONE), false);
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(&run, &harness, ARITHMETIC_MESSAGE);
    assert!(values.iter().all(|value| *value < 1000), "{values:?}");
}

#[trace(
    "FR-015-AC-119",
    "FR-015-AC-151",
    "FR-015-AC-41",
    "FR-017-AC-63",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_falsifies_the_left_only_kernel_mutant_by_the_arithmetic_probe() {
    let (scratch, harness) =
        generated_kani_crate("ir1548-kani-kernel-left", Some(&LEFT_ONLY), false);
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(&run, &harness, ARITHMETIC_MESSAGE);
    assert!(values.iter().all(|value| *value < 1000), "{values:?}");
}

#[trace("FR-015-AC-119", "FR-015-AC-151", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_falsifies_the_helper_mutant_by_the_produced_result_comparison() {
    let (scratch, harness) = generated_kani_crate("ir1548-kani-helper", Some(&HELPER_FALSE), false);
    let run = run_installed(&scratch, &harness);
    let _ = assert_two_phase_falsified(&run, &harness, RESULT_CHECK);
}

// ---- the public playback entry over a launcher stand-in (FR-017-AC-60) ---------------------

/// A scratch crate holding `lib` and a `cargo-kani` stand-in script that records its arguments
/// and prints `stdout`.
struct PlaybackStandIn {
    directory: TemporaryDirectory,
    installation: KaniInstallation,
    calls: PathBuf,
}

impl PlaybackStandIn {
    fn new(label: &str, lib: &str, stdout: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let directory = TemporaryDirectory::new(label);
        fs::create_dir_all(directory.path.join("src")).unwrap();
        fs::write(directory.path.join("src/lib.rs"), lib).unwrap();
        let launcher = directory.path.join("cargo-kani");
        let calls = directory.path.join("calls");
        let printed = directory.path.join("stdout");
        fs::write(&printed, stdout).unwrap();
        fs::write(
            &launcher,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'cargo-kani 0.68.0'; exit 0; fi\necho \"$@\" >> '{}'\ncat '{}'\n",
                calls.display(),
                printed.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            directory,
            installation: KaniInstallation::new(launcher),
            calls,
        }
    }

    fn launches(&self) -> Vec<String> {
        fs::read_to_string(&self.calls)
            .map(|calls| calls.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    fn run(
        &self,
        harness: &KaniV2ClauseObligationHarness,
        test_name: &str,
        appended: &str,
    ) -> Result<KaniConcretePlaybackOutcome, filament_contract_codegen::KaniExecutionRefusal> {
        let cancel = filament_exact::Cancel::new();
        execute_kani_concrete_playback(
            &KaniExecutionRequest {
                cancel: &cancel,
                installation: &self.installation,
                harness: harness.into(),
                crate_directory: &self.directory.path,
                target_directory: &self.directory.path.join("target"),
                home_directory: None,
            },
            &KaniConcretePlayback {
                test_name,
                appended_test: appended,
            },
        )
    }
}

#[trace("FR-017-AC-57", "FR-017-AC-59", "TC-027")]
#[test]
fn the_playback_entry_launches_only_for_the_sealed_artifact_with_one_appended_test() {
    use filament_contract_codegen::KaniExecutionRefusal as Refusal;
    let harness = fixture();
    let sealed = &harness.rust.contents;
    let name = "playback_999_arithmetic";
    let appended = kani_playback_test(name, true, true);
    let test_name = format!("{}::{name}", harness.identity.module_symbol);
    let with_test = append_inside_module(sealed, &appended);
    let ok_output = format!(
        "running 1 test\ntest {test_name} - should panic ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
    );

    // The sealed artifact plus exactly the declared test launches one exact playback.
    let accepted = PlaybackStandIn::new("ir917-playback-accepted", &with_test, &ok_output);
    let outcome = accepted
        .run(&harness, &test_name, &appended)
        .expect("launches");
    let KaniConcretePlaybackOutcome::Completed {
        succeeded, stdout, ..
    } = outcome
    else {
        panic!("the stand-in exits on its own");
    };
    assert!(succeeded);
    assert!(String::from_utf8_lossy(&stdout).contains("should panic ... ok"));
    let launches = accepted.launches();
    assert_eq!(launches.len(), 1, "{launches:?}");
    for argument in [
        "kani playback",
        "--lib",
        "-Z function-contracts",
        "-Z concrete-playback",
        &test_name,
        "--exact",
    ] {
        assert!(launches[0].contains(argument), "{argument}: {launches:?}");
    }

    // Each of these refuses before any launch.
    let altered_oracle = with_test.replacen("fn oracle", "fn  oracle", 1);
    let altered_header = with_test.replacen(
        "SPDX-License-Identifier: MIT",
        "SPDX-License-Identifier: XIT",
        1,
    );
    assert_ne!(
        altered_header, with_test,
        "the sealed header carries the SPDX line"
    );
    assert_ne!(
        altered_oracle, with_test,
        "the sealed text carries the oracle function"
    );
    let duplicated = format!(
        "{}{appended}{}",
        &with_test[..with_test.rfind('}').unwrap()],
        &with_test[with_test.rfind('}').unwrap()..]
    );
    for (case, lib) in [
        ("test absent", sealed.to_string()),
        ("oracle altered", altered_oracle),
        ("header altered", altered_header),
        ("test duplicated", duplicated),
        ("second sealed copy", format!("{with_test}\n{sealed}")),
    ] {
        let refused = PlaybackStandIn::new(
            &format!("ir917-playback-{}", case.replace(' ', "-")),
            &lib,
            &ok_output,
        );
        assert!(
            matches!(
                refused.run(&harness, &test_name, &appended),
                Err(Refusal::ConcretePlaybackSourceMismatch { .. })
            ),
            "{case}"
        );
        assert!(refused.launches().is_empty(), "{case}: no launch");
    }
    let wrong_module = PlaybackStandIn::new("ir917-playback-wrong-module", &with_test, &ok_output);
    assert!(matches!(
        wrong_module.run(&harness, &format!("other::{name}"), &appended),
        Err(Refusal::ConcretePlaybackSourceMismatch { .. })
    ));
    assert!(wrong_module.launches().is_empty());

    // A zero-match or failed libtest run is never read as a passing playback.
    for (case, output) in [
        (
            "zero matches",
            "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out\n".to_owned(),
        ),
        (
            "pass line without a summary",
            format!("running 1 test\ntest {test_name} - should panic ... ok\n"),
        ),
        (
            "another test passed",
            "running 1 test\ntest other::t ... ok\n\ntest result: ok. 1 passed; 0 failed;\n".to_owned(),
        ),
    ] {
        let unobserved = PlaybackStandIn::new(&format!("ir917-playback-{}", case.replace(' ', "-")), &with_test, &output);
        assert!(
            matches!(
                unobserved.run(&harness, &test_name, &appended),
                Err(Refusal::ConcretePlaybackTestNotObserved { .. })
            ),
            "{case}"
        );
    }
}

// ---- Kani-backed concrete playback at 999 (FR-017-AC-60) ---------------------------------

/// The Kani playback test: the real `kani` crate replays the bytes of 999 through the sealed
/// harness body. `expected` is the arithmetic assertion's message, or absent for the healthy run.
fn kani_playback_test(name: &str, expect_arithmetic_panic: bool, subject_preamble: bool) -> String {
    let attribute = if expect_arithmetic_panic {
        format!("    #[should_panic(expected = \"{ARITHMETIC_MESSAGE}\")]\n")
    } else {
        String::new()
    };
    let preamble = if subject_preamble {
        "        assert!(crate::subject::check(999), \"the unchanged subject returns normally at 999\");\n"
    } else {
        ""
    };
    format!(
        "    #[test]\n{attribute}    fn {name}() {{\n{preamble}        kani::concrete_playback_run(vec![vec![0; 8], vec![0; 8], 999_i64.to_le_bytes().to_vec()], prove_clause);\n    }}\n"
    )
}

/// The environment's peak: the `memory.peak` of the cgroup scope this process runs in (the
/// `systemd-run` scope that caps the run). It is cumulative over the scope, so it bounds the
/// playback's own peak from above.
#[derive(Debug)]
pub(crate) struct ScopePeak;

impl PeakMemorySource for ScopePeak {
    fn name(&self) -> &str {
        "cgroup-memory.peak"
    }

    fn peak(&self, _launcher: u32) -> Option<PeakReading> {
        let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
        let path = membership
            .lines()
            .find_map(|line| line.strip_prefix("0::"))?;
        let value = fs::read_to_string(format!("/sys/fs/cgroup{path}/memory.peak")).ok()?;
        Some(PeakReading {
            value: value.trim().parse().ok()?,
            unit: MemoryUnit::Bytes,
        })
    }
}

/// The command lines of every live process whose command line contains `needle` (`pgrep -f`).
fn live_processes_naming(needle: &str) -> Vec<String> {
    let output = Command::new("pgrep")
        .args(["-a", "-f", "--", &escape_pattern(needle)])
        .output()
        .expect("pgrep");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn escape_pattern(text: &str) -> String {
    text.chars()
        .flat_map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '/' | '_' | '-' | ':') {
                vec![character]
            } else {
                vec!['\\', character]
            }
        })
        .collect()
}

/// Owned teardown: once a playback has concluded, no process of the run is left alive. The cargo
/// and rustc children carry the target directory in their paths and the playback test binary
/// carries it in its executable path and the exact test name in its arguments; the scratch
/// crate directory is only a working directory and is not on any command line.
fn assert_no_process_of_playback(target: &Path, test_name: &str) {
    for needle in [target.to_string_lossy().into_owned(), test_name.to_owned()] {
        let alive = live_processes_naming(&needle);
        assert!(
            alive.is_empty(),
            "a process naming {needle} survived the concluded playback: {alive:?}"
        );
    }
}

/// The teardown check can see a live process: a process carrying the target directory in its
/// command line is found while it runs, and the check fails; it passes once the process is gone.
#[trace("FR-017-AC-60", "TC-027")]
#[test]
fn the_teardown_check_sees_a_live_process() {
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir917-teardown-control");
    let test_name = "ir917_teardown_control::playback_999";
    let mut live = Command::new("sh")
        .args(["-c", "sleep 60; true", test_name])
        .arg(&target)
        .spawn()
        .expect("spawn the live process");
    let survived = std::panic::catch_unwind(|| assert_no_process_of_playback(&target, test_name));
    live.kill().expect("stop the live process");
    live.wait().expect("reap the live process");
    assert!(survived.is_err(), "the check missed a live process");
    assert_no_process_of_playback(&target, test_name);
}

/// Writes the sealed artifact with `appended` inside its module, beside the subject, into the
/// scratch crate's library and runs the playback through CG's public entry.
fn run_installed_playback(
    scratch: &ScratchCrate,
    harness: &KaniV2ClauseObligationHarness,
    subject_body: &str,
    name: &str,
    appended: &str,
) -> (bool, Option<i32>, String, String, MemoryObservation) {
    let sealed = &harness.rust.contents;
    let with_test = append_inside_module(sealed, appended);
    assert_eq!(
        remove_appended(&with_test, appended),
        *sealed,
        "removing exactly the appended bytes restores the sealed artifact"
    );
    fs::write(
        scratch.directory.path.join("src/lib.rs"),
        format!(
            "{with_test}{}{}",
            subject_module(subject_body),
            linked_account_module()
        ),
    )
    .unwrap();
    let test_name = format!("{}::{name}", harness.identity.module_symbol);
    let cancel = filament_exact::Cancel::new();
    let installation = KaniInstallation::discover()
        .expect("cargo-kani is installed")
        .with_peak_memory_source(std::sync::Arc::new(ScopePeak));
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir917-kani-target");
    let started = Instant::now();
    let outcome = execute_kani_concrete_playback(
        &KaniExecutionRequest {
            cancel: &cancel,
            installation: &installation,
            harness: harness.into(),
            crate_directory: &scratch.directory.path,
            target_directory: &target,
            home_directory: None,
        },
        &KaniConcretePlayback {
            test_name: &test_name,
            appended_test: appended,
        },
    );
    let wall = started.elapsed();
    let outcome = outcome.unwrap_or_else(|refusal| panic!("{test_name}: {refusal}"));
    assert_no_process_of_playback(&target, &test_name);
    let KaniConcretePlaybackOutcome::Completed {
        succeeded,
        exit_code,
        stdout,
        stderr,
        memory,
    } = outcome
    else {
        panic!("{test_name}: the playback must complete on its own: {outcome:?}");
    };
    println!(
        "IR917 {test_name}: succeeded={succeeded} exit={exit_code:?} wall={:.1}s memory={memory:?}",
        wall.as_secs_f64()
    );
    (
        succeeded,
        exit_code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
        memory,
    )
}

#[trace("FR-017-AC-60", "FR-015-AC-41", "TC-027")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_027_kani_playback_at_999_passes_the_healthy_clause() {
    let (scratch, harness) = kani_crate("ir917-playback-healthy", None, HEALTHY_SUBJECT);
    let appended = kani_playback_test("playback_999_healthy", false, true);
    let (succeeded, _, stdout, _, memory) = run_installed_playback(
        &scratch,
        &harness,
        HEALTHY_SUBJECT,
        "playback_999_healthy",
        &appended,
    );
    assert!(succeeded, "{stdout}");
    assert!(stdout.contains("playback_999_healthy ... ok"), "{stdout}");
    assert!(stdout.contains("1 passed; 0 failed"), "{stdout}");
    assert_eq!(memory.source.as_deref(), Some("process_group_rss"));
    assert!(memory.peak_resident_bytes.is_some_and(|peak| peak > 0));
}

#[trace("FR-017-AC-60", "FR-015-AC-41", "FR-017-AC-63", "TC-027")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_027_kani_playback_at_999_fails_the_arithmetic_assertion_under_the_plus_one_owner_mutant() {
    let (scratch, harness) =
        kani_crate("ir917-playback-plus-one", Some(&PLUS_ONE), HEALTHY_SUBJECT);
    // The separate unconstrained two-phase run of the same sealed artifact comes first.
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(&run, &harness, ARITHMETIC_MESSAGE);
    assert!(values.iter().all(|value| *value < 1000), "{values:?}");

    let name = "playback_999_arithmetic";
    let appended = kani_playback_test(name, true, true);
    let (succeeded, _, stdout, stderr, memory) =
        run_installed_playback(&scratch, &harness, HEALTHY_SUBJECT, name, &appended);
    assert!(succeeded, "{stdout}");
    assert!(
        stdout.contains(&format!("{name} - should panic ... ok")),
        "{stdout}"
    );
    assert!(stdout.contains("1 passed; 0 failed"), "{stdout}");
    assert!(
        format!("{stdout}{stderr}").contains(ARITHMETIC_MESSAGE),
        "the panic names the generated arithmetic assertion:\n{stdout}\n{stderr}"
    );
    assert_eq!(memory.source.as_deref(), Some("process_group_rss"));
    assert!(memory.peak_resident_bytes.is_some_and(|peak| peak > 0));
}

#[trace("FR-017-AC-60", "TC-027")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_027_kani_playback_at_999_controls_do_not_satisfy_the_arithmetic_expectation() {
    // The unmutated owner does not fail the arithmetic assertion at 999.
    let name = "playback_999_arithmetic";
    let (scratch, harness) = kani_crate("ir917-playback-control-owner", None, HEALTHY_SUBJECT);
    let appended = kani_playback_test(name, true, true);
    let (succeeded, _, stdout, _, _) =
        run_installed_playback(&scratch, &harness, HEALTHY_SUBJECT, name, &appended);
    assert!(!succeeded, "{stdout}");
    assert!(
        stdout.contains("test did not panic as expected"),
        "{stdout}"
    );

    // The compiled-subject `+ 2` mutant reaches the produced-result comparison, not the
    // arithmetic assertion.
    let other = "filament_contract_runtime::operators::implies_short_circuit(amount < 1000, || amount + 2 <= 1000)";
    let (scratch, harness) = kani_crate("ir917-playback-control-subject", None, other);
    let appended = kani_playback_test(name, true, false);
    let (succeeded, _, stdout, _, _) =
        run_installed_playback(&scratch, &harness, other, name, &appended);
    assert!(!succeeded, "{stdout}");
    assert!(
        stdout.contains(
            "the produced V2 Boolean result agrees with the independent checked condition"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("panic did not contain expected string"),
        "{stdout}"
    );
}

/// The FSL precondition `other > 1000` over the `Int[0, 1000]` parameter `other` cannot hold on
/// any admitted input, so the installed proof ends with its final cover unsatisfied, neither
/// resource exhaustion nor a vacuous `Verified`.
#[trace("FR-015-AC-126", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_runner_reports_an_impossible_precondition_as_cover_unsatisfied() {
    let harness = fixture_of(
        Twin::with_bounded_other_precondition_condition("other > 1000"),
        "OtherBelowLimit",
    );
    let lib = format!("{}{}", harness.rust.contents, subject_module("true"));
    let scratch = ScratchCrate::new("ir917-kani-impossible-precondition", &lib, None);
    let run = run_installed(&scratch, &harness);
    assert!(
        matches!(
            run.evidence.outcome,
            KaniRunOutcome::CoverUnsatisfied { .. }
        ),
        "{:?}",
        run.evidence.outcome
    );
}

#[path = "../state_frame_support/export_link.rs"]
mod invariant_link;

const LINKED_INVARIANT_RELATION: &str = r#"
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance"; audit to "audit"; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" (amount to "amount");
}
"#;

fn invariant_domain(invariant: Option<&str>) -> Vec<u8> {
    use serde_json::{json, Value};

    let twin = Twin::with_bounded_amount_implication().with_record_field_amount(false, false);
    let (_, _, _, bytes) = twin.link_fixture_inputs();
    let mut domain: Value = serde_json::from_slice(bytes).expect("domain document");
    let types = domain["types"].as_array_mut().expect("domain types");
    let account = types
        .iter_mut()
        .find(|ty| ty["identity"] == "ix://test/bank/Account")
        .expect("account declaration");
    let mut base = account.clone();
    base["identity"] = json!("ix://test/bank/BaseAccount");
    base["displayName"] = json!("BaseAccount");
    base["fields"] = json!([]);
    base["operations"] = json!([]);
    account["supertypes"] = json!(["ix://test/bank/BaseAccount"]);
    let fields = account["fields"].as_array_mut().expect("account fields");
    let balance = fields
        .iter()
        .position(|field| field["name"] == "balance")
        .expect("balance");
    let mut balance = fields.remove(balance);
    balance["identity"] = json!("ix://test/bank/BaseAccount/balance");
    base["fields"] = json!([balance]);
    let operations = account["operations"].as_array_mut().expect("operations");
    operations.retain(|operation| operation["name"] == "deposit");
    let [deposit] = operations.as_mut_slice() else {
        panic!("the control model has one deposit operation");
    };
    deposit["frame"]["modifies"] = json!(["ix://test/bank/BaseAccount/balance"]);
    deposit["returns"]["typeRef"] = json!("ix://test/bank/Receipt");
    let pair = types
        .iter_mut()
        .find(|ty| ty["identity"] == "ix://test/bank/Pair")
        .expect("argument");
    let mut receipt = pair.clone();
    receipt["identity"] = json!("ix://test/bank/Receipt");
    receipt["displayName"] = json!("Receipt");
    receipt["fields"][0]["identity"] = json!("ix://test/bank/Receipt/f");
    if let Some(receiver) = invariant {
        let clause = |owner, id, text| {
            let identity = format!("ix://test/bank/{owner}/{id}");
            json!([{
                "identity": identity,
                "clauseId": id,
                "language": "filament",
                "text": text,
                "origin": {"generated": {
                    "generatorIdentity": identity,
                    "generatorVersion": "1.0.0",
                    "inputIdentities": [identity],
                }},
            }])
        };
        base["clauses"] = clause("BaseAccount", "NonZeroBalance", receiver);
        if receiver == "self.balance >= 1" {
            base["clauses"].as_array_mut().unwrap().extend(
                clause("BaseAccount", "NonZeroBalanceAgain", receiver)
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned(),
            );
        }
        pair["clauses"] = clause("Pair", "NonZeroAmount", "self.f >= 1");
        receipt["clauses"] = clause("Receipt", "MaximumReceipt", "self.f <= 10");
    }
    types.extend([base, receipt]);
    serde_json::to_vec(&domain).expect("fixture domain encodes")
}

fn invariant_subject(result: &str) -> String {
    format!(
        "extern crate self as filament_user_crate;
        pub struct Account {{ pub balance: i64, pub audit: i64 }}
        pub struct Pair {{ pub f: i64 }}
        pub struct Receipt {{ pub f: i64 }}
        impl Account {{
            pub fn deposit(&mut self, amount: Pair) -> Receipt {{ Receipt {{ f: {result} }} }}
        }}"
    )
}

struct TypeInvariantControl {
    package: filament_contract_model::CheckedPackageV2,
    clause: filament_contract_model::CheckedNodeId,
    requires: Option<filament_contract_model::CheckedNodeId>,
    link: filament_contract_codegen::OwnedRuleFunctionLink,
    budget: filament_contract_model::NativeJoinBudget,
}

impl TypeInvariantControl {
    fn generate(&mut self, cancel: &filament_exact::Cancel) -> KaniObligationOutcome {
        self.try_generate(cancel)
            .expect("funded linked clause negotiates")
    }

    fn try_generate(
        &mut self,
        cancel: &filament_exact::Cancel,
    ) -> Result<KaniObligationOutcome, filament_contract_codegen::KaniObligationError> {
        use filament_contract_codegen::kani::generate::context::GenerationContext;

        let clauses = std::iter::once(&self.clause)
            .chain(self.requires.iter())
            .cloned()
            .collect::<Vec<_>>();
        let claims = crate::common::v2_claim::claims_for(&self.package, &clauses);
        let items = clauses
            .iter()
            .zip(&claims)
            .map(|(clause, claim)| ObligationItem::V2Clause {
                package: &self.package,
                clause,
                claim,
                link: (clause == &self.clause).then(|| self.link.as_link()),
                dependencies: None,
            })
            .collect::<Vec<_>>();
        negotiate_kani_native_obligations(
            &mut GenerationContext::new(&mut self.budget, cancel),
            &KaniObligationRequest {
                ceilings: ProofCeilings {
                    memory_bytes: std::num::NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
                    wall_clock: Duration::from_secs(60),
                },
                items: &items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            },
        )
    }
}

fn type_invariant_control(
    receiver: Option<&str>,
    impossible: bool,
    unavailable: bool,
    scratch: &ScratchCrate,
) -> TypeInvariantControl {
    let domain = invariant_domain(receiver);
    type_invariant_control_for(
        &domain,
        LINKED_INVARIANT_RELATION,
        impossible,
        unavailable,
        scratch,
    )
}

fn type_invariant_control_for(
    domain: &[u8],
    relation: &str,
    impossible: bool,
    unavailable: bool,
    scratch: &ScratchCrate,
) -> TypeInvariantControl {
    use filament_contract_model::{
        CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
        CheckedPackageV2BudgetedReadResult, NativeJoinBudget,
    };
    use fsl_replay::{
        call_site, CallSiteUnit, ClauseName, DependencyInput, Identifier, RequestClocks,
    };

    let twin = Twin::with_bounded_amount_implication();
    let (identity, name, _, _) = twin.link_fixture_inputs();
    let requires = if impossible {
        "pre StartsAtZero using v on Bank::Account::deposit { self.balance < 1 }"
    } else {
        ""
    };
    let unit = format!(
        "language \"ix:native\" edition \"1-draft\";
         profile v = \"filament.value.complete/v1\";
         profile links = \"filament.model.complete/v1\";
         model Bank = \"test/bank\";
         {requires}
         post DepositResult using v on Bank::Account::deposit {{ self.audit >= pre(self.audit) }}
         {relation}"
    );
    let models = fsl_model_intake::package_input([domain]).expect("model package");
    let locate = |clause| {
        call_site(
            &fsl_cst::ParserContext::new(),
            identity.clone(),
            CallSiteUnit::new(name.to_owned(), name, unit.as_bytes()),
            &models,
            &DependencyInput::default(),
            &RequestClocks::default(),
            &ClauseName(Identifier::new(clause).unwrap()),
        )
        .expect("compiled type-invariant control")
    };
    let deposit = locate("DepositResult");
    let pre = impossible.then(|| locate("StartsAtZero"));
    let mut evidence = CheckedPackageEvidence::new();
    evidence
        .insert_domain_package_document("test/bank", domain)
        .unwrap();
    let mut wire: serde_json::Value = serde_json::from_slice(&deposit.package).unwrap();
    for feature in wire["lock"]["required_features"].as_array().unwrap() {
        evidence.support_feature(feature.as_str().unwrap());
    }
    let bytes = if unavailable {
        assert_eq!(
            wire.as_object_mut().unwrap().remove("type_invariant_forms"),
            Some(serde_json::json!([]))
        );
        filament_canonical::to_vec(&wire, filament_canonical::Limits::new(1 << 20))
            .expect("canonical absent-table mutation")
    } else {
        deposit.package.to_vec()
    };
    let mut budget =
        NativeJoinBudget::new(20_000_000, 2_000_000).with_read_storage_limit(64 * 1024 * 1024);
    let CheckedPackageV2BudgetedReadResult::Admitted(package) = CheckedPackageV2::read_with_budget(
        &bytes,
        CheckedPackageReadLimits::bounded(),
        &evidence,
        &mut budget,
    ) else {
        panic!("the funded FSL package admits");
    };
    let node = |key| {
        package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                package.structural_key(&node.node_id).is_some_and(|id| {
                    super::kani_obligations_state_frame::native_twin::node_matches_site(id, key)
                })
            })
            .expect("FSL selects an admitted node")
            .node_id
            .clone()
    };
    let clause = node(deposit.site.node.view());
    let requires = pre.as_ref().map(|located| node(located.site.node.view()));
    let link = invariant_link::export_from_source(
        identity,
        name,
        &unit,
        domain,
        &["DepositResult"],
        &scratch.directory.path,
    )
    .remove(0);
    TypeInvariantControl {
        package: *package,
        clause,
        requires,
        link,
        budget,
    }
}

fn linked_invariant_harness(outcome: KaniObligationOutcome) -> KaniV2ClauseObligationHarness {
    let records = outcome.records();
    assert!(
        records.iter().all(|record| matches!(
            record.disposition,
            filament_contract_codegen::ObligationDisposition::Supported { .. }
        )),
        "{records:?}"
    );
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("type-invariant control should emit");
    };
    v2_clause_harnesses
        .into_iter()
        .find(|harness| {
            harness.identity.kind == filament_contract_codegen::ObligationKind::Postcondition
        })
        .expect("linked postcondition")
}

#[trace("FR-015-AC-178", "FR-015-AC-179", "TC-025")]
#[test]
fn ir1675_linked_invariants_retain_owner_and_use_the_linked_slots() {
    let scratch = ScratchCrate::new_native(
        "ir1675-linked-facts",
        &invariant_subject("amount.f.min(10)"),
    );
    let mut control = type_invariant_control(Some("self.balance >= 1"), false, false, &scratch);
    let harness = linked_invariant_harness(control.generate(&filament_exact::Cancel::new()));
    let record: serde_json::Value = serde_json::from_str(&harness.record.contents).unwrap();
    let assumed = record["identity"]["assumedTypeInvariants"]
        .as_array()
        .unwrap();
    let asserted = record["identity"]["assertedTypeInvariants"]
        .as_array()
        .unwrap();
    assert_eq!(assumed.len(), 3);
    assert_eq!(asserted.len(), 3);
    let inherited = &assumed[0];
    assert_eq!(inherited["invariant"]["clause"], "NonZeroBalance");
    assert_eq!(
        inherited["invariant"]["applies_to"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(inherited["slot"], "receiver");
    assert_eq!(inherited, &asserted[0]);
    let repeated = &assumed[1];
    assert_eq!(repeated, &asserted[1]);
    assert_eq!(repeated["invariant"]["clause"], "NonZeroBalanceAgain");
    assert_eq!(
        inherited["invariant"]["body"],
        repeated["invariant"]["body"]
    );
    assert_eq!(
        inherited["invariant"]["owner"],
        repeated["invariant"]["owner"]
    );
    for (entry, identity) in [
        (inherited, "ix://test/bank/BaseAccount/NonZeroBalance"),
        (repeated, "ix://test/bank/BaseAccount/NonZeroBalanceAgain"),
    ] {
        let origin: serde_json::Value =
            serde_json::from_str(entry["clause_origin"].as_str().unwrap()).unwrap();
        assert_eq!(origin["generated"]["generatorIdentity"], identity);
    }
    assert_eq!(assumed[2]["invariant"]["clause"], "NonZeroAmount");
    assert_eq!(assumed[2]["slot"]["argument"], "amount");
    assert_eq!(asserted[2]["invariant"]["clause"], "MaximumReceipt");
    assert_eq!(asserted[2]["slot"], "result");
    let source = &harness.rust.contents;
    let call = source
        .find("::filament_user_crate::Account::deposit(")
        .unwrap();
    let pre = source
        .find("kani::assume((i128::from(linked_state.balance)")
        .unwrap();
    let argument = source
        .find("kani::assume((i128::from(linked_argument_0.f)")
        .unwrap();
    let returned = source
        .find("type invariant ix://test/bank/Receipt/MaximumReceipt on result")
        .unwrap();
    assert!(pre < call && argument < call && call < returned, "{source}");

    use filament_contract_model::{
        CheckedTraversalBudgetError, NativeJoinChargeKind, NativeJoinLocus, NativeJoinLocusSource,
    };

    let remaining = control.budget.work_limit() - control.budget.consumed().work;
    // Leave work for the funded checked lookup and clause lowering before the invariant read.
    let rule_work = 4_096;
    control
        .budget
        .accounted_charge(
            NativeJoinChargeKind::Work,
            u128::from(remaining - rule_work),
            NativeJoinLocus {
                source: NativeJoinLocusSource::Package,
                form: "other caller work",
            },
        )
        .expect("charge the retained caller ledger");
    let denied = control
        .try_generate(&filament_exact::Cancel::new())
        .unwrap_err();
    assert!(
        matches!(
            denied,
            filament_contract_codegen::KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted { locus, .. })
                if locus.form == "type_invariant_forms"
        ),
        "{denied:?}"
    );
}

#[trace("FR-015-AC-178", "TC-025")]
#[test]
fn ir1675_private_argument_field_reports_the_original_named_invariant() {
    use filament_codegen_kani_gen::kani::generate::outcome::{
        TypeInvariantRefusal, TypeInvariantSlot,
    };
    use filament_contract_codegen::{ObligationDisposition, UnsupportedObligation};

    let source = invariant_subject("amount.f.min(10)")
        .replace("struct Pair { pub f: i64 }", "struct Pair { f: i64 }");
    let scratch = ScratchCrate::new_native("ir1675-private-argument-field", &source);
    let mut control = type_invariant_control(Some("self.balance >= 1"), false, false, &scratch);
    let outcome = control.generate(&filament_exact::Cancel::new());
    assert!(
        matches!(&outcome.records()[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::TypeInvariant { operation, reason: TypeInvariantRefusal::Unsupported(original) },
        } if operation == "deposit"
            && original.invariant.clause.as_ref() == "NonZeroAmount"
            && original.slot == TypeInvariantSlot::Argument("amount".to_owned())),
        "{:?}",
        outcome.records()
    );
}

#[trace("FR-015-AC-178", "TC-025")]
#[test]
fn ir1675_retained_invariant_provenance_debits_the_caller_storage() {
    use filament_contract_model::{
        CheckedTraversalBudgetError, NativeJoinChargeKind, NativeJoinLocus, NativeJoinLocusSource,
    };
    let scratch = ScratchCrate::new_native(
        "ir1675-funded-provenance",
        &invariant_subject("amount.f.min(10)"),
    );
    let mut control = type_invariant_control(Some("self.balance >= 1"), false, false, &scratch);
    let remaining = control.budget.storage_limit() - control.budget.consumed().storage;
    control
        .budget
        .accounted_charge(
            NativeJoinChargeKind::Storage,
            u128::from(remaining - 512),
            NativeJoinLocus {
                source: NativeJoinLocusSource::Package,
                form: "other retained caller data",
            },
        )
        .unwrap();
    let denied = control
        .try_generate(&filament_exact::Cancel::new())
        .unwrap_err();
    assert!(
        matches!(
            denied,
            filament_contract_codegen::KaniObligationError::Stopped(CheckedTraversalBudgetError::Exhausted { denied, locus, .. })
                if denied.kind == NativeJoinChargeKind::Storage && locus.form == "type_invariant_forms"
        ),
        "{denied:?}"
    );
}

#[trace("FR-015-AC-178", "TC-025")]
#[test]
fn ir1675_frame_routes_refuse_applicable_or_unavailable_invariants() {
    use filament_codegen_kani_gen::kani::generate::outcome::{
        TypeInvariantRefusal, TypeInvariantSlot,
    };
    use filament_contract_codegen::kani::generate::context::GenerationContext;
    use filament_contract_codegen::{
        ObligationDisposition, StateFrameRefusal, StateFrameRole, UnsupportedObligation,
    };
    let source = "pub struct Account { pub balance: i64, pub audit: i64 }
                  impl Account { pub fn deposit(&mut self) {} }";
    let scratch = ScratchCrate::new_native("ir1675-frame-type-invariants", source);
    let relation = LINKED_INVARIANT_RELATION.replace("(amount to \"amount\")", "()");
    let roles = crate::common::state_frame_identities::roles();
    for (predicate, absent) in [
        (Some("self.balance >= 1"), false),
        (None, true),
        (None, false),
    ] {
        let mut domain: serde_json::Value =
            serde_json::from_slice(&invariant_domain(predicate)).unwrap();
        let account = domain["types"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|ty| ty["identity"] == "ix://test/bank/Account")
            .unwrap();
        let deposit = account["operations"][0].as_object_mut().unwrap();
        deposit.remove("returns");
        deposit.insert("params".to_owned(), serde_json::json!([]));
        deposit.get_mut("frame").unwrap()["modifies"] =
            serde_json::json!(["ix://test/bank/Account/audit"]);
        let domain = serde_json::to_vec(&domain).unwrap();
        let mut control = type_invariant_control_for(&domain, &relation, false, absent, &scratch);
        let cancel = filament_exact::Cancel::new();
        let items = [StateFrameRole::Contract, StateFrameRole::Frame].map(|role| {
            ObligationItem::StateFrame {
                package: &control.package,
                clause: &control.clause,
                role,
                obligation: if role == StateFrameRole::Contract {
                    roles.contract()
                } else {
                    roles.frame()
                },
                link: control.link.as_link(),
            }
        });
        let outcome = negotiate_kani_native_obligations(
            &mut GenerationContext::new(&mut control.budget, &cancel),
            &KaniObligationRequest {
                ceilings: INSTALLED_CEILINGS,
                items: &items,
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            },
        )
        .unwrap();
        assert_eq!(outcome.records().len(), 2);
        for record in outcome.records() {
            if predicate.is_none() && !absent {
                assert!(
                    matches!(record.disposition, ObligationDisposition::Supported { .. }),
                    "{record:?}"
                );
                continue;
            }
            let ObligationDisposition::Unsupported {
                reason:
                    UnsupportedObligation::StateFrameRefused {
                        refusal: StateFrameRefusal::TypeInvariant { operation, reason },
                    },
            } = &record.disposition
            else {
                panic!("expected the rule's type-invariant refusal: {record:?}");
            };
            assert_eq!(operation, "deposit");
            if absent {
                assert_eq!(reason, &TypeInvariantRefusal::Unavailable);
            } else {
                assert!(matches!(reason, TypeInvariantRefusal::Unsupported(original)
                    if original.slot == TypeInvariantSlot::Receiver
                        && original.invariant.clause.as_ref() == "NonZeroBalance"));
            }
        }
    }
}

#[trace("FR-015-AC-178", "TC-025")]
#[test]
fn ir1675_refuses_the_named_unsupported_invariant_and_distinguishes_unavailable() {
    use filament_codegen_kani_gen::kani::generate::outcome::{
        TypeInvariantRefusal, TypeInvariantSlot,
    };
    use filament_contract_codegen::{ObligationDisposition, UnsupportedObligation};

    let scratch = ScratchCrate::new_native(
        "ir1675-refused-facts",
        &invariant_subject("amount.f.min(10)"),
    );
    let cancel = filament_exact::Cancel::new();
    let mut unsupported = type_invariant_control(
        Some("(if self.balance = 0 then 0 else 1) = 1"),
        false,
        false,
        &scratch,
    );
    let outcome = unsupported.generate(&cancel);
    match &outcome.records()[0].disposition {
        ObligationDisposition::Unsupported {
            reason:
                UnsupportedObligation::TypeInvariant {
                    operation,
                    reason: TypeInvariantRefusal::Unsupported(original),
                },
        } => {
            assert_eq!(operation, "deposit");
            assert_eq!(original.invariant.clause.as_ref(), "NonZeroBalance");
            assert_eq!(original.slot, TypeInvariantSlot::Receiver);
        }
        other => panic!("expected the original invariant refusal, got {other:?}"),
    }
    let mut empty = type_invariant_control(None, false, false, &scratch);
    let cancelled = filament_exact::Cancel::new();
    cancelled.cancel(filament_exact::CancelCause::Requested);
    assert!(matches!(
        empty.try_generate(&cancelled),
        Err(filament_contract_codegen::KaniObligationError::Stopped(
            filament_contract_model::CheckedTraversalBudgetError::Cancelled {
                cause: filament_exact::CancelCause::Requested,
                ..
            }
        ))
    ));
    let emitted = linked_invariant_harness(empty.generate(&cancel));
    assert!(!emitted.record.contents.contains("assumedTypeInvariants"));
    let mut absent = type_invariant_control(None, false, true, &scratch);
    let outcome = absent.generate(&cancel);
    assert!(
        matches!(
            &outcome.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::TypeInvariant { operation, reason: TypeInvariantRefusal::Unavailable },
            } if operation == "deposit"
        ),
        "{:?}",
        outcome.records()
    );
}

fn run_type_invariant_control(
    control: &mut TypeInvariantControl,
    scratch: &ScratchCrate,
    subject: &str,
) -> (InstalledRun, KaniV2ClauseObligationHarness) {
    let harness = linked_invariant_harness(control.generate(&filament_exact::Cancel::new()));
    fs::write(
        scratch.directory.path.join("src/lib.rs"),
        format!("{}\n{subject}", harness.rust.contents),
    )
    .unwrap();
    let proof = run_installed(scratch, &harness);
    (proof, harness)
}

#[trace("FR-015-AC-179", "FR-015-AC-180", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn ir1675_real_kani_requires_a_reachable_call_and_refutes_a_return_invariant_mutant() {
    for (label, result, impossible) in [
        ("ir1675-healthy", "amount.f.min(10)", false),
        ("ir1675-empty-intersection", "amount.f.min(10)", true),
        (
            "ir1675-result-mutant",
            "if amount.f > 10 { 11 } else { amount.f }",
            false,
        ),
    ] {
        let subject = invariant_subject(result);
        let scratch = ScratchCrate::new_native(label, &subject);
        let mut control =
            type_invariant_control(Some("self.balance >= 1"), impossible, false, &scratch);
        let (run, harness) = run_type_invariant_control(&mut control, &scratch, &subject);
        match label {
            "ir1675-healthy" => assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified),
            "ir1675-empty-intersection" => assert!(
                matches!(
                    run.evidence.outcome,
                    KaniRunOutcome::CoverUnsatisfied { .. }
                ),
                "{:?}",
                run.evidence.outcome,
            ),
            _ => {
                let playback = assert_two_phase_structure(
                    &run,
                    &harness,
                    "type invariant ix://test/bank/Receipt/MaximumReceipt on result",
                );
                let values = playback_values(playback);
                assert!(!values.is_empty());
                assert_eq!(values.len() % 3, 0);
                assert!(
                    values
                        .chunks_exact(3)
                        .all(|draw| (11..=1000).contains(&draw[2])),
                    "{values:?}"
                );
            }
        }
    }
}

#[trace("FR-015-AC-132", "FR-017-AC-64", "TC-025")]
#[test]
fn the_matrix_status_of_the_enumeration_rows_says_enumeration_evidence_without_proof_wording() {
    let matrix =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/kani/matrix/tests.md"))
            .expect("the matrix index");
    for id in ["FR-015-AC-132", "FR-017-AC-64"] {
        let row = matrix
            .lines()
            .find(|line| line.starts_with("| FR-0") && line.contains(&format!("| {id} |")))
            .unwrap_or_else(|| panic!("a matrix row for {id}"));
        let status = row.split('|').nth(4).expect("status column");
        assert!(status.contains("enumeration evidence"), "{id}: {status}");
        for token in BANNED_TOKENS {
            assert!(
                !status.contains(token),
                "{id} status contains `{token}`: {status}"
            );
        }
    }
}

/// FR-056-AC-13 (IR-1526): through CG's runner under installed Kani, the clause a measured table
/// lets through ends with an executed verdict, recorded with its wall time, the Kani version and
/// CG's generator and kernel versions; and integer multiply under a measured-bad row is refused
/// before any Kani launch. The Decimal multiply row waits for IR-1444.
#[trace("FR-056-AC-13", "TC-070")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_070_real_kani_runs_the_clause_the_table_lets_through_and_refuses_the_measured_bad_multiply() {
    use filament_contract_codegen::{
        negotiate_kani_obligations_with_options, GenerationOptions, IntegerRoute,
        GENERATOR_VERSION, KERNEL_VERSION,
    };
    let scratch = TemporaryDirectory::new("ir1526-kani-table");
    let table = scratch.path.join("table.json");
    fs::write(
        &table,
        serde_json::to_vec(&[serde_json::json!({
            "operation_ids": ["filament.op.integer.mul"],
            "route": "general",
            "max_operand_bits": 21,
            "collection_bound": null,
            "verdict": "not_tractable",
            "wall_seconds": 600,
            "peak_bytes": 17_179_869_184_u64,
            "kani_version": "0.68.0",
            "cbmc_version": "6.11.0",
            "solver_version": "cadical",
            "generator_version": GENERATOR_VERSION,
            "kernel_version": KERNEL_VERSION,
        })])
        .unwrap(),
    )
    .unwrap();
    let options = GenerationOptions {
        tractability_table: Some(table),
    };
    let negotiate = |package: &filament_contract_model::CheckedPackageV2,
                     clause: &filament_contract_model::CheckedNodeId,
                     route: IntegerRoute| {
        negotiate_kani_obligations_with_options(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                ceilings: INSTALLED_CEILINGS,
                items: &[ObligationItem::V2Clause {
                    package,
                    clause,
                    claim: &crate::common::v2_claim::claim_for(package, clause),
                    link: None,
                    dependencies: None,
                }],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
            },
            &options,
            route,
        )
        .expect("the request negotiates")
    };

    // The multiply is refused before a harness exists, so no Kani launch can follow.
    let (package, clause) = Twin::with_two_parameter_precondition(
        (0, 1 << 20),
        (0, 1 << 20),
        "other * offset + 3 <= 100",
    )
    .emitted_package("TwoParameters");
    let refused = negotiate(&package, &clause, IntegerRoute::General);
    assert!(matches!(
        &refused.records()[0].disposition,
        filament_contract_codegen::ObligationDisposition::Unsupported {
            reason: filament_contract_codegen::UnsupportedObligation::V2ClauseNotTractable { .. }
        }
    ));
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = refused
    else {
        panic!("the request is valid");
    };
    assert!(v2_clause_harnesses.is_empty(), "no harness, so no launch");
    // A multiply narrower than the row's bound is not refused. The native route renders no
    // two-parameter precondition, so the clause is negotiated on the general route, the route of
    // the row; no Kani is launched for it.
    let (narrow, narrow_clause) = Twin::with_two_parameter_precondition(
        (0, 1 << 9),
        (0, 1 << 9),
        "other * offset + 3 <= 100",
    )
    .emitted_package("TwoParameters");
    assert!(matches!(
        &negotiate(&narrow, &narrow_clause, IntegerRoute::General).records()[0].disposition,
        filament_contract_codegen::ObligationDisposition::Supported { .. }
    ));

    // The clause the table lets through runs under installed Kani to an executed verdict.
    let (package, clause) =
        Twin::with_bounded_amount_implication().emitted_package("BalanceNeverDrops");
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        ..
    } = negotiate(&package, &clause, IntegerRoute::Native)
    else {
        panic!("the clause negotiates");
    };
    let harness = v2_clause_harnesses.remove(0);
    let lib = format!(
        "{}{}",
        harness.rust.contents,
        subject_module(HEALTHY_SUBJECT)
    );
    let crate_scratch = ScratchCrate::new("ir1526-kani-healthy", &lib, None);
    let started = Instant::now();
    let run = run_installed(&crate_scratch, &harness);
    let wall = started.elapsed();
    assert!(
        matches!(
            run.evidence.outcome,
            KaniRunOutcome::Verified | KaniRunOutcome::Falsified { .. }
        ),
        "an executed verdict, got {:?}",
        run.evidence.outcome
    );
    let kani_version = Command::new("cargo")
        .args(["kani", "--version"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    println!(
        "IR1526 verdict={:?} wall={:.1}s kani=`{kani_version}` generator={GENERATOR_VERSION} kernel={KERNEL_VERSION}",
        run.evidence.outcome,
        wall.as_secs_f64()
    );
}
