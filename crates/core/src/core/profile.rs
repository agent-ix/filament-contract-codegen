//! The version profile: spellings this build emits (AD-004 `core/profile`, L-11).
//!
//! The emitted oracle crate's `Cargo.toml` is written here once and called by the three oracle
//! emitters. Every first-party dependency it names uses the source this crate's own `Cargo.toml`
//! uses: a Git URL with a release tag or commit revision. `build.rs` reads those sources from
//! `Cargo.toml` at build time (QSL-2939), so no revision is spelled outside Cargo. A scratch crate
//! seeded with this crate's `Cargo.lock` resolves each first-party crate once and at the locked
//! commit, with no branch resolved at generation or test time.

use ix_trace_rs::implements;

// The dependency-source constants below are the `git` and `rev` (or `tag`) keys of
// each dependency table.
// Public so a scratch crate that compiles generated code names each crate the same way and cannot
// drift from the emitter.
include!(concat!(env!("OUT_DIR"), "/dependency_sources.rs"));

/// This workspace's locked dependency graph, used to seed generated proof crates that emit
/// `filament-exact` references. A Cargo lock entry stores the resolved commit, so generated crates
/// can resolve Exact's tag-based transitive dependencies offline without consulting tag refs.
pub const CODEGEN_CARGO_LOCK: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"));

/// A package or source needed to seed Exact's dependency graph is absent or ambiguous.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExactLockSeedError {
    /// Package Cargo needs in the generated lockfile.
    pub package: String,
    /// Source expected from Codegen's lock, when known.
    pub source: String,
}

impl std::fmt::Display for ExactLockSeedError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "missing or ambiguous lock entry for {} from {}",
            self.package, self.source
        )
    }
}

impl std::error::Error for ExactLockSeedError {}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LockedPackage {
    name: String,
    version: String,
    source: Option<String>,
    dependencies: Vec<String>,
    raw: String,
}

impl LockedPackage {
    fn identity(&self) -> (&str, &str, Option<&str>) {
        (&self.name, &self.version, self.source.as_deref())
    }
}

fn locked_packages(lock: &str) -> Result<Vec<LockedPackage>, ExactLockSeedError> {
    lock.split("[[package]]")
        .skip(1)
        .map(|raw| {
            let parsed = format!("[[package]]\n{raw}")
                .parse::<toml::Value>()
                .map_err(|_| ExactLockSeedError {
                    package: "Cargo.lock package entry".into(),
                    source: "Codegen Cargo.lock".into(),
                })?;
            let package = parsed
                .get("package")
                .and_then(toml::Value::as_array)
                .and_then(|items| items.first())
                .and_then(toml::Value::as_table)
                .ok_or_else(|| ExactLockSeedError {
                    package: "Cargo.lock package entry".into(),
                    source: "Codegen Cargo.lock".into(),
                })?;
            let field = |name: &str| {
                package
                    .get(name)
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned)
            };
            let name = field("name").ok_or_else(|| ExactLockSeedError {
                package: "name".into(),
                source: "Codegen Cargo.lock".into(),
            })?;
            let version = field("version").ok_or_else(|| ExactLockSeedError {
                package: name.clone(),
                source: "version in Codegen Cargo.lock".into(),
            })?;
            let dependencies = package
                .get("dependencies")
                .and_then(toml::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            Ok(LockedPackage {
                name,
                version,
                source: field("source"),
                dependencies,
                raw: raw.trim().to_owned(),
            })
        })
        .collect()
}

fn dependency_selector(dependency: &str) -> (&str, Option<&str>, Option<&str>) {
    let (package, source) = dependency
        .rsplit_once(" (")
        .and_then(|(package, source)| {
            source
                .strip_suffix(')')
                .map(|source| (package, Some(source)))
        })
        .unwrap_or((dependency, None));
    let mut fields = package.split_whitespace();
    let name = fields.next().unwrap_or(package);
    let version = fields.next();
    (name, version, source)
}

