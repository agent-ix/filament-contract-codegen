//! Source audit for real prover tests and their named lanes.
//!
//! This deliberately classifies the test body by the prover launch it can reach. `#[ignore]`
//! text is not evidence that a test runs Kani or Verus, and it is not evidence that the test is
//! assigned to a lane.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ix_trace_rs::trace;
use syn::visit::{self, Visit};
use syn::{
    Expr, ExprCall, ExprMethodCall, ExprPath, Item, ItemFn, ItemMod, ItemUse, Lit, Meta,
    Path as SynPath, UseTree,
};

const CURRENT_KANI_TARGET: &str = "kani";
const PRIVATE_KANI_TARGET: &str = "kani-private";
const MEASUREMENT_TARGET: &str = "kani-measurements";
const VERUS_TARGET: &str = "verus";
const BOUNDED_KANI_TARGET: &str = "kani-bounded-controls";

const CURRENT_KANI_FILTERS: &[&str] = &[
    "kani_obligations",
    "kani_obligations_symbolic_domains",
    "skeleton_spine",
    "kani_stdout_capture",
    "bounded_kani_corpus",
    "kani_generation",
    "kani_batching",
    "kani_collection_operation",
    "enum_scalar_harness",
    "float_scalar_harness",
    "shadow_kani",
    "native_constant_divisor_8_bit",
    "native_div_floor_mutants",
    "generator_window_mutant_is_falsified",
];
const PRIVATE_KANI_LIB_FILTERS: &[&str] = &[
    "kani_render_private",
    "kani_graph_private",
    "kani_graph_field_private",
    "kani_graph_domain_private",
];
const PRIVATE_KANI_ROUTED_FILTERS: &[&str] =
    &["scalar_native_private", "scalar_replay_real_kani_private"];
const BOUNDED_KANI_FILTERS: &[&str] = &["installed_small_method_controls"];
const MEASUREMENT_FILTERS: &[&str] = &[
    "ir1526_probe_wide_integer_multiply_under_installed_kani",
    "ir1526_probe_native_route_under_installed_kani",
    "ir1530_probe_general_route_four_bit_subtraction",
    "ir1530_probe_general_route_two_bit_add",
    "general_route_constant_divisor_8_bit_floor_div_times_out",
    "general_route_symbolic_divisor_4_bit_floor_div_times_out",
    "general_route_symbolic_divisor_4_bit_euclidean_rem_times_out",
    "general_route_symbolic_divisor_4_bit_euclidean_mod_times_out",
    "general_route_zero_completing_mutant_times_out",
    "generated_i128_div",
    "generated_variable8_emitted_crate",
];

