//! FR-014-AC-6: generated exact scalar oracles and direct Contract Runtime
//! execution agree on the FSpec TC-185, TC-186, TC-187, TC-192 and TC-193
//! vectors, in outcome, every admitted charge, every consumed counter, and
//! the outcome of denying each admitted charge.
//!
//! Nothing generated is committed. This module generates bounded corpus cohorts,
//! compiles their oracle functions in one scratch crate whose integration test is
//! `tests/exact_scalar_support/agreement_cases.rs`, and runs that test. The
//! scratch-crate runner, [`run_agreement_cases`], also serves the function
//! application agreement module. Composite equality uses the runner variant
//! that assigns distinct test-only package names before sharing a target dir.

use ix_trace_rs::trace;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn derive_bounded_scalar_items(
    package: &filament_contract_model::CheckedPackageV2,
    nodes: &[filament_contract_model::CheckedNodeId],
) -> (
    filament_exact::Bounds,
    filament_exact::StorageBudget,
    Vec<filament_contract_codegen::ExactScalarItem>,
) {
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let items =
        filament_contract_codegen::derive_exact_scalar_items(package, nodes, &bounds, &storage)
            .expect("checked scalar graph derives its requested items")
            .into_iter()
            .map(|item| item.expect("admitted scalar item derives"))
            .collect();
    (bounds, storage, items)
}

/// Development dependencies the agreement support modules use beyond the
/// Contract Runtime the generated crate already depends on. Matching
/// constraints from this repository's manifest use its seeded dependency
/// resolution before the locked native test.
pub(super) fn agreement_dev_dependencies() -> String {
    format!(
        "fsl-eval = {{ {} }}\nfsl-foundation = {{ {} }}\nfsl-model-intake = {{ {} }}\nfsl-replay = {{ version = \"0.3.0\", {} }}\nserde_json = \"=1.0.151\"\nsha2 = \"=0.10.9\"\nix-trace-rs = {{ version = \"0.1.2\", {} }}\nfilament-exact = {{ {}, features = [\"test-support\"] }}\n",
        filament_contract_codegen::FSL_REPLAY_DEPENDENCY_SOURCE,
        filament_codegen_core::core::profile::FSL_FOUNDATION_DEPENDENCY_SOURCE,
        filament_codegen_core::core::profile::FSL_MODEL_INTAKE_DEPENDENCY_SOURCE,
        filament_contract_codegen::FSL_REPLAY_DEPENDENCY_SOURCE,
        filament_contract_codegen::TRACE_DEPENDENCY_SOURCE,
        filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
    )
}

/// Writes `artifacts` (path, contents) as a crate at `<target tmp>/<label>`,
/// adds `extra_files` beside them, registers `cases` (a path under this
/// repository's root) as the crate's one `agreement` integration test, runs it
/// offline, and asserts that it succeeded and that every `#[test]` in `cases`
/// ran and passed.
///
/// Scratch packages have distinct test-only identities and share dependency artifacts.
/// Their emitted library names stay unchanged so the authoritative cases keep their imports.
pub(super) fn run_agreement_cases<'a>(
    label: &str,
    artifacts: impl IntoIterator<Item = (&'a str, &'a str)>,
    extra_files: &[(&'a str, &'a str)],
    cases: &str,
) {
    run_agreement_cases_with_expectation(label, artifacts, extra_files, cases, None, None);
}

enum SharedTarget<'a> {
    AdmittedEnum(&'a str),
}