fn include_dependency_closure(
    packages: &[LockedPackage],
    roots: impl IntoIterator<Item = usize>,
    required: &mut std::collections::BTreeSet<usize>,
) -> Result<(), ExactLockSeedError> {
    let mut pending = roots.into_iter().collect::<Vec<_>>();
    while let Some(index) = pending.pop() {
        if !required.insert(index) {
            continue;
        }
        let parent = &packages[index];
        for dependency in &parent.dependencies {
            let (name, version, dependency_source) = dependency_selector(dependency);
            let mut matches = packages.iter().enumerate().filter(|(_, package)| {
                package.name == name
                    && version.is_none_or(|version| package.version == version)
                    && dependency_source
                        .is_none_or(|source| package.source.as_deref() == Some(source))
            });
            let found = matches.next().map(|(index, _)| index);
            if found.is_none() || matches.next().is_some() {
                return Err(ExactLockSeedError {
                    package: name.into(),
                    source: dependency_source
                        .unwrap_or_else(|| parent.source.as_deref().unwrap_or("Codegen Cargo.lock"))
                        .into(),
                });
            }
            pending.push(found.expect("checked above"));
        }
    }
    Ok(())
}

fn filter_exact_optional_dependencies(
    package: &mut LockedPackage,
    features: &std::collections::BTreeSet<String>,
) {
    let active = if features.contains("json-object") {
        std::collections::BTreeSet::from([
            "serde".to_owned(),
            "serde_json".to_owned(),
            "ryu-js".to_owned(),
        ])
    } else if features.contains("json") {
        std::collections::BTreeSet::from(["serde_json".to_owned()])
    } else {
        std::collections::BTreeSet::new()
    };
    let optional = ["serde", "serde_json", "ryu-js"];
    let retained = package
        .dependencies
        .iter()
        .filter(|dependency| {
            !optional.contains(&dependency.as_str()) || active.contains(*dependency)
        })
        .cloned()
        .collect::<Vec<_>>();
    set_locked_dependencies(package, retained);
}

fn remove_package_dependency(package: &mut LockedPackage, dependency: &str) {
    let retained = package
        .dependencies
        .iter()
        .filter(|item| item.as_str() != dependency)
        .cloned()
        .collect();
    set_locked_dependencies(package, retained);
}

fn set_locked_dependencies(package: &mut LockedPackage, retained: Vec<String>) {
    if retained == package.dependencies {
        return;
    }
    let start = package
        .raw
        .find("dependencies = [")
        .expect("Exact has dependencies");
    let end = package.raw[start..]
        .find(']')
        .map(|offset| start + offset + 1)
        .expect("Exact dependencies close");
    let dependency_lines = retained
        .iter()
        .map(|dependency| format!(" \"{dependency}\","))
        .collect::<Vec<_>>()
        .join("\n");
    package.raw.replace_range(
        start..end,
        &format!("dependencies = [\n{dependency_lines}\n]"),
    );
    package.dependencies = retained;
}