/// A file-level lane assignment. Functions are still discovered from Rust source and the lane
/// only applies when the discovered test actually reaches the matching backend.
struct LaneFile {
    path: &'static str,
    lane: &'static str,
    result_kind: ResultKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResultKind {
    Proof,
    Control,
    Measurement,
    ExpectedTimeout,
}

const LANE_FILES: &[LaneFile] = &[
    LaneFile {
        path: "tests/it/kani_obligations_value_clause.rs",
        lane: CURRENT_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/composite_shadow_kani.rs",
        lane: CURRENT_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_render_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_graph_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_graph_domain_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_graph_field_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_scalar_native_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/scalar_replay_real_kani_private.rs",
        lane: PRIVATE_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/constrained_method.rs",
        lane: BOUNDED_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "tests/it/kani_probes.rs",
        lane: MEASUREMENT_TARGET,
        result_kind: ResultKind::Measurement,
    },
    LaneFile {
        path: "tests/it/integer_division_harness.rs",
        lane: CURRENT_KANI_TARGET,
        result_kind: ResultKind::Control,
    },
    LaneFile {
        path: "crates/verus-gen/src/tests/proof.rs",
        lane: VERUS_TARGET,
        result_kind: ResultKind::Proof,
    },
    LaneFile {
        path: "crates/verus-run/src/lib.rs",
        lane: VERUS_TARGET,
        result_kind: ResultKind::Control,
    },
];

/// Explicit non-prover controls. These entries are checked to remain tests and stay free of
/// reachable prover launches. They cannot satisfy a prover-lane assignment.
struct Exclusion {
    path: &'static str,
    function: &'static str,
    reason: NonProverReason,
    ignored: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NonProverReason {
    Qsl1336HostReplay,
    ArtifactPlayback,
    HostControl,
}

const NON_PROVER_IGNORES: &[Exclusion] = &[
    Exclusion {
        path: "tests/it/frame_claim_gap.rs",
        function: "tc_035_a_held_frame_node_rejects_changed_grants",
        reason: NonProverReason::Qsl1336HostReplay,
        ignored: true,
    },
    Exclusion {
        path: "tests/it/frame_claim_gap.rs",
        function: "tc_035_a_changed_grant_changes_the_identity_in_the_request_and_the_envelope",
        reason: NonProverReason::Qsl1336HostReplay,
        ignored: true,
    },
    Exclusion {
        path: "tests/it/native_v2_helper_playback.rs",
        function: "native_v2_helper_mutant_playback_decodes_typed_original_witness",
        reason: NonProverReason::ArtifactPlayback,
        ignored: true,
    },
    Exclusion {
        path: "tests/it/size_ratchet.rs",
        function: "workspace_size_ratchets_hold",
        reason: NonProverReason::HostControl,
        ignored: true,
    },
];

#[derive(Clone, Debug, Eq, PartialEq)]
struct TestFunction {
    path: String,
    function: String,
    ignored: bool,
    markers: BTreeSet<String>,
}

#[derive(Default)]
struct FileFunctions {
    functions: Vec<TestFunction>,
    helpers: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    imports: BTreeMap<String, String>,
}

#[derive(Default)]
struct FunctionCollector {
    module_path: Vec<String>,
    functions: FileFunctions,
    collect_helpers: bool,
}

impl<'ast> Visit<'ast> for FunctionCollector {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        collect_use_tree(&item.tree, Vec::new(), &mut self.functions.imports);
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if let Some((_, items)) = &item.content {
            self.module_path.push(item.ident.to_string());
            for nested in items {
                self.visit_item(nested);
            }
            self.module_path.pop();
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        let name = item.sig.ident.to_string();
        let mut qualified = self.module_path.clone();
        qualified.push(name.clone());
        let key = qualified.join("::");
        let is_test = item.attrs.iter().any(|attr| attr.path().is_ident("test"));
        let ignored = item.attrs.iter().any(|attr| attr.path().is_ident("ignore"));

        let (_calls, markers) = if self.collect_helpers || is_test {
            let mut calls = BTreeSet::new();
            let mut markers = BTreeSet::new();
            let mut body_visitor = BodyCollector {
                calls: &mut calls,
                markers: &mut markers,
            };
            body_visitor.visit_block(&item.block);
            self.functions
                .helpers
                .insert(key.clone(), (calls.clone(), markers.clone()));
            (calls, markers)
        } else {
            (BTreeSet::new(), BTreeSet::new())
        };
        if is_test {
            self.functions.functions.push(TestFunction {
                path: key,
                function: name,
                ignored,
                markers,
            });
        }

        // Nested local functions are uncommon in these test modules, but visit them so their
        // launches cannot be hidden inside a closure-free local helper.
        visit::visit_item_fn(self, item);
    }
}

struct BodyCollector<'a> {
    calls: &'a mut BTreeSet<String>,
    markers: &'a mut BTreeSet<String>,
}

impl<'ast> Visit<'ast> for BodyCollector<'_> {
    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(ExprPath { path, .. }) = call.func.as_ref() {
            self.calls.insert(
                path.segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect::<Vec<_>>()
                    .join("::"),
            );
            if path_ends(path, &["KaniInstallation", "discover"]) {
                self.markers.insert("kani-installation".to_owned());
            }
            if path_ends(path, &["var_os"])
                && call
                    .args
                    .first()
                    .is_some_and(|argument| expression_is_string(argument, "CODEGEN_TEST_VERUS"))
            {
                self.markers.insert("verus-tool-selection".to_owned());
            }
            if path.segments.iter().any(|part| {
                matches!(
                    part.ident.to_string().as_str(),
                    "execute_kani_obligation"
                        | "execute_kani_obligation_library"
                        | "execute_kani_obligations"
                        | "execute_kani_scalar_native"
                        | "execute_kani_refinement"
                        | "execute_kani_concrete_playback"
                        | "execute_constrained_method"
                        | "run_under_real_kani"
                )
            }) {
                self.markers.insert("kani-execution".to_owned());
            }
            if path_ends(path, &["KaniInstallation", "discover"]) {
                self.markers.insert("kani-installation".to_owned());
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        let is_cargo = is_cargo_command(&call.receiver);
        let invokes_kani = match call.method.to_string().as_str() {
            "args" => call
                .args
                .iter()
                .any(|argument| array_contains_string(argument, "kani")),
            "arg" => call
                .args
                .iter()
                .any(|argument| expression_is_string(argument, "kani")),
            _ => false,
        };
        if is_cargo && invokes_kani {
            self.markers.insert("cargo-kani-invocation".to_owned());
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_path(&mut self, expression: &'ast ExprPath) {
        if expression.path.segments.iter().any(|segment| {
            matches!(
                segment.ident.to_string().as_str(),
                "CODEGEN_TEST_VERUS" | "VERUS_BIN"
            )
        }) {
            self.markers.insert("verus-tool-selection".to_owned());
        }
        visit::visit_expr_path(self, expression);
    }
}

fn is_cargo_command(expression: &Expr) -> bool {
    let Expr::Call(call) = expression else {
        return false;
    };
    let Expr::Path(function) = call.func.as_ref() else {
        return false;
    };
    path_ends(&function.path, &["Command", "new"])
        && call
            .args
            .first()
            .is_some_and(|argument| expression_is_string(argument, "cargo"))
}

fn expression_is_string(expression: &Expr, expected: &str) -> bool {
    matches!(expression, Expr::Lit(literal) if matches!(&literal.lit, Lit::Str(value) if value.value() == expected))
}

fn array_contains_string(expression: &Expr, expected: &str) -> bool {
    matches!(expression, Expr::Array(array) if array.elems.iter().any(|element| expression_is_string(element, expected)))
}

fn path_ends(path: &SynPath, expected: &[&str]) -> bool {
    path.segments.len() >= expected.len()
        && path
            .segments
            .iter()
            .skip(path.segments.len() - expected.len())
            .map(|segment| segment.ident.to_string())
            .eq(expected.iter().map(|part| (*part).to_owned()))
}

fn collect_use_tree(tree: &UseTree, prefix: Vec<String>, imports: &mut BTreeMap<String, String>) {
    match tree {
        UseTree::Path(path) => {
            let mut nested = prefix;
            nested.push(path.ident.to_string());
            collect_use_tree(&path.tree, nested, imports);
        }
        UseTree::Name(name) => {
            let mut nested = prefix;
            nested.push(name.ident.to_string());
            imports.insert(name.ident.to_string(), nested.join("::"));
        }
        UseTree::Rename(rename) => {
            let mut nested = prefix;
            nested.push(rename.ident.to_string());
            imports.insert(rename.rename.to_string(), nested.join("::"));
        }
        UseTree::Group(group) => {
            for nested in &group.items {
                collect_use_tree(nested, prefix.clone(), imports);
            }
        }
        UseTree::Glob(_) => {}
    }
}

fn actual_backends(
    function: &TestFunction,
    local_helpers: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    all_helpers: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    imports: &BTreeMap<String, String>,
) -> BTreeSet<&'static str> {
    let mut reached = BTreeSet::new();
    let mut pending = vec![function.path.clone()];
    while let Some(name) = pending.pop() {
        if !reached.insert(name.clone()) {
            continue;
        }
        if let Some((calls, _)) = local_helpers.get(&name).or_else(|| all_helpers.get(&name)) {
            for call in calls {
                if local_helpers.contains_key(call) || all_helpers.contains_key(call) {
                    pending.push(call.clone());
                } else if !call.contains("::") {
                    if let Some(candidate) = local_helpers
                        .keys()
                        .find(|key| key.ends_with(&format!("::{call}")))
                    {
                        pending.push(candidate.clone());
                    } else if let Some(import) = imports.get(call) {
                        let import = import
                            .split("::")
                            .filter(|part| *part != "crate" && *part != "super" && *part != "self")
                            .collect::<Vec<_>>()
                            .join("::");
                        if let Some(candidate) = all_helpers
                            .keys()
                            .find(|key| key.ends_with(&format!("::{import}")))
                        {
                            pending.push(candidate.clone());
                        }
                    }
                } else {
                    let import = call
                        .split("::")
                        .filter(|part| *part != "crate" && *part != "super" && *part != "self")
                        .collect::<Vec<_>>()
                        .join("::");
                    if let Some(candidate) = all_helpers
                        .keys()
                        .find(|key| key.ends_with(&format!("::{import}")))
                    {
                        pending.push(candidate.clone());
                    }
                }
            }
        }
    }

    let mut markers = BTreeSet::new();
    for function_name in reached {
        if let Some((_, function_markers)) = local_helpers
            .get(&function_name)
            .or_else(|| all_helpers.get(&function_name))
        {
            markers.extend(function_markers.iter().cloned());
        }
    }
    markers.extend(function.markers.iter().cloned());
    let mut backends = BTreeSet::new();
    if (markers.contains("kani-installation") && markers.contains("kani-execution"))
        || markers.contains("cargo-kani-invocation")
    {
        backends.insert("kani");
    }
    if markers.contains("verus-tool-selection") || function.function.starts_with("real_verus_") {
        backends.insert("verus");
    }
    backends
}

#[derive(Clone)]
struct TargetRoot {
    name: String,
    path: PathBuf,
}

fn cargo_packages(root: &Path, directory: &Path, packages: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| {
                name == "target" || name == ".git" || name.to_string_lossy().starts_with('.')
            }) {
                continue;
            }
            cargo_packages(root, &path, packages);
        } else if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            packages.push(
                path.parent()
                    .unwrap()
                    .strip_prefix(root)
                    .unwrap()
                    .to_owned(),
            );
        }
    }
}

fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some(value) = line.strip_prefix("name = ") {
                return Some(value.trim_matches('"').to_owned());
            }
        }
    }
    None
}

fn declared_targets(manifest: &str, table: &str) -> Vec<(String, String)> {
    let mut targets = Vec::new();
    let mut active = false;
    let mut name = None;
    let mut path = None;
    let flush = |targets: &mut Vec<(String, String)>,
                 name: &mut Option<String>,
                 path: &mut Option<String>| {
        if let (Some(name), Some(path)) = (name.take(), path.take()) {
            targets.push((name, path));
        }
    };
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            flush(&mut targets, &mut name, &mut path);
            active = line == format!("[[{table}]]");
        } else if active {
            if let Some(value) = line.strip_prefix("name = ") {
                name = Some(value.trim_matches('"').to_owned());
            } else if let Some(value) = line.strip_prefix("path = ") {
                path = Some(value.trim_matches('"').to_owned());
            }
        }
    }
    flush(&mut targets, &mut name, &mut path);
    targets
}

fn target_roots(root: &Path) -> Vec<TargetRoot> {
    let mut packages = vec![PathBuf::new()];
    cargo_packages(root, root, &mut packages);
    packages.sort();
    packages.dedup();

    let mut roots = Vec::new();
    for package in packages {
        let package_root = root.join(&package);
        let manifest = fs::read_to_string(package_root.join("Cargo.toml"))
            .expect("read workspace package manifest");
        let Some(name) = package_name(&manifest) else {
            continue;
        };
        for table in ["bin", "test"] {
            for (target_name, relative) in declared_targets(&manifest, table) {
                let path = package_root.join(relative);
                if path.is_file() {
                    roots.push(TargetRoot {
                        name: format!("{name}:{table}:{target_name}"),
                        path,
                    });
                }
            }
        }
        for (target_name, relative) in [("lib", "src/lib.rs"), ("bin", "src/main.rs")] {
            let path = package_root.join(relative);
            if path.is_file() {
                roots.push(TargetRoot {
                    name: format!("{name}:{target_name}"),
                    path,
                });
            }
        }
        let bin_directory = package_root.join("src/bin");
        add_rust_files(&bin_directory, &mut |path| {
            roots.push(TargetRoot {
                name: format!("{name}:bin:{}", path.file_stem().unwrap().to_string_lossy()),
                path: path.to_owned(),
            });
        });
        let test_directory = package_root.join("tests");
        let Ok(test_entries) = fs::read_dir(&test_directory) else {
            continue;
        };
        for entry in test_entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|extension| extension == "rs") {
                roots.push(TargetRoot {
                    name: format!(
                        "{name}:test:{}",
                        path.file_stem().unwrap().to_string_lossy()
                    ),
                    path,
                });
            } else if path.is_dir() {
                let main = path.join("main.rs");
                if main.is_file() {
                    roots.push(TargetRoot {
                        name: format!(
                            "{name}:test:{}",
                            path.file_name().unwrap().to_string_lossy()
                        ),
                        path: main,
                    });
                }
            }
        }
    }
    roots
}