/// Stage one composite equality case as a distinct package in the scratch workspace.
#[ix_trace_rs::string_edge]
pub(super) fn stage_composite_agreement_case<'a>(
    workspace: &Path,
    label: &str,
    artifacts: impl IntoIterator<Item = (&'a str, &'a str)>,
    extra_files: &[(&'a str, &'a str)],
    cases: &str,
) -> Vec<String> {
    let root = workspace.join(label);
    let mut wrote_manifest = false;
    for (path, contents) in artifacts.into_iter().chain(extra_files.iter().copied()) {
        wrote_manifest |= path == "Cargo.toml";
        let destination = root.join(path);
        fs::create_dir_all(destination.parent().expect("artifact paths are relative"))
            .expect("create composite scratch directory");
        fs::write(destination, contents).expect("write composite scratch file");
    }
    assert!(wrote_manifest, "{label}: generation emitted no Cargo.toml");
    let manifest_path = root.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path).expect("read composite manifest");
    let mut manifest = composite_manifest_for_shared_target(&manifest, label);
    assert_eq!(manifest.matches("[workspace]\n").count(), 1);
    manifest = manifest.replacen("[workspace]\n", "", 1);
    let cases_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(cases);
    write!(
        manifest,
        "\n[[test]]\nname = \"agreement\"\npath = {:?}\n\n[dev-dependencies]\n{}",
        cases_path.to_str().expect("UTF-8 repository path"),
        agreement_dev_dependencies(),
    )
    .expect("write to String");
    fs::write(manifest_path, manifest).expect("write composite workspace member");
    let source = fs::read_to_string(cases_path).expect("read composite agreement cases");
    let expected = source
        .lines()
        .zip(source.lines().skip(1))
        .filter(|(attribute, _)| attribute.trim() == "#[test]")
        .map(|(_, next)| {
            next.trim()
                .strip_prefix("fn ")
                .and_then(|signature| signature.split_once('('))
                .map(|(name, _)| name.to_owned())
                .expect("composite test name follows #[test]")
        })
        .collect::<Vec<_>>();
    assert!(!expected.is_empty(), "{label}: {cases} declares no test");
    expected
}

/// Build and run all distinct composite packages through one Cargo workspace invocation.
#[ix_trace_rs::string_edge]
pub(super) fn run_composite_agreement_workspace(workspace: &Path, cases: &[(String, Vec<String>)]) {
    let members = cases
        .iter()
        .map(|(label, _)| format!("\"{label}\""))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        workspace.join("Cargo.toml"),
        format!("[workspace]\nmembers = [{members}]\nresolver = \"2\"\n"),
    )
    .expect("write composite scratch workspace");
    super::scratch_crate::resolve_seeded_lock(workspace);

    // Cargo can compile the distinct packages together; the mutex still protects their
    // shared target while it compiles and executes every native agreement test.
    let build = super::scratch_crate::lock_agreement_build();
    let output = Command::new(env!("CARGO"))
        .args([
            "test",
            "--locked",
            "--offline",
            "--workspace",
            "--test",
            "agreement",
        ])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(workspace)
        .output()
        .expect("run composite agreement workspace");
    drop(build);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "composite agreement workspace failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut passed = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("test result: ok. "))
        .map(|rest| {
            rest.split(' ')
                .next()
                .expect("test summary has a count")
                .parse::<usize>()
                .expect("test summary count is numeric")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        passed.len(),
        cases.len(),
        "every composite package must run"
    );
    assert!(
        passed.iter().all(|count| *count > 0),
        "every package has native assertions"
    );
    let mut expected_counts = cases
        .iter()
        .map(|(_, names)| names.len())
        .collect::<Vec<_>>();
    passed.sort_unstable();
    expected_counts.sort_unstable();
    assert_eq!(
        passed, expected_counts,
        "each package's native test count must match"
    );
    for name in cases.iter().flat_map(|(_, names)| names) {
        assert_eq!(
            stdout
                .lines()
                .filter(|line| *line == format!("test {name} ... ok"))
                .count(),
            1,
            "native agreement test {name} must pass exactly once"
        );
    }
}

/// Keep generated enum variants in distinct scratch packages while reusing their
/// dependency build. The library name stays the emitted name used by the cases.
pub(super) fn run_enum_agreement_cases<'a>(
    label: &str,
    artifacts: impl IntoIterator<Item = (&'a str, &'a str)>,
    extra_files: &[(&'a str, &'a str)],
    cases: &str,
) {
    run_agreement_cases_with_expectation(
        label,
        artifacts,
        extra_files,
        cases,
        None,
        Some(SharedTarget::AdmittedEnum(label)),
    );
}

