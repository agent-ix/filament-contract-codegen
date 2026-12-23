//! The replay subsystem: decoding a Kani witness and replaying it natively (AD-004, FR-016,
//! FR-024).
//!
//! The witness decode types a Kani playback against the persisted argument bindings, and the
//! function and frame replays build FSL's replay request from the decoded values.

// T12-A confines the FSL replay facade to this adapter. Other CG modules use this
// crate-owned boundary; types with narrower owners are imported from those owners directly.
pub use filament_codegen_core::core::fsl_replay::*;

static CALL_SITE_CONTEXT: std::sync::OnceLock<fsl_replay::CallSiteContext> =
    std::sync::OnceLock::new();

/// Returns the parser context reused by this process entry point.
pub fn call_site_context() -> &'static fsl_replay::CallSiteContext {
    CALL_SITE_CONTEXT.get_or_init(fsl_replay::CallSiteContext::new)
}

#[cfg(test)]
mod facade_boundary_tests {
    use std::{fs, path::Path};

    fn assert_no_facade_reference_outside_replay(directory: &Path, root: &Path) {
        for entry in fs::read_dir(directory).expect("read source directory") {
            let path = entry.expect("source entry").path();
            if path.is_dir() {
                assert_no_facade_reference_outside_replay(&path, root);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let relative = path.strip_prefix(root).expect("source path is under src");
                if relative
                    .components()
                    .next()
                    .is_some_and(|part| part.as_os_str() == "replay")
                {
                    continue;
                }
                let source = fs::read_to_string(&path).expect("read Rust source");
                let facade_path = ["fsl_replay", "::"].concat();
                assert!(
                    !source.contains(&facade_path),
                    "FSL replay facade reference outside the replay adapter: {}",
                    relative.display()
                );
            }
        }
    }

    #[test]
    fn facade_references_stay_inside_the_replay_adapter() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert_no_facade_reference_outside_replay(&root, &root);
    }
}

// Binding of FSL composite reports to their retained sent claim.
// Implements: FR-033-AC-9, FR-029-AC-28
pub mod composite;
pub mod composite_artifact;
// Original checked-package Eq construction and public verified-shadow invocation.
pub mod composite_builder;
// Playback decode and operand rebuild through a composite shadow identity's leaf bindings.
// Implements: FR-025-AC-9, FR-033-AC-2, FR-033-AC-3, FR-033-AC-4, FR-033-AC-5
pub mod composite_leaves;
// The shadow-aware production route of a composite bounded-shadow run.
// Implements: FR-029-AC-19, FR-029-AC-25, FR-029-AC-30, FR-033-AC-19
pub mod composite_shadow_route;
/// The typed handoff from Codegen replay adapters to Driver's E-9 executor.
pub mod e9;
// Native replay of a frame counterexample.
// Implements: FR-015-AC-33
pub mod frame;
pub mod retained_frame;
// FCD-backed model package intake for the FSL replay facade.
pub mod intake;
// The replay adapter for a function counterexample.
// Implements: FR-016
pub mod function;
// The function-contract obligation identity of the function path.
// Implements: FR-016-AC-21
pub mod obligation;
// Bounded integer scalar playback and operand-domain validation.
pub mod scalar;
pub mod scalar_builder;
// Native replay of a postcondition state-clause counterexample.
// Implements: FR-024-AC-11
pub mod state_clause;
// Joins a real Kani witness to the generator's own persisted obligation schema.
pub mod witness;