fn add_rust_files(directory: &Path, add: &mut impl FnMut(&Path)) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|extension| extension == "rs") {
            add(&path);
        }
    }
}

struct SourceUnit {
    target: String,
    path: String,
    functions: FileFunctions,
}

fn collect_target_sources(
    root: &Path,
    target: &TargetRoot,
    parsed_cache: &mut BTreeMap<PathBuf, syn::File>,
) -> Vec<SourceUnit> {
    let mut sources = Vec::new();
    let mut seen = BTreeSet::new();
    collect_file(
        root,
        &target.name,
        &target.path,
        target.path.parent().expect("target root parent").to_owned(),
        format!("target::{}", target.name),
        &mut seen,
        &mut sources,
        parsed_cache,
    );
    sources
}

fn collect_file(
    root: &Path,
    target: &str,
    path: &Path,
    module_dir: PathBuf,
    module_path: String,
    seen: &mut BTreeSet<PathBuf>,
    sources: &mut Vec<SourceUnit>,
    parsed_cache: &mut BTreeMap<PathBuf, syn::File>,
) {
    let Ok(path) = path.canonicalize() else {
        return;
    };
    if !seen.insert(path.clone()) || !path.starts_with(root) {
        return;
    }
    let relative = path
        .strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{relative}: {error}"));
    let parsed = if let Some(parsed) = parsed_cache.get(&path) {
        parsed.clone()
    } else {
        let parsed = syn::parse_file(&text).unwrap_or_else(|error| panic!("{relative}: {error}"));
        parsed_cache.insert(path.clone(), parsed.clone());
        parsed
    };
    sources.push(SourceUnit {
        target: target.to_owned(),
        path: relative.clone(),
        functions: test_functions(
            &parsed,
            &module_path,
            relative.contains("/tests/") || relative.contains("/test/") || text.contains("#[test]"),
        ),
    });
    collect_modules(
        root,
        target,
        &parsed.items,
        path.parent().expect("Rust source parent"),
        &module_dir,
        &module_path,
        seen,
        sources,
        parsed_cache,
    );
}