/// Add Codegen's locked Exact dependency graph to a generated crate lockfile.
/// Existing package entries are retained, and matching entries are not duplicated.
/// `local_source_package` identifies the one caller-owned path dependency whose lock is supplied
/// with the user's source rather than Codegen's package graph.
#[implements("FR-017-AC-48")]
pub fn seed_exact_lockfile(
    existing: Option<&str>,
    manifest: &str,
    local_source_package: Option<&str>,
) -> Result<String, ExactLockSeedError> {
    let expected_source = "https://github.com/agent-ix/filament-exact";
    let mut packages = locked_packages(CODEGEN_CARGO_LOCK)?;
    let exact = packages
        .iter()
        .position(|package| {
            package.name == "filament-exact"
                && package
                    .source
                    .as_deref()
                    .is_some_and(|source| source.starts_with(&format!("git+{expected_source}")))
        })
        .ok_or_else(|| ExactLockSeedError {
            package: "filament-exact".into(),
            source: expected_source.into(),
        })?;
    let manifest = manifest
        .parse::<toml::Value>()
        .map_err(|_| ExactLockSeedError {
            package: "generated package manifest".into(),
            source: "generated Exact crate".into(),
        })?;
    let package = manifest
        .get("package")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| ExactLockSeedError {
            package: "generated package manifest".into(),
            source: "generated Exact crate".into(),
        })?;
    let package_name = package
        .get("name")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| ExactLockSeedError {
            package: "generated package name".into(),
            source: "generated Exact crate manifest".into(),
        })?;
    let package_version = package
        .get("version")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| ExactLockSeedError {
            package: package_name.into(),
            source: "version in generated Exact crate manifest".into(),
        })?;
    let dependencies = ["dependencies", "build-dependencies", "dev-dependencies"]
        .into_iter()
        .filter_map(|section| manifest.get(section).and_then(toml::Value::as_table))
        .flat_map(|table| table.iter())
        .map(|(name, value)| {
            let package_name = value
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(name)
                .to_owned();
            let is_local_source = value.get("path").and_then(toml::Value::as_str).is_some();
            (package_name, is_local_source)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let exact_features = ["dependencies", "build-dependencies", "dev-dependencies"]
        .into_iter()
        .filter_map(|section| manifest.get(section).and_then(toml::Value::as_table))
        .filter_map(|table| table.get("filament-exact").and_then(toml::Value::as_table))
        .filter_map(|dependency| dependency.get("features").and_then(toml::Value::as_array))
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>();
    filter_exact_optional_dependencies(&mut packages[exact], &exact_features);
    let canonical_features = ["dependencies", "build-dependencies", "dev-dependencies"]
        .into_iter()
        .filter_map(|section| manifest.get(section).and_then(toml::Value::as_table))
        .filter_map(|table| {
            table
                .get("filament-canonical")
                .and_then(toml::Value::as_table)
        })
        .filter_map(|dependency| dependency.get("features").and_then(toml::Value::as_array))
        .flatten()
        .filter_map(toml::Value::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    if !canonical_features.contains("serde_json") {
        if let Some(canonical) = packages.iter_mut().find(|package| {
            package.name == "filament-canonical"
                && package.source.as_deref().is_some_and(|source| {
                    source.starts_with("git+https://github.com/agent-ix/filament-canonical")
                })
        }) {
            remove_package_dependency(canonical, "serde_json");
        }
    }
    if let Some(runtime) = packages.iter_mut().find(|package| {
        package.name == "filament-contract-runtime"
            && package.source.as_deref().is_some_and(|source| {
                source.starts_with("git+https://github.com/agent-ix/filament-contract-runtime")
            })
    }) {
        remove_package_dependency(runtime, "proptest");
    }
    let mut required = std::collections::BTreeSet::new();
    include_dependency_closure(&packages, [exact], &mut required)?;

    let mut roots = Vec::new();
    for (dependency, is_local_source) in &dependencies {
        if *is_local_source && local_source_package == Some(dependency.as_str()) {
            continue;
        }
        let mut matches = packages
            .iter()
            .enumerate()
            .filter(|(_, package)| package.name == dependency.as_str());
        let Some((index, _)) = matches.next() else {
            return Err(ExactLockSeedError {
                package: dependency.clone(),
                source: "missing from Codegen Cargo.lock".into(),
            });
        };
        if matches.next().is_some() {
            return Err(ExactLockSeedError {
                package: dependency.clone(),
                source: "ambiguous source in Codegen Cargo.lock".into(),
            });
        }
        roots.push(index);
    }
    include_dependency_closure(&packages, roots, &mut required)?;
    let seeded = required
        .iter()
        .map(|index| &packages[*index])
        .collect::<Vec<_>>();
    let root_dependencies = dependencies
        .iter()
        .map(|(dependency, _)| dependency.clone())
        .collect::<Vec<_>>();
    let root_entry = format!(
        "name = \"{package_name}\"\nversion = \"{package_version}\"\ndependencies = [\n{}\n]",
        root_dependencies
            .iter()
            .map(|dependency| format!(" \"{dependency}\","))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let lock_header = existing
        .unwrap_or("version = 4\n")
        .split("[[package]]")
        .next()
        .unwrap_or_default();
    let mut merged = existing
        .map(locked_packages)
        .transpose()?
        .unwrap_or_default();
    for package in seeded {
        if let Some(existing) = merged
            .iter_mut()
            .find(|existing| existing.identity() == package.identity())
        {
            *existing = package.clone();
        } else {
            merged.push(package.clone());
        }
    }
    if !merged.iter().any(|package| {
        package.name == package_name
            && package.version == package_version
            && package.source.is_none()
    }) {
        merged.push(LockedPackage {
            name: package_name.into(),
            version: package_version.into(),
            source: None,
            dependencies: root_dependencies,
            raw: root_entry,
        });
    }
    merged.sort_by(|left, right| left.identity().cmp(&right.identity()));
    let mut output = lock_header.to_owned();
    if !merged.is_empty() {
        if !output.ends_with('\n') {
            output.push('\n');
        }
        if !output.ends_with("\n\n") {
            output.push('\n');
        }
        for package in merged {
            output.push_str("[[package]]\n");
            output.push_str(&package.raw);
            output.push_str("\n\n");
        }
    }
    Ok(output)
}

/// The `[package.metadata.kani]` table every generated oracle crate's manifest carries. CBMC
/// tracks heap objects field by field only up to 64 bytes by default; RT's `Value` and `ValueType`
/// are larger, and a non-field-sensitive read of them cannot be constant-folded, so the crate raises
/// the limit the way RT's own `Cargo.toml` does.
const ORACLE_KANI_METADATA: &str = "[package.metadata.kani]\nunstable = { unstable-options = true }\nflags = { cbmc-args = [\"--max-field-sensitivity-array-size\", \"1024\"] }\n\n";

/// The `Cargo.toml` of a generated oracle crate named `crate_name`: a library over the runtime's
/// `exact` feature, exact kernel and declaration-checking leaf; forbids unsafe code and carries Kani metadata.
pub fn oracle_crate_manifest(crate_name: &str) -> String {
    format!(
        "[package]\nname = \"{crate_name}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\npath = \"src/lib.rs\"\n\n[dependencies]\nfilament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE}, features = [\"exact\"] }}\nfilament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}\nfilament-semantic-value = {{ {SEMANTIC_VALUE_DEPENDENCY_SOURCE} }}\n\n[lints.rust]\nunsafe_code = \"forbid\"\n\n{ORACLE_KANI_METADATA}[workspace]\n"
    )
}

/// The concrete function oracle's checked-closure facade and direct leaf dependencies.
#[implements("FR-021-AC-32")]
pub fn function_oracle_crate_manifest(crate_name: &str, codegen_source: &str) -> String {
    format!(
        concat!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\npath = \"src/lib.rs\"\n\n[dependencies]\n",
            "filament-contract-codegen = {{ {CODEGEN_DEPENDENCY_SOURCE} }}\n",
            "filament-canonical = {{ {CANONICAL_DEPENDENCY_SOURCE} }}\n",
            "filament-contract-model = {{ {MODEL_DEPENDENCY_SOURCE} }}\nfsl-replay = {{ {FSL_REPLAY_DEPENDENCY_SOURCE} }}\n",
            "fsl-package = {{ {FSL_PACKAGE_DEPENDENCY_SOURCE} }}\nfilament-eval = {{ {EVAL_DEPENDENCY_SOURCE} }}\n",
            "filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}\nfilament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE} }}\nfsl-replay-engine = {{ {FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE} }}\n",
            "filament-semantic-value = {{ {SEMANTIC_VALUE_DEPENDENCY_SOURCE} }}\n",
            "fsl-foundation = {{ {FSL_FOUNDATION_DEPENDENCY_SOURCE} }}\nfsl-model-intake = {{ {FSL_MODEL_INTAKE_DEPENDENCY_SOURCE} }}\n",
            "fsl-replay-base = {{ {FSL_REPLAY_BASE_DEPENDENCY_SOURCE} }}\nfsl-replay-spine = {{ {FSL_REPLAY_SPINE_DEPENDENCY_SOURCE} }}\n",
            "fsl-semantics = {{ {FSL_SEMANTICS_DEPENDENCY_SOURCE} }}\nfsl-semantics-model = {{ {FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE} }}\n",
            "ix-trace-rs = {{ {TRACE_DEPENDENCY_SOURCE} }}\nthiserror = \"2\"\n\n[lints.rust]\nunsafe_code = \"forbid\"\n\n",
            "{ORACLE_KANI_METADATA}[workspace]\n"
        ),
        crate_name = crate_name,
        CODEGEN_DEPENDENCY_SOURCE = codegen_source,
        CANONICAL_DEPENDENCY_SOURCE = CANONICAL_DEPENDENCY_SOURCE,
        MODEL_DEPENDENCY_SOURCE = MODEL_DEPENDENCY_SOURCE,
        RUNTIME_DEPENDENCY_SOURCE = RUNTIME_DEPENDENCY_SOURCE,
        FSL_REPLAY_DEPENDENCY_SOURCE = FSL_REPLAY_DEPENDENCY_SOURCE,
        FSL_PACKAGE_DEPENDENCY_SOURCE = FSL_PACKAGE_DEPENDENCY_SOURCE,
        EVAL_DEPENDENCY_SOURCE = EVAL_DEPENDENCY_SOURCE,
        EXACT_DEPENDENCY_SOURCE = EXACT_DEPENDENCY_SOURCE,
        FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE = FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE,
        FSL_REPLAY_BASE_DEPENDENCY_SOURCE = FSL_REPLAY_BASE_DEPENDENCY_SOURCE,
        FSL_REPLAY_SPINE_DEPENDENCY_SOURCE = FSL_REPLAY_SPINE_DEPENDENCY_SOURCE,
        FSL_FOUNDATION_DEPENDENCY_SOURCE = FSL_FOUNDATION_DEPENDENCY_SOURCE,
        FSL_SEMANTICS_DEPENDENCY_SOURCE = FSL_SEMANTICS_DEPENDENCY_SOURCE,
        FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE = FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE,
        FSL_MODEL_INTAKE_DEPENDENCY_SOURCE = FSL_MODEL_INTAKE_DEPENDENCY_SOURCE,
        TRACE_DEPENDENCY_SOURCE = TRACE_DEPENDENCY_SOURCE,
        SEMANTIC_VALUE_DEPENDENCY_SOURCE = SEMANTIC_VALUE_DEPENDENCY_SOURCE,
        ORACLE_KANI_METADATA = ORACLE_KANI_METADATA,
    )
}

/// The exact workspace path for a local Codegen build that stages generated oracle crates.
/// Published callers supply their resolved Cargo.lock source/revision to the manifest builder.
pub fn local_codegen_dependency_source() -> String {
    // This module compiles as the `filament-codegen-core` workspace member; the generated
    // crate must point at its Codegen caller at the workspace root, not at `crates/core`.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = serde_json::to_string(&root.to_string_lossy())
        .expect("the Codegen manifest path serializes as a string");
    format!("path = {path}")
}

/// The equality ABI needs the public admitted-context facade and FSL identity types.
pub fn equality_oracle_crate_manifest(crate_name: &str) -> String {
    let manifest = oracle_crate_manifest(crate_name);
    manifest.replacen(
        "[dependencies]\n",
        &format!("[dependencies]\nfilament-contract-model = {{ {MODEL_DEPENDENCY_SOURCE} }}\nfsl-replay = {{ {FSL_REPLAY_DEPENDENCY_SOURCE} }}\nfsl-package = {{ {FSL_PACKAGE_DEPENDENCY_SOURCE} }}\n"),
        1,
    )
}

/// The isolated observer workspace; only its dev dependencies enable charge logging.
pub fn scalar_observer_manifest() -> String {
    format!(
        "[package]\nname = \"filament-scalar-native-observer\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\nautobins = false\nautoexamples = false\n\n[[example]]\nname = \"ir791_native\"\npath = \"../src/bin/ir791_native.rs\"\n\n[dev-dependencies]\nfilament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE}, features = [\"exact\"] }}\nfilament-exact = {{ {EXACT_DEPENDENCY_SOURCE}, features = [\"test-support\"] }}\n\n[workspace]\nresolver = \"2\"\n"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        equality_oracle_crate_manifest, function_oracle_crate_manifest, oracle_crate_manifest,
        scalar_observer_manifest, seed_exact_lockfile, CANONICAL_DEPENDENCY_SOURCE,
        EXACT_DEPENDENCY_SOURCE, FSL_FOUNDATION_DEPENDENCY_SOURCE,
        FSL_MODEL_INTAKE_DEPENDENCY_SOURCE, FSL_PACKAGE_DEPENDENCY_SOURCE,
        FSL_REPLAY_BASE_DEPENDENCY_SOURCE, FSL_REPLAY_DEPENDENCY_SOURCE,
        FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE, FSL_REPLAY_SPINE_DEPENDENCY_SOURCE,
        FSL_SEMANTICS_DEPENDENCY_SOURCE, FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE,
        RUNTIME_DEPENDENCY_SOURCE,
    };
    use ix_trace_rs::trace;

    #[trace("TC-024")]
    #[test]
    fn runtime_boolean_outcome_uses_runtime_kernel_identity() {
        // Runtime and the native oracle use the same Exact provider revision in this cohort.
        use filament_exact::{Meter, Outcome, ScalarLimits};

        fn accepts_kernel_outcome(_: Outcome<bool>) {}

        let mut meter = Meter::new(ScalarLimits {
            integer_bits: u64::MAX,
            decimal_digits: u64::MAX,
            scale_expansion: u64::MAX,
            text_input_bytes: u64::MAX,
            text_scalars: u64::MAX,
            normalized_scalars: u64::MAX,
            unit_edges: u64::MAX,
            value_occurrences: u64::MAX,
            work_units: u64::MAX,
            result_units: u64::MAX,
            projection_bytes: u64::MAX,
        });
        let produced = filament_contract_runtime::scalar::evaluate_boolean_short_circuit(
            filament_contract_runtime::scalar::ShortCircuitConnective::And,
            true,
            || Outcome::Completed(true),
            &mut meter,
        );
        accepts_kernel_outcome(produced);
    }

    #[trace("FR-014-AC-8", "FR-031-AC-22", "TC-024", "TC-029", "TC-031")]
    #[test]
    fn tc_024_oracle_manifest_names_the_runtime_and_kernel_by_rev_never_by_branch() {
        let manifest = oracle_crate_manifest("probe-crate");
        assert!(manifest.contains("name = \"probe-crate\""));
        assert!(manifest.contains(&format!(
            "filament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE}, features = [\"exact\"] }}"
        )));
        assert!(manifest.contains(&format!("filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}")));
        assert!(!manifest.contains("branch ="));
        assert!(!manifest.contains("test-support"));
        assert!(!manifest.contains("[[example]]"));
        assert!(manifest.contains("publish = false"));
        assert!(manifest.contains("unsafe_code = \"forbid\""));
        assert!(manifest.contains("--max-field-sensitivity-array-size"));
    }
    #[trace("FR-018-AC-37", "FR-014-AC-8", "TC-029")]
    #[test]
    fn only_equality_manifests_acquire_the_admitted_context_facade() {
        let equality = equality_oracle_crate_manifest("equality-probe");
        assert!(equality.contains(&format!(
            "fsl-replay = {{ {FSL_REPLAY_DEPENDENCY_SOURCE} }}"
        )));
        assert!(equality.contains(&format!(
            "fsl-package = {{ {FSL_PACKAGE_DEPENDENCY_SOURCE} }}"
        )));
        assert!(!equality.contains("branch ="));
        assert!(!equality.contains("test-support"));
        assert!(!oracle_crate_manifest("scalar-probe").contains("fsl-replay"));
        assert!(!scalar_observer_manifest().contains("fsl-replay"));
    }

    #[trace("FR-021-AC-32", "TC-031")]
    #[test]
    fn function_manifest_uses_the_checked_closure_facade_and_direct_leaves() {
        let codegen_source = "git = \"https://github.com/agent-ix/filament-contract-codegen\", rev = \"0123456789abcdef0123456789abcdef01234567\"";
        let function = function_oracle_crate_manifest("function-probe", codegen_source);
        assert!(function.contains(&format!(
            "filament-contract-codegen = {{ {codegen_source} }}"
        )));
        for dependency in [
            "filament-contract-runtime",
            "filament-canonical",
            "filament-contract-model",
            "fsl-replay",
            "fsl-package",
            "filament-eval",
            "filament-exact",
            "filament-semantic-value",
            "fsl-replay-engine",
            "fsl-replay-base",
            "fsl-replay-spine",
            "fsl-foundation",
            "fsl-model-intake",
            "fsl-semantics",
            "fsl-semantics-model",
            "ix-trace-rs",
        ] {
            assert!(function.contains(&format!("{dependency} = {{ git = ")));
        }
        assert!(function.contains(&format!(
            "fsl-replay-engine = {{ {FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE} }}"
        )));
        for (name, source) in [
            ("filament-canonical", CANONICAL_DEPENDENCY_SOURCE),
            ("fsl-foundation", FSL_FOUNDATION_DEPENDENCY_SOURCE),
            ("fsl-model-intake", FSL_MODEL_INTAKE_DEPENDENCY_SOURCE),
            ("fsl-replay-base", FSL_REPLAY_BASE_DEPENDENCY_SOURCE),
            ("fsl-replay-spine", FSL_REPLAY_SPINE_DEPENDENCY_SOURCE),
            ("fsl-semantics", FSL_SEMANTICS_DEPENDENCY_SOURCE),
            ("fsl-semantics-model", FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE),
        ] {
            assert!(function.contains(&format!("{name} = {{ {source} }}")));
        }
        assert!(function.contains(&format!(
            "filament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE} }}"
        )));
        assert!(!function.contains("filament-contract-codegen"));
        assert!(!function.contains("branch ="));
    }

    #[trace("FR-014-AC-8", "FR-021-AC-32", "TC-031")]
    #[test]
    fn exact_seed_preserves_existing_lock_data_and_is_idempotent() {
        let existing =
            "version = 4\n\n[[package]]\nname = \"caller-lock-entry\"\nversion = \"1.0.0\"\n";
        let manifest = oracle_crate_manifest("generated-seed-crate");
        let seeded = seed_exact_lockfile(Some(existing), &manifest, None)
            .expect("Exact's owner lock is complete");
        assert!(seeded.starts_with("version = 4\n"));
        let packages = super::locked_packages(&seeded).expect("seeded lock parses");
        assert!(packages
            .iter()
            .any(|package| package.name == "caller-lock-entry"));
        assert!(packages
            .iter()
            .any(|package| package.name == "filament-exact"));
        assert!(packages.iter().any(|package| package.name == "ix-trace-rs"));
        assert!(packages
            .iter()
            .any(|package| package.name == "generated-seed-crate"));
        assert_eq!(
            seed_exact_lockfile(Some(&seeded), &manifest, None).expect("seeding is repeatable"),
            seeded
        );
    }

    #[trace("FR-017-AC-52", "TC-027")]
    #[test]
    fn observer_is_an_isolated_dev_only_example_over_the_canonical_adapter() {
        let manifest = scalar_observer_manifest();
        assert!(manifest.contains("autobins = false\nautoexamples = false"));
        assert_eq!(manifest.matches("[[example]]").count(), 1);
        assert!(manifest.contains("path = \"../src/bin/ir791_native.rs\""));
        assert!(manifest.contains("[workspace]\nresolver = \"2\""));
        assert!(!manifest.contains("[dependencies]"));
        assert!(!manifest.contains("[build-dependencies]"));
        assert!(!manifest.contains("[lib]"));
        let (_, dev) = manifest.split_once("[dev-dependencies]").unwrap();
        assert!(dev.contains(&format!(
            "filament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE}, features = [\"exact\"] }}"
        )));
        assert!(dev.contains(&format!(
            "filament-exact = {{ {EXACT_DEPENDENCY_SOURCE}, features = [\"test-support\"] }}"
        )));
        let production = oracle_crate_manifest("probe-crate");
        assert!(!production.contains("test-support"));
        assert!(!production.contains("[dev-dependencies]"));
        assert!(!production.contains("[[example]]"));
    }
}
