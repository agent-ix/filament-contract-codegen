//! IR-237: the integration test crate. Cargo builds a `tests/<name>/main.rs` directory as one
//! test target automatically (no `[[test]]` entry needed), so every former top-level `tests/*.rs`
//! file below is a module of the single `it` binary instead of its own executable -- each still
//! links the crate and its dependencies once per `cargo test` invocation rather than once per
//! former file.
//!
//! `common`, `composite_equality_support`, `exact_scalar_support`, `exact_function_support` and
//! `fixtures` stay at `tests/`, one level up from here; the modules that use them reach them with `#[path =
//! "../..."]` or `include!("../...")` rather than moving them, so a file's relative-path literals
//! changed only by the one extra path segment this directory adds.
//!
//! Tests that need their own process (a real, unshimmed `cargo kani` run under the host-wide
//! `flock`) are `#[ignore]`d here exactly as they were before the merge and stay reachable by
//! name filter: see `Makefile`'s `kani` target, which runs
//! `cargo test --test it -- --ignored --test-threads=1` with the `kani_obligations`,
//! `skeleton_spine`, `bounded_kani_corpus`, `kani_generation` and
//! `kani_batching` filters.
//!
//! `common` is `mod`-included by six former top-level files. Cargo tolerated that -- each file
//! used to be its own crate, so each had its own copy -- but `clippy::duplicate_mod` correctly
//! flags the same source file loaded as more than one module inside one crate now that they all
//! share the `it` crate. It has no process-global state, so it is declared exactly once here and
//! the modules that use it write `use crate::common;` instead of redeclaring it.
//!
//! `composite_equality_support/package.rs` and `exact_scalar_support/package.rs` are `mod`-
//! included by two former top-level files each, and stay duplicated (each consuming file still
//! declares its own `#[path = ...] mod package;`, `#[allow(clippy::duplicate_mod)]`d with a
//! comment) rather than being centralized the same way: each holds a process-global
//! `application_registry()` static keyed by small integer fixture codes that the two consuming
//! files pick independently, on the assumption of an isolated registry per binary. Centralizing
//! them was tried and reverted -- it produced real cross-file code collisions and
//! Mutex-poisoning cascades once both files' tests shared one process-wide registry.
//!
//! `exact_function_support/package.rs` is likewise `mod`-included by two former top-level files
//! and kept duplicated, but for uniformity with the pattern above, not the same reason: it holds
//! no process-global state, so nothing forces the duplication here -- it is not load-bearing.
#[path = "../checked_package_support/evidence.rs"]
pub(crate) mod checked_package_evidence;

#[path = "../common/mod.rs"]
pub(crate) mod common;

pub(crate) const fn unbounded_decode_limits() -> filament_contract_codegen::WitnessDecodeLimits {
    filament_contract_codegen::WitnessDecodeLimits {
        bytes: usize::MAX,
        values: usize::MAX,
    }
}

#[path = "../common/empty_model_packages.rs"]
mod model_packages_support;
pub(crate) use model_packages_support::empty_model_packages;

pub(crate) fn model_packages<'a>(
    documents: impl IntoIterator<Item = &'a [u8]>,
) -> fsl_model_intake::ModelPackageInput {
    fsl_model_intake::package_input(documents).expect("test model package documents are valid")
}

pub(crate) fn test_invocation_ref() -> fsl_replay::InvocationDocumentRef {
    fsl_replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}

pub(crate) fn test_observation_identity() -> fsl_replay::ObservationIdentity {
    fsl_replay::ObservationIdentity {
        authority: "agent-ix".to_owned(),
        identity: "test:function-observation".to_owned(),
    }
}

pub(crate) fn fixture_output_admission() -> fsl_foundation::budget::OutputAdmission {
    fsl_foundation::budget::OutputAdmission::new(fsl_foundation::budget::OutputAdmissionLimits {
        work_units: 8_000_000,
        output_bytes: 1_000_000,
    })
}

mod admitted_composite_equality;
#[path = "../admitted_composite_support/fixture.rs"]
mod admitted_composite_fixture;
mod admitted_enum_equality;
#[path = "../admitted_enum_support/fixture.rs"]
mod admitted_enum_fixture;
mod admitted_quantity_units;
mod bound_census;
mod bound_coverage;
mod bound_generation;
mod bound_populations;
mod bound_strategy_generation;
mod bounded_kani_corpus;
mod capability_settlement;
mod composite_artifact_binding;
mod composite_equality_agreement;
mod composite_equality_closure;
mod composite_equality_generation;
mod composite_original_eq;
mod composite_parity_converter;
mod composite_playback_decode;
mod composite_record_residuals;
mod composite_shadow;
mod composite_shadow_families;
mod composite_shadow_kani;
mod composite_shadow_native;
mod composite_shadow_route;
mod cover_last;
mod enum_scalar_harness;
mod exact_function_agreement;
mod exact_function_generation;
mod exact_scalar_agreement;
mod exact_scalar_generation;
mod float_scalar_harness;
mod frame_claim_gap;
mod fspec_checkout;
mod generated_headers;
mod harness_generation;
mod ieee_sqrt_fma;
mod inline_integer_equality;
mod integer_division_bounds;
mod integer_division_harness;
mod item_entry;
mod kani_batching;
mod kani_function_harness;
mod kani_gate;
mod kani_generation;
mod kani_mutations;
mod kani_obligations;
mod kani_obligations_state_clause_replay;
mod kani_obligations_state_frame;
mod kani_obligations_symbolic_domains;
mod kani_obligations_symbolic_graphs;
mod kani_obligations_v2_clause_controls;
mod kani_obligations_v2_control;
mod kani_obligations_v2_option;
mod kani_obligations_v2_profiles;
mod kani_probes;
mod kani_run_scan;
mod kani_stdout_capture;
mod kani_tractability;
mod kani_verus_record;
mod layout;
mod model_enum_scalar;
mod native_v2_helper_playback;
mod no_generation_panics;
mod oracle_arithmetic;
mod oracle_generation;
mod qsl4148_analyze_integration;
mod replay_clocks;
mod replay_clocks_paths;
mod requirement_records;
mod routed_generation;
mod scalar_literal_operands;
mod scalar_playback;
mod scalar_replay_acceptance;
mod scalar_replay_binding;
mod scalar_replay_residuals;
mod scalar_settlement;
mod scalar_smt_provider;
pub(crate) mod scratch_crate;
mod skeleton_spine;
mod state_clause_derived_witness;
mod state_clause_invariant_replay;
mod state_frame_obligation_identity;
mod strategy_generation;
mod tc007_differential;
mod terminal_map;
mod v2_clause_integer_literal_agreement;
mod v2_clause_integer_literals;
mod v2_clause_obligation_identity;
mod v2_integer_comparison_admission;
mod v2_llvm_coverage;
mod v2_numeric_population;
mod v2_numeric_strategy;
mod v2_point_renderer;
mod v2_selected_claim_entry;
mod vacuity_primitives;

mod checked_term_consumers;

mod kani_collection_operation;

mod constrained_method;

mod native_driver_artifacts;

mod scalar_source_forms;
mod shadow_evidence;
mod shadow_kani;
mod shadow_refinement;