fn collect_modules(
    root: &Path,
    target: &str,
    items: &[Item],
    source_dir: &Path,
    module_dir: &Path,
    module_path: &str,
    seen: &mut BTreeSet<PathBuf>,
    sources: &mut Vec<SourceUnit>,
    parsed_cache: &mut BTreeMap<PathBuf, syn::File>,
) {
    for item in items {
        let Item::Mod(module) = item else { continue };
        if let Some((_, nested)) = &module.content {
            collect_modules(
                root,
                target,
                nested,
                source_dir,
                &module_dir.join(module.ident.to_string()),
                &format!("{module_path}::{}", module.ident),
                seen,
                sources,
                parsed_cache,
            );
            continue;
        }
        let explicit = module.attrs.iter().find_map(|attribute| {
            if !attribute.path().is_ident("path") {
                return None;
            }
            let Meta::NameValue(value) = &attribute.meta else {
                return None;
            };
            let Expr::Lit(literal) = &value.value else {
                return None;
            };
            let Lit::Str(path) = &literal.lit else {
                return None;
            };
            Some(source_dir.join(path.value()))
        });
        let source = explicit.unwrap_or_else(|| {
            let flat = module_dir.join(format!("{}.rs", module.ident));
            if flat.is_file() {
                flat
            } else {
                module_dir.join(module.ident.to_string()).join("mod.rs")
            }
        });
        let child_dir = if source.file_name().is_some_and(|name| name == "mod.rs") {
            source.parent().unwrap().to_owned()
        } else {
            source.parent().unwrap().join(source.file_stem().unwrap())
        };
        collect_file(
            root,
            target,
            &source,
            child_dir,
            format!("{module_path}::{}", module.ident),
            seen,
            sources,
            parsed_cache,
        );
    }
}

