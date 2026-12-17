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
pub fn function_oracle_crate_manifest(crate_name: &str) -> String {
    format!(
        concat!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n[lib]\npath = \"src/lib.rs\"\n\n[dependencies]\n",
            "filament-canonical = {{ {CANONICAL_DEPENDENCY_SOURCE} }}\n",
            "filament-contract-model = {{ {MODEL_DEPENDENCY_SOURCE} }}\nfsl-replay = {{ {FSL_REPLAY_DEPENDENCY_SOURCE} }}\n",
            "fsl-package = {{ {FSL_PACKAGE_DEPENDENCY_SOURCE} }}\nfilament-eval = {{ {EVAL_DEPENDENCY_SOURCE} }}\n",
            "filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}\nfsl-replay-engine = {{ {FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE} }}\n",
            "filament-semantic-value = {{ {SEMANTIC_VALUE_DEPENDENCY_SOURCE} }}\n",
            "fsl-foundation = {{ {FSL_FOUNDATION_DEPENDENCY_SOURCE} }}\nfsl-model-intake = {{ {FSL_MODEL_INTAKE_DEPENDENCY_SOURCE} }}\n",
            "fsl-replay-base = {{ {FSL_REPLAY_BASE_DEPENDENCY_SOURCE} }}\nfsl-replay-spine = {{ {FSL_REPLAY_SPINE_DEPENDENCY_SOURCE} }}\n",
            "fsl-semantics = {{ {FSL_SEMANTICS_DEPENDENCY_SOURCE} }}\nfsl-semantics-model = {{ {FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE} }}\n",
            "ix-trace-rs = {{ {TRACE_DEPENDENCY_SOURCE} }}\nthiserror = \"2\"\n\n[lints.rust]\nunsafe_code = \"forbid\"\n\n",
            "{ORACLE_KANI_METADATA}[workspace]\n"
        ),
        crate_name = crate_name,
        CANONICAL_DEPENDENCY_SOURCE = CANONICAL_DEPENDENCY_SOURCE,
        MODEL_DEPENDENCY_SOURCE = MODEL_DEPENDENCY_SOURCE,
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
        scalar_observer_manifest, CANONICAL_DEPENDENCY_SOURCE, EXACT_DEPENDENCY_SOURCE,
        FSL_FOUNDATION_DEPENDENCY_SOURCE, FSL_MODEL_INTAKE_DEPENDENCY_SOURCE,
        FSL_PACKAGE_DEPENDENCY_SOURCE, FSL_REPLAY_BASE_DEPENDENCY_SOURCE,
        FSL_REPLAY_DEPENDENCY_SOURCE, FSL_REPLAY_ENGINE_DEPENDENCY_SOURCE,
        FSL_REPLAY_SPINE_DEPENDENCY_SOURCE, FSL_SEMANTICS_DEPENDENCY_SOURCE,
        FSL_SEMANTICS_MODEL_DEPENDENCY_SOURCE, RUNTIME_DEPENDENCY_SOURCE,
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
        let function = function_oracle_crate_manifest("function-probe");
        for dependency in [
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
        assert!(!function.contains("filament-contract-runtime"));
        assert!(!function.contains("filament-contract-codegen"));
        assert!(!function.contains("branch ="));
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