pub(super) fn run_enum_agreement_mutant<'a>(
    label: &str,
    artifacts: impl IntoIterator<Item = (&'a str, &'a str)>,
    extra_files: &[(&'a str, &'a str)],
    cases: &str,
    failed_test: &str,
) {
    run_agreement_cases_with_expectation(
        label,
        artifacts,
        extra_files,
        cases,
        Some(failed_test),
        Some(SharedTarget::AdmittedEnum(label)),
    );
}

fn run_agreement_cases_with_expectation<'a>(
    label: &str,
    artifacts: impl IntoIterator<Item = (&'a str, &'a str)>,
    extra_files: &[(&'a str, &'a str)],
    cases: &str,
    failed_test: Option<&str>,
    shared_target: Option<SharedTarget<'_>>,
) {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let root = scratch.join(label);
    let _ = fs::remove_dir_all(&root);
    let mut wrote_manifest = false;
    for (path, contents) in artifacts.into_iter().chain(extra_files.iter().copied()) {
        wrote_manifest |= path == "Cargo.toml";
        let destination = root.join(path);
        fs::create_dir_all(destination.parent().expect("artifact paths are relative"))
            .expect("create scratch crate directory");
        fs::write(&destination, contents).expect("write scratch crate file");
    }
    assert!(wrote_manifest, "{label}: generation emitted no Cargo.toml");

    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cases_path = repository.join(cases);
    let manifest_path = root.join("Cargo.toml");
    let mut manifest = fs::read_to_string(&manifest_path).expect("read generated manifest");
    manifest = match shared_target {
        Some(SharedTarget::AdmittedEnum(package_name)) => {
            enum_manifest_for_shared_target(&manifest, package_name)
        }
        None => agreement_manifest_for_shared_target(&manifest, label),
    };
    let target_dir = super::scratch_crate::agreement_target();
    write!(
        manifest,
        "\n[[test]]\nname = \"agreement\"\npath = {:?}\n\n[dev-dependencies]\n{}",
        cases_path.to_str().expect("UTF-8 repository path"),
        agreement_dev_dependencies(),
    )
    .expect("write to String");
    fs::write(&manifest_path, manifest).expect("extend generated manifest");
    let metadata = super::scratch_crate::resolve_seeded_lock(&root);
    assert!(
        metadata["packages"]
            .as_array()
            .expect("Cargo metadata packages")
            .iter()
            .all(|package| package["name"] != "filament-contract-codegen"),
        "generated oracle metadata must not resolve the Codegen package"
    );

    // Cargo locks compilation, but releases its lock before executing the test. Keep
    // the complete command serialized so a sibling cannot replace its executable.
    let build = super::scratch_crate::lock_agreement_build();
    let output = Command::new(env!("CARGO"))
        .args(["test", "--locked", "--offline", "--test", "agreement"])
        .env("CARGO_TARGET_DIR", target_dir)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(&root)
        .output()
        .expect("spawn cargo");
    drop(build);
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(failed_test) = failed_test {
        assert_eq!(
            output.status.code(),
            Some(101),
            "{label}: expected Cargo native test failure"
        );
        assert!(
            stdout
                .lines()
                .any(|line| line.starts_with("running ") && line.ends_with(" tests")),
            "{label}: no native test dispatch: {stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            stdout
                .lines()
                .any(|line| line == format!("test {failed_test} ... FAILED")),
            "{label}: required assertion did not fail: {stdout}"
        );
        assert!(
            stdout.contains("test result: FAILED."),
            "{label}: missing native failure summary: {stdout}"
        );
        return;
    }
    assert!(
        output.status.success(),
        "{label}: generated crate did not pass its agreement cases:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let declared = fs::read_to_string(&cases_path)
        .expect("read agreement cases")
        .matches("#[test]")
        .count();
    let passed = stdout
        .lines()
        .find_map(|line| line.strip_prefix("test result: ok. "))
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or_else(|| panic!("{label}: no test summary in cargo output:\n{stdout}"));
    assert!(declared > 0, "{label}: {cases} declares no test");
    assert_eq!(
        passed, declared,
        "{label}: every agreement case must run and pass:\n{stdout}"
    );
}

fn agreement_manifest_for_shared_target(manifest: &str, label: &str) -> String {
    let package_prefix = "[package]\nname = \"";
    let original_name = manifest
        .strip_prefix(package_prefix)
        .and_then(|rest| rest.split_once('"'))
        .map(|(name, _)| name)
        .expect("generated manifest starts with its package name");
    let package = format!("{package_prefix}{original_name}\"\n");
    assert_eq!(manifest.matches(&package).count(), 1);
    let manifest = manifest.replacen(
        &package,
        &format!("{package_prefix}agreement-{label}\"\n"),
        1,
    );
    let library = "[lib]\npath = \"src/lib.rs\"\n";
    assert_eq!(manifest.matches(library).count(), 1);
    manifest.replacen(
        library,
        &format!(
            "[lib]\nname = \"{}\"\npath = \"src/lib.rs\"\n",
            original_name.replace('-', "_")
        ),
        1,
    )
}

pub(super) fn composite_manifest_for_shared_target(manifest: &str, package_name: &str) -> String {
    let original = format!(
        "[package]\nname = \"{}\"\n",
        filament_contract_codegen::COMPOSITE_EQUALITY_CRATE_NAME
    );
    assert_eq!(
        manifest.matches(&original).count(),
        1,
        "composite corpus must retain its generated package manifest"
    );
    assert_eq!(
        manifest.matches("\nname = ").count(),
        1,
        "composite corpus must not declare an explicit library name"
    );
    manifest.replacen(
        &original,
        &format!("[package]\nname = \"{package_name}\"\n"),
        1,
    )
}

fn enum_manifest_for_shared_target(manifest: &str, package_name: &str) -> String {
    let manifest = composite_manifest_for_shared_target(manifest, package_name);
    let original = "[lib]\npath = \"src/lib.rs\"\n";
    assert_eq!(manifest.matches(original).count(), 1);
    manifest.replacen(
        original,
        &format!(
            "[lib]\nname = \"{}\"\npath = \"src/lib.rs\"\n",
            filament_contract_codegen::COMPOSITE_EQUALITY_CRATE_NAME.replace('-', "_")
        ),
        1,
    )
}

/// A common target must never cause Cargo to run a sibling crate's compiled library.
/// Provenance: IR-1116.
#[test]
fn composite_shared_target_keeps_generated_libraries_distinct() {
    assert_shared_target_isolation("composite-shared-target-isolation", false);
}

#[test]
#[trace("TC-024", "FR-014-AC-6")]
fn shared_target_preserves_fixed_library_imports_without_reusing_sibling_code() {
    assert_shared_target_isolation("agreement-shared-target-isolation", true);
}

fn assert_shared_target_isolation(label: &str, preserve_library: bool) {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let root = scratch.join(label);
    let _ = fs::remove_dir_all(&root);
    let target = root.join("target");
    let original = format!(
        "[package]\nname = \"{}\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/lib.rs\"\n\n[workspace]\n",
        filament_contract_codegen::COMPOSITE_EQUALITY_CRATE_NAME
    );

    for (case, value) in [("alpha", 11), ("beta", 29), ("alpha", 11)] {
        let package_name = format!(
            "{}-{case}",
            filament_contract_codegen::COMPOSITE_EQUALITY_CRATE_NAME
        );
        let crate_name = if preserve_library {
            filament_contract_codegen::COMPOSITE_EQUALITY_CRATE_NAME.replace('-', "_")
        } else {
            package_name.replace('-', "_")
        };
        let directory = root.join(case);
        fs::create_dir_all(directory.join("src")).expect("create isolated scratch library");
        fs::create_dir_all(directory.join("tests")).expect("create isolated scratch tests");
        let manifest = if preserve_library {
            agreement_manifest_for_shared_target(&original, &package_name)
        } else {
            composite_manifest_for_shared_target(&original, &package_name)
        };
        fs::write(directory.join("Cargo.toml"), manifest).expect("write isolated manifest");
        fs::write(
            directory.join("src/lib.rs"),
            format!("pub fn source_value() -> u32 {{ {value} }}\n"),
        )
        .expect("write isolated library");
        fs::write(
            directory.join("tests/agreement.rs"),
            format!(
                "#[test] fn source_is_this_case() {{ assert_eq!({crate_name}::source_value(), {value}); }}\n"
            ),
        )
        .expect("write isolated test");
        let output = Command::new(env!("CARGO"))
            .args(["test", "--offline", "--test", "agreement"])
            .env("CARGO_TARGET_DIR", &target)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .current_dir(&directory)
            .output()
            .expect("run isolated test");
        assert!(
            output.status.success(),
            "{case} linked a sibling artifact: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("test result: ok. 1 passed; 0 failed"),
            "{case} did not run its isolation assertion: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

/// The `names.rs` a scratch crate's agreement cases `include!` into their `generated` module:
/// `pub use` of each generated item of crate `crate_name` under the name the cases call it by, then
/// `extra` verbatim. Generated names are readable plus a positional counter, so the cases never
/// spell one; the harness maps them from the claim map here.
pub(super) fn names_file(crate_name: &str, aliases: &[(String, String)], extra: &str) -> String {
    let crate_ident = crate_name.replace('-', "_");
    let mut names = String::new();
    for (generated, alias) in aliases {
        writeln!(names, "pub use {crate_ident}::{generated} as {alias};").expect("write to String");
    }
    names.push_str(extra);
    names
}

/// Each corpus node the scalar agreement cases execute, by fixture code, and the name they call
/// its generated oracle by.
const SCALAR_ORACLE_NAMES: &[(u32, &str)] = &[
    (1001, "integer_add"),
    (1002, "integer_negate"),
    (1003, "integer_subtract"),
    (1004, "integer_multiply"),
    (1011, "divide_truncating"),
    (1012, "divide_floor"),
    (1013, "divide_euclidean"),
    (1014, "divide_bounded"),
    (1021, "modulo_bounded"),
    (1031, "rational_add"),
    (1032, "rational_divide"),
    (1033, "integer_divide"),
    (1034, "rational_subtract"),
    (1035, "rational_multiply"),
    (1036, "rational_negate"),
    (1041, "integer_less"),
    (1042, "decimal_at_most"),
    (1043, "rational_greater"),
    (1044, "integer_at_most"),
    (1045, "integer_at_least"),
    (1051, "decimal_add"),
    (1052, "decimal_divide"),
    (1053, "decimal_round"),
    (1054, "decimal_subtract"),
    (1055, "decimal_multiply"),
    (1056, "decimal_negate"),
    (1061, "binary32_add"),
    (1062, "binary64_divide"),
    (1063, "binary64_total_order"),
    (1064, "narrow_to_binary32"),
    (1065, "binary32_subtract"),
    (1066, "binary64_multiply"),
    (1067, "binary32_numeric_equal"),
    (1068, "binary64_bit_identical"),
    (1072, "text_less"),
    (1073, "enum_less"),
    (1081, "quantity_add"),
    (1082, "quantity_multiply"),
    (1083, "quantity_power"),
    (1140, "quantity_convert"),
    (1084, "quantity_less"),
    (1088, "quantity_subtract"),
    (1089, "quantity_divide"),
    (1111, "text_equal"),
    (1112, "text_not_equal"),
    (1113, "text_at_most"),
    (1114, "text_greater"),
    (1115, "text_at_least"),
    (1121, "enum_equal"),
    (1122, "enum_not_equal"),
    (1123, "enum_at_most"),
    (1124, "enum_greater"),
    (1125, "enum_at_least"),
    (1131, "quantity_equal"),
    (1132, "quantity_not_equal"),
    (1133, "quantity_at_most"),
    (1134, "quantity_greater"),
    (1135, "quantity_at_least"),
];

/// The bounded admitted cohorts emit every corpus oracle, and the unchanged
/// agreement cases execute those generated functions together against direct
/// runtime calls. The scratch crate shares one stop type across the cohorts;
/// only the duplicate generated stop declarations are replaced, while every
/// generated oracle function and its helper remains as emitted.
#[trace("FR-014-AC-6", "FR-014-AC-9", "TC-024")]
#[test]
fn tc_024_generated_scalar_crate_agrees_with_direct_runtime() {
    let cohorts = super::exact_scalar_generation::corpus_cohort_oracles();
    let mut artifacts = Vec::<(String, String)>::new();
    let mut exports = BTreeMap::new();
    let mut stop_variants = BTreeMap::new();
    let mut modules = String::new();
    for (index, oracles) in cohorts.iter().enumerate() {
        let manifest = oracles
            .artifacts
            .iter()
            .find(|artifact| artifact.path == "Cargo.toml")
            .expect("bounded cohort emits a manifest");
        if index == 0 {
            artifacts.push((manifest.path.clone(), manifest.contents.clone()));
        } else {
            assert_eq!(manifest.contents, artifacts[0].1, "cohort manifest drift");
        }
        let source = oracles
            .artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("bounded cohort emits Rust source");
        let source = shared_stop_source(&source.contents, &mut stop_variants);
        let module = format!("cohort_{index}");
        writeln!(modules, "mod {module};").expect("write to String");
        artifacts.push((format!("src/{module}.rs"), source));
        for claim in &oracles.claim_map.items {
            let filament_contract_codegen::ClaimDisposition::Generated(generated) = &claim.result
            else {
                continue;
            };
            let export = format!("{module}_{}", generated.symbol);
            assert!(
                exports
                    .insert(claim.node_id.clone(), export.clone())
                    .is_none(),
                "one requested scalar node must have one generated oracle"
            );
            writeln!(
                modules,
                "pub use {module}::{} as {export};",
                generated.symbol
            )
            .expect("write to String");
        }
    }
    assert!(!cohorts.is_empty(), "bounded scalar corpus has no cohorts");
    let mut root = String::from(
        "use filament_exact as rt;\n\
         /// Why a generated oracle stopped before an operator outcome.\n\
         #[derive(Clone, Copy, Debug, Eq, PartialEq)]\n\
         pub enum OracleStop {\n",
    );
    for variant in stop_variants.values() {
        writeln!(root, "    {variant}").expect("write to String");
    }
    root.push_str("}\n");
    root.push_str(&modules);
    artifacts.push(("src/lib.rs".to_owned(), root));
    let aliases = SCALAR_ORACLE_NAMES
        .iter()
        .map(|(code, alias)| {
            let node = super::exact_scalar_generation::package::code_id(*code);
            (
                exports
                    .get(&node)
                    .unwrap_or_else(|| panic!("scalar corpus code {code} has no oracle"))
                    .clone(),
                (*alias).to_owned(),
            )
        })
        .collect::<Vec<_>>();
    let names = names_file(
        filament_contract_codegen::EXACT_SCALAR_CRATE_NAME,
        &aliases,
        "",
    );
    run_agreement_cases(
        "exact-scalar-agreement",
        artifacts
            .iter()
            .map(|(path, contents)| (path.as_str(), contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/exact_scalar_support/agreement_cases.rs",
    );
}

/// The admitted compound forms are generated and then executed against the
/// owning quantity runtime, including each admitted charge and its denial.
#[trace("FR-014-AC-61", "TC-024")]
#[test]
fn admitted_compound_conversion_oracles_agree_with_runtime() {
    use filament_contract_codegen::generate_exact_scalar_oracles;

    let (package, ids) =
        super::exact_scalar_generation::package::compound_quantity_package().admit_resolved();
    let codes = [9902, 9904, 9905, 9906, 9907];
    let nodes =
        codes.map(|code| ids.resolve(&super::exact_scalar_generation::package::code_id(code)));
    let (bounds, storage, items) = derive_bounded_scalar_items(&package, &nodes);
    let oracles = generate_exact_scalar_oracles(&package, &items, &bounds, &storage)
        .expect("admitted compound conversions generate");
    let aliases = nodes
        .iter()
        .zip([
            "compound_target",
            "compound_source",
            "quantity_square",
            "compound_chain",
            "quantity_product",
        ])
        .map(|(node, alias)| {
            let claim = oracles
                .claim_map
                .items
                .iter()
                .find(|claim| &claim.node_id == node)
                .expect("requested conversion claim");
            let filament_contract_codegen::ClaimDisposition::Generated(generated) = &claim.result
            else {
                panic!("compound conversion refused: {claim:?}")
            };
            (generated.symbol.clone(), alias.to_owned())
        })
        .collect::<Vec<_>>();
    let names = names_file(
        filament_contract_codegen::EXACT_SCALAR_CRATE_NAME,
        &aliases,
        "",
    );
    run_agreement_cases(
        "compound-conversion-agreement",
        oracles
            .artifacts
            .iter()
            .map(|artifact| (artifact.path.as_str(), artifact.contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/exact_scalar_support/compound_conversion_agreement_cases.rs",
    );
}

/// Keep the generator's function bytes and local helpers intact while making
/// all cohort modules use the same stop type for one agreement test crate.
fn shared_stop_source(source: &str, variants: &mut BTreeMap<String, String>) -> String {
    const STOP_DOC: &str = "/// Why a generated oracle stopped before an operator outcome.\n";
    let start = source
        .find(STOP_DOC)
        .expect("generated scalar source declares OracleStop");
    let enum_start = source[start..]
        .find("pub enum OracleStop {\n")
        .map(|offset| start + offset)
        .expect("generated scalar source declares OracleStop enum");
    let end = source[enum_start..]
        .find("\n}\n")
        .map(|offset| enum_start + offset + "\n}\n".len())
        .expect("generated OracleStop enum closes");
    for line in source[enum_start..end].lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with("///") || line == "}" {
            continue;
        }
        assert!(line.ends_with(','), "generated OracleStop variant: {line}");
        let name = line.split(['(', ',']).next().expect("variant name");
        if let Some(previous) = variants.insert(name.to_owned(), line.to_owned()) {
            assert_eq!(
                previous, line,
                "generated OracleStop variant {name} drifted"
            );
        }
    }
    let mut shared = String::with_capacity(source.len());
    shared.push_str(&source[..start]);
    shared.push_str("pub use crate::OracleStop;\n");
    shared.push_str(&source[end..]);
    shared
}

/// Each Boolean connective and scalar equality generated from admitted V2 nodes agrees with
/// direct Contract Runtime calls in outcomes, charges, counters and each single-charge denial.
#[trace("FR-014-AC-37", "FR-014-AC-70", "FR-014-AC-71", "TC-024")]
#[test]
fn tc_024_v2_boolean_and_equality_oracles_agree_with_direct_runtime() {
    let oracles = super::exact_scalar_generation::boolean_oracles();
    let aliases = [
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_AND,
            "boolean_and",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_OR,
            "boolean_or",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_NOT,
            "boolean_not",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_IMPLIES,
            "boolean_implies",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_EQ,
            "boolean_eq",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_NE,
            "boolean_ne",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_SHORT_CIRCUIT,
            "boolean_short_circuit",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_LAZY_AND,
            "boolean_lazy_and",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_BOOLEAN_LAZY_OR,
            "boolean_lazy_or",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_INTEGER_EQ,
            "integer_eq",
        ),
        (
            super::exact_scalar_generation::package::DERIVE_INTEGER_NE,
            "integer_ne",
        ),
        (1041, "integer_lt"),
        (1044, "integer_le"),
        (
            super::exact_scalar_generation::package::DERIVE_INTEGER_GT,
            "integer_gt",
        ),
        (1045, "integer_ge"),
    ]
    .map(|(code, alias)| {
        (
            super::exact_scalar_generation::symbol(&oracles, code),
            alias.to_owned(),
        )
    });
    let names = names_file(
        filament_contract_codegen::EXACT_SCALAR_CRATE_NAME,
        &aliases,
        "",
    );
    run_agreement_cases(
        "v2-boolean-scalar-agreement",
        oracles
            .artifacts
            .iter()
            .map(|artifact| (artifact.path.as_str(), artifact.contents.as_str())),
        &[("names.rs", names.as_str())],
        "tests/exact_scalar_support/boolean_agreement_cases.rs",
    );
}

/// Published carried-quantity vectors execute emitted Rust against their owning FSV API.
#[trace("TC-024", "FR-014-AC-62")]
#[trace("TC-024", "FR-014-AC-63")]
#[trace("TC-024", "FR-014-AC-64")]
#[trace("TC-024", "FR-014-AC-65")]
#[test]
fn carried_quantity_vectors_compile_and_agree_with_owner() {
    use filament_contract_codegen::generate_exact_scalar_oracles;
    let root =
        PathBuf::from(std::env::var_os("FSPEC_DIR").expect("FSPEC_DIR points at published FSpec"));
    let vectors: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("proposals/checked-package-v2/quantity-carrier-vectors.json"))
            .expect("published carrier vectors"),
    )
    .expect("carrier JSON");
    let targets = vectors["evaluation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["target"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    let mut failed = Vec::new();
    for (index, target) in targets.into_iter().enumerate() {
        let result = std::panic::catch_unwind(|| {
            let code = 42000 + u32::try_from(index).unwrap();
            let (package, ids) = super::exact_scalar_generation::package::carried_quantity_package(
                &vectors, target, code,
            )
            .admit_resolved();
            let node = ids.resolve(&super::exact_scalar_generation::package::code_id(code));
            let (bounds, storage, items) = derive_bounded_scalar_items(&package, &[node]);
            let oracles = generate_exact_scalar_oracles(&package, &items, &bounds, &storage)
                .expect("carried generation");
            let filament_contract_codegen::ClaimDisposition::Generated(generated) =
                &oracles.claim_map.items[0].result
            else {
                panic!(
                    "carried conversion refused: {:?}",
                    oracles.claim_map.items[0]
                );
            };
            assert_eq!(
                oracles.claim_map.items[0].operation.provenance,
                filament_contract_codegen::OperationProvenance::IrConfirmed
            );
            let operation_node = package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| node.node_id == items[0].node_id)
                .unwrap();
            let filament_contract_model::CheckedTerm::Application { operation, .. } =
                &operation_node.body
            else {
                panic!("conversion application")
            };
            let target_id = operation.member_declaration().unwrap().unwrap();
            assert_eq!(
                generated.quantity_conversion_target.as_ref(),
                Some(target_id)
            );
            let target_node = package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| &node.node_id == target_id)
                .unwrap();
            let filament_contract_model::CheckedTerm::Aggregate { members, .. } = &target_node.body
            else {
                panic!("carried target aggregate")
            };
            let member_target = |name: &str| -> &filament_contract_model::CheckedNodeId {
                members
                    .iter()
                    .find_map(|member| match member {
                        filament_contract_model::CheckedTerm::Binding {
                            name: actual,
                            value,
                            ..
                        } if actual.as_ref() == name => match value.as_ref() {
                            filament_contract_model::CheckedTerm::Reference { target } => {
                                Some(target)
                            }
                            _ => None,
                        },
                        _ => None,
                    })
                    .expect("target member reference")
            };
            let carrier_id = member_target("carrier");
            assert!(
                generated.checked_bounds.contains(carrier_id),
                "checked carrier is the target's actual bounded node"
            );
            let filament_contract_codegen::ExactScalarOperation::CarriedQuantityConversion {
                unit,
                ..
            } = &items[0].operation
            else {
                panic!("carried descriptor expected");
            };
            assert_eq!(unit.to_owned(), member_target("unit").to_owned());
            let names = names_file(
                filament_contract_codegen::EXACT_SCALAR_CRATE_NAME,
                &[(generated.symbol.clone(), "convert".to_owned())],
                &format!("pub const TARGET: &str = {target:?};\n"),
            );
            run_agreement_cases(
                &format!("carried-{target}"),
                oracles
                    .artifacts
                    .iter()
                    .map(|a| (a.path.as_str(), a.contents.as_str())),
                &[("names.rs", &names)],
                "tests/exact_scalar_support/carried_quantity_agreement_cases.rs",
            );
        });
        if result.is_err() {
            failed.push(target);
        }
    }
    assert!(
        failed.is_empty(),
        "carried targets with failed agreement: {failed:?}"
    );
}