fn lane_for(
    target: &str,
    path: &str,
    function: &str,
    qualified_function: &str,
) -> Option<(&'static str, ResultKind)> {
    if path == "tests/it/kani_obligations.rs"
        && function == "ir1530_probe_general_route_two_bit_add"
    {
        return Some((MEASUREMENT_TARGET, ResultKind::ExpectedTimeout));
    }
    if path == "tests/it/integer_division_harness.rs" && function.contains("times_out") {
        return Some((MEASUREMENT_TARGET, ResultKind::ExpectedTimeout));
    }
    // The generated plain-i128 forms run one at a time on a measurement host (FR-057).
    if path == "tests/it/integer_division_harness.rs"
        && (function.starts_with("generated_i128_div")
            || function.starts_with("generated_variable8_emitted_crate"))
    {
        return Some((MEASUREMENT_TARGET, ResultKind::Measurement));
    }
    if path.starts_with("tests/it/")
        && (function.starts_with("ir1526_probe_")
            || function.starts_with("ir1530_probe_")
            || path == "tests/it/kani_probes.rs")
    {
        return Some((MEASUREMENT_TARGET, ResultKind::Measurement));
    }
    if path == "tests/it/integer_division_harness.rs" {
        return Some((CURRENT_KANI_TARGET, ResultKind::Control));
    }
    if path == "tests/it/constrained_method.rs" {
        return Some((BOUNDED_KANI_TARGET, ResultKind::Control));
    }
    if path == "tests/it/composite_shadow_kani.rs" {
        return Some((CURRENT_KANI_TARGET, ResultKind::Control));
    }
    if path == "crates/verus-run/src/lib.rs" && function == "real_verus_run_times_out" {
        return Some((VERUS_TARGET, ResultKind::ExpectedTimeout));
    }
    if target.ends_with(":test:it")
        && path.starts_with("tests/it/")
        && CURRENT_KANI_FILTERS.iter().any(|filter| {
            path.contains(filter)
                || function.contains(filter)
                || qualified_function.contains(filter)
        })
    {
        return Some((CURRENT_KANI_TARGET, ResultKind::Proof));
    }
    LANE_FILES
        .iter()
        .find(|assignment| assignment.path == path)
        .map(|assignment| (assignment.lane, assignment.result_kind))
}

