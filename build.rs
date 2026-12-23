//! Derives the dependency sources the generated manifests name from this crate's own
//! `Cargo.toml` (QSL-2939), so no revision is spelled outside Cargo. Writes
//! `$OUT_DIR/dependency_sources.rs`, included by `src/core/profile.rs`.

use std::{env, fs, path::PathBuf};

/// Each emitted constant and the `[dependencies]` entry whose source it spells.
const SOURCES: [(&str, &str); 16] = [
    ("CANONICAL_DEPENDENCY_SOURCE", "filament-canonical"),
    ("RUNTIME_DEPENDENCY_SOURCE", "filament-contract-runtime"),
    ("EXACT_DEPENDENCY_SOURCE", "filament-exact"),
    (
        "SEMANTIC_VALUE_DEPENDENCY_SOURCE",
        "filament-semantic-value",
    ),
    ("MODEL_DEPENDENCY_SOURCE", "filament-contract-model"),
    ("EVAL_DEPENDENCY_SOURCE", "filament-eval"),
    ("TRACE_DEPENDENCY_SOURCE", "ix-trace-rs"),
    ("FSL_MODEL_INTAKE_DEPENDENCY_SOURCE", "fsl-model-intake"),
    ("FSL_REPLAY_DEPENDENCY_SOURCE", "fsl-replay"),
    ("FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE", "fsl-replay-engine"),
    ("FSL_REPLAY_BASE_DEPENDENCY_SOURCE", "fsl-replay-base"),
    ("FSL_REPLAY_SPINE_DEPENDENCY_SOURCE", "fsl-replay-spine"),
    ("FSL_FOUNDATION_DEPENDENCY_SOURCE", "fsl-foundation"),
    ("FSL_SEMANTICS_DEPENDENCY_SOURCE", "fsl-semantics"),
    (
        "FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE",
        "fsl-semantics-model",
    ),
    ("FSL_PACKAGE_DEPENDENCY_SOURCE", "fsl-package"),
];

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let manifest_path = root
        .ancestors()
        .map(|ancestor| ancestor.join("Cargo.toml"))
        .find(|candidate| {
            fs::read_to_string(candidate)
                .ok()
                .is_some_and(|text| text.contains("name = \"filament-contract-codegen\""))
        })
        .expect("workspace root Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    let text = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", manifest_path.display()));
    let manifest: toml::Table = text.parse().expect("Cargo.toml is valid TOML");
    let dependencies = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .expect("Cargo.toml has [dependencies]");
    let mut generated = String::new();
    for (constant, name) in SOURCES {
        // Generated crates live outside this workspace, so resolve inherited
        // sources before writing their standalone manifests.
        let inherited = dependencies
            .get(name)
            .and_then(|entry| entry.get("workspace"))
            .and_then(toml::Value::as_bool)
            == Some(true);
        let sources = if inherited {
            manifest["workspace"]["dependencies"]
                .as_table()
                .expect("workspace dependencies")
        } else {
            dependencies
        };
        let source = source_of(sources, name);
        generated.push_str(&format!(
            "/// The `{name}` source of this crate's `Cargo.toml`, read by `build.rs`.\npub const {constant}: &str = {source:?};\n"
        ));
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("dependency_sources.rs");
    fs::write(&out, generated)
        .unwrap_or_else(|error| panic!("could not write {}: {error}", out.display()));
}

/// The source of one Git dependency, including its revision, tag or integration branch.
fn source_of(dependencies: &toml::Table, name: &str) -> String {
    let table = dependencies
        .get(name)
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("Cargo.toml [dependencies] has no table for {name}"));
    let field = |key: &str| table.get(key).and_then(toml::Value::as_str);
    let git = field("git").unwrap_or_else(|| panic!("{name} is not a git dependency"));
    match (field("rev"), field("tag"), field("branch")) {
        (Some(rev), None, None) => format!("git = \"{git}\", rev = \"{rev}\""),
        (None, Some(tag), None) => format!("git = \"{git}\", tag = \"{tag}\""),
        (None, None, Some(branch)) => format!("git = \"{git}\", branch = \"{branch}\""),
        _ => panic!("{name} must name exactly one of rev, tag or branch"),
    }
}