fn test_functions(parsed: &syn::File, module_path: &str, collect_helpers: bool) -> FileFunctions {
    let mut collector = FunctionCollector {
        collect_helpers,
        ..FunctionCollector::default()
    };
    collector
        .module_path
        .extend(module_path.split("::").map(str::to_owned));
    for item in &parsed.items {
        collector.visit_item(item);
    }
    collector.functions
}

#[trace("NFR-006-AC-11", "NFR-006-AC-18", "TC-045")]
#[test]
fn every_discovered_real_prover_test_has_one_named_lane_and_explicit_result_kind() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let roots = target_roots(root);
    assert!(
        roots.iter().any(|target| target.name.ends_with(":test:it")),
        "the merged integration target is part of this audit"
    );
    assert!(
        roots
            .iter()
            .any(|target| target.name == "filament-contract-codegen:lib"),
        "the Codegen library test target is part of this audit"
    );

    let makefile = fs::read_to_string(root.join("Makefile")).expect("read current Kani lane");
    let configured_filters = makefile
        .lines()
        .find_map(|line| line.strip_prefix("KANI_FILTERS := "))
        .expect("Makefile declares the current Kani filters")
        .split_whitespace()
        .collect::<Vec<_>>();
    assert_eq!(
        configured_filters, CURRENT_KANI_FILTERS,
        "the source inventory's current-lane selector must match Makefile"
    );
    let configured_lane_filters = |prefix: &str| {
        makefile
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap_or_else(|| panic!("Makefile declares {prefix}"))
            .split_whitespace()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        configured_lane_filters("KANI_PRIVATE_LIB_FILTERS := "),
        PRIVATE_KANI_LIB_FILTERS,
        "the private-library selector must match its lane manifest"
    );
    assert_eq!(
        configured_lane_filters("KANI_PRIVATE_ROUTED_FILTERS := "),
        PRIVATE_KANI_ROUTED_FILTERS,
        "the routed crate's private Kani selector must match its lane manifest"
    );
    assert_eq!(
        configured_lane_filters("KANI_BOUNDED_FILTERS := "),
        BOUNDED_KANI_FILTERS,
        "the bounded-control selector must match its lane manifest"
    );
    assert_eq!(
        configured_lane_filters("KANI_MEASUREMENT_FILTERS := "),
        MEASUREMENT_FILTERS,
        "measurement and expected-timeout controls must have a named lane"
    );
    for target in [
        "kani-private:",
        "kani-bounded-controls:",
        "kani-measurements:",
        "verus:",
    ] {
        assert!(
            makefile.lines().any(|line| line.trim() == target),
            "missing named prover lane target {target}"
        );
    }
    assert!(
        makefile
            .lines()
            .any(|line| line.starts_with("KANI_PRIVATE_TEST := ") && line.contains("--lib")),
        "private Kani tests are mounted in the library target"
    );
    assert!(
        makefile.lines().any(|line| {
            line.starts_with("KANI_PRIVATE_ROUTED_TEST := ")
                && line.contains("-p filament-codegen-routed --lib")
        }),
        "routed private Kani tests are run from their owning package"
    );
    assert!(
        makefile.contains("ifeq ($(shell uname -s),Linux)\nKANI_PRIVATE_ROUTED_LANE := flock"),
        "routed private tests are selected only on their Linux cfg platform"
    );
    assert!(
        makefile.lines().any(|line| {
            line.starts_with("KANI_BOUNDED_TEST := ") && line.contains("--test it")
        }),
        "the bounded Kani control is selected from its integration-test target"
    );
    assert!(
        makefile.contains("filament-codegen-verus-gen --lib real_verus_")
            && makefile.contains("filament-codegen-verus-run --lib real_verus_"),
        "the Verus lane selects both the generator and runner test targets"
    );

    let mut parsed_cache = BTreeMap::new();
    let parsed_files = roots
        .iter()
        .flat_map(|target| collect_target_sources(root, target, &mut parsed_cache))
        .collect::<Vec<_>>();

    let mut all_helpers = BTreeMap::new();
    for source in &parsed_files {
        all_helpers.extend(source.functions.helpers.clone());
    }

    let mut discovered = Vec::new();
    let mut functions_by_path = BTreeMap::new();
    for source in parsed_files {
        for function in &source.functions.functions {
            let backends = actual_backends(
                function,
                &source.functions.helpers,
                &all_helpers,
                &source.functions.imports,
            );
            if !backends.is_empty() {
                discovered.push((
                    source.target.clone(),
                    source.path.clone(),
                    function.function.clone(),
                    function.path.clone(),
                    backends.clone(),
                ));
            }
            functions_by_path.insert(
                (source.path.clone(), function.function.clone()),
                (source.target.clone(), function.clone(), backends),
            );
        }
    }

    let mut unassigned = Vec::new();
    for (target, path, function, qualified_function, backends) in &discovered {
        let Some((lane, result_kind)) = lane_for(target, path, function, qualified_function) else {
            unassigned.push(format!(
                "{target}:{path}::{function} ({})",
                backends.iter().copied().collect::<Vec<_>>().join(",")
            ));
            continue;
        };
        assert!(
            functions_by_path[&(path.clone(), function.clone())].1.ignored,
            "{target}:{path}::{qualified_function} ({backends:?}) is assigned to lane {lane}, but is not #[ignore] and the lane runs only ignored tests"
        );
        assert!(
            !lane.trim().is_empty(),
            "{path}::{function}: named lane is empty"
        );
        let _assigned_result_kind = result_kind;
        assert_eq!(
            backends.len(),
            1,
            "{path}::{function}: ambiguous prover backend {backends:?}"
        );
        let selector = match lane {
            CURRENT_KANI_TARGET => CURRENT_KANI_FILTERS,
            PRIVATE_KANI_TARGET if target.starts_with("filament-codegen-routed:") => {
                PRIVATE_KANI_ROUTED_FILTERS
            }
            PRIVATE_KANI_TARGET => PRIVATE_KANI_LIB_FILTERS,
            BOUNDED_KANI_TARGET => BOUNDED_KANI_FILTERS,
            MEASUREMENT_TARGET => MEASUREMENT_FILTERS,
            VERUS_TARGET => &["real_verus_"],
            _ => panic!("unknown named lane {lane} for {path}::{function}"),
        };
        assert!(
            selector.iter().any(|filter| {
                function.contains(filter) || qualified_function.contains(filter)
            }),
            "{target}:{path}::{function} belongs to {lane} but its lane command selects no matching test"
        );
    }

    for assignment in LANE_FILES {
        assert!(
            discovered
                .iter()
                .any(|(_, path, _, _, _)| path == assignment.path),
            "stale lane manifest entry for {} ({}); discovered: {:?}",
            assignment.path,
            assignment.lane,
            discovered
                .iter()
                .map(|(_, path, function, _, backend)| (path, function, backend))
                .collect::<Vec<_>>()
        );
    }

    for exclusion in NON_PROVER_IGNORES {
        let (_, function, backends) = functions_by_path
            .get(&(exclusion.path.to_owned(), exclusion.function.to_owned()))
            .unwrap_or_else(|| {
                panic!(
                    "stale non-prover exclusion: {}::{}",
                    exclusion.path, exclusion.function
                )
            });
        assert_eq!(
            function.ignored, exclusion.ignored,
            "{}::{} ignore state",
            exclusion.path, exclusion.function
        );
        assert!(
            backends.is_empty(),
            "{}::{} classified as non-prover {:?} unexpectedly launches a prover",
            exclusion.path,
            exclusion.function,
            exclusion.reason
        );
    }

    assert!(
        unassigned.is_empty(),
        "real Kani/Verus tests without a named lane:\n{}",
        unassigned.join("\n")
    );
}
