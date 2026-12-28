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
#[path = "../common/generation_context.rs"]
mod generation_context;
#[macro_use]
#[path = "../common/negotiation_descriptor.rs"]
mod negotiation_descriptor_support;

pub(crate) const fn unbounded_decode_limits() -> filament_contract_codegen::WitnessDecodeLimits {
    filament_contract_codegen::WitnessDecodeLimits {
        bytes: usize::MAX,
        values: usize::MAX,
    }
}

pub(crate) fn decode_v2_clause_falsification_with_test_owners(
    harness: &filament_contract_codegen::KaniV2ClauseObligationHarness,
    playback: &filament_contract_codegen::Playback<'_>,
    limits: filament_contract_codegen::WitnessDecodeLimits,
) -> Result<
    Vec<(String, fsl_replay_base::witness::WitnessValue)>,
    filament_contract_codegen::DecodeFailure,
> {
    let bounds = filament_exact::Bounds::new(
        fsl_foundation::setting::default_value_limits(),
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.witness_decode"),
    );
    filament_contract_codegen::decode_v2_clause_falsification(harness, playback, limits, &exec)
}

/// The incomplete cause a caller cancellation settles as.
pub(crate) fn cancelled_cause(source: filament_exact::CancelCause) -> fsl_replay::IncompleteCause {
    let stop = fsl_foundation::stop_record::StopRecord::interruption(source);
    fsl_replay::IncompleteCause::Stopped {
        stop: Box::new(stop),
    }
}

/// The caller cancellation an incomplete cause records, if it records one.
pub(crate) fn cancel_source(
    cause: &fsl_replay::IncompleteCause,
) -> Option<filament_exact::CancelCause> {
    use fsl_foundation::stop_record::StopCause;
    match cause {
        fsl_replay::IncompleteCause::Stopped { stop } => match stop.cause {
            StopCause::Cancelled => Some(filament_exact::CancelCause::Requested),
            StopCause::Deadline => Some(filament_exact::CancelCause::Deadline),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn test_output_owner() -> fsl_foundation::budget::OutputAdmission {
    fsl_foundation::budget::OutputAdmission::new(fsl_foundation::budget::OutputAdmissionLimits {
        projected_nodes: 1_000_000,
    })
}

pub(crate) fn assert_terminal_value(
    actual: &fsl_replay::TerminalValue,
    expected: &fsl_replay::TerminalValue,
) {
    use fsl_replay::TerminalValue;

    let actual = actual.native_value();
    let expected = expected.native_value();
    assert_eq!(actual.category(), expected.category());
    if let (
        Some((actual_basis, actual_certification)),
        Some((expected_basis, expected_certification)),
    ) = (actual.proof_view(), expected.proof_view())
    {
        assert_eq!(actual_basis, expected_basis);
        assert_eq!(actual_certification, expected_certification);
        return;
    }
    if actual.proof_view().is_some() || expected.proof_view().is_some() {
        panic!("only one terminal result is a proof");
    }
    assert_eq!(
        std::mem::discriminant(actual),
        std::mem::discriminant(expected),
        "terminal variants differ"
    );
    match (actual, expected) {
        (TerminalValue::Tested, TerminalValue::Tested)
        | (TerminalValue::Refuted, TerminalValue::Refuted)
        | (TerminalValue::Failed, TerminalValue::Failed) => {}
        (
            TerminalValue::Declined {
                cause: actual_cause,
                code: actual_code,
            },
            TerminalValue::Declined {
                cause: expected_cause,
                code: expected_code,
            },
        ) => {
            assert_eq!(actual_cause, expected_cause);
            assert_eq!(actual_code, expected_code);
        }
        (TerminalValue::Unsupported(actual_cause), TerminalValue::Unsupported(expected_cause)) => {
            assert_eq!(
                std::mem::discriminant(actual_cause),
                std::mem::discriminant(expected_cause)
            );
            assert_eq!(actual_cause.as_str(), expected_cause.as_str());
        }
        (TerminalValue::Incomplete(_), TerminalValue::Incomplete(_))
        | (TerminalValue::IncompleteShared(_), TerminalValue::IncompleteShared(_))
        | (TerminalValue::Incomplete(_), TerminalValue::IncompleteShared(_))
        | (TerminalValue::IncompleteShared(_), TerminalValue::Incomplete(_)) => {
            let actual_cause = actual.incomplete_cause().expect("incomplete cause");
            let expected_cause = expected.incomplete_cause().expect("incomplete cause");
            assert_eq!(
                std::mem::discriminant(actual_cause),
                std::mem::discriminant(expected_cause)
            );
            assert_eq!(actual_cause.as_str(), expected_cause.as_str());
            match (actual_cause, expected_cause) {
                (
                    fsl_replay::IncompleteCause::Stopped { stop: actual },
                    fsl_replay::IncompleteCause::Stopped { stop: expected },
                ) => {
                    assert_eq!(actual.cause, expected.cause);
                    assert_eq!(actual.setting, expected.setting);
                    assert_eq!(actual.bound, expected.bound);
                    assert_eq!(actual.needed, expected.needed);
                }
                (
                    fsl_replay::IncompleteCause::PrecisionBudget {
                        lower: actual_lower,
                        upper: actual_upper,
                    },
                    fsl_replay::IncompleteCause::PrecisionBudget {
                        lower: expected_lower,
                        upper: expected_upper,
                    },
                ) => {
                    assert_eq!(actual_lower, expected_lower);
                    assert_eq!(actual_upper, expected_upper);
                }
                _ => {}
            }
        }
        (
            TerminalValue::Inconclusive(actual_cause),
            TerminalValue::Inconclusive(expected_cause),
        ) => {
            assert_eq!(
                std::mem::discriminant(actual_cause),
                std::mem::discriminant(expected_cause)
            );
            assert_eq!(actual_cause.as_str(), expected_cause.as_str());
            match (actual_cause, expected_cause) {
                (
                    fsl_replay::InconclusiveCause::ReplayRefused(actual),
                    fsl_replay::InconclusiveCause::ReplayRefused(expected),
                ) => assert_eq!(actual, expected),
                (
                    fsl_replay::InconclusiveCause::ReplayRefusedAtBound {
                        code: actual_code,
                        cause: actual_cause,
                        setting: actual_setting,
                        exceeded: actual_exceeded,
                    },
                    fsl_replay::InconclusiveCause::ReplayRefusedAtBound {
                        code: expected_code,
                        cause: expected_cause,
                        setting: expected_setting,
                        exceeded: expected_exceeded,
                    },
                ) => {
                    assert_eq!(actual_code, expected_code);
                    assert_eq!(actual_cause, expected_cause);
                    assert_eq!(actual_setting, expected_setting);
                    assert_eq!(actual_exceeded, expected_exceeded);
                }
                (
                    fsl_replay::InconclusiveCause::ReplayRefusedAtLimit {
                        code: actual_code,
                        limit: actual_limit,
                    },
                    fsl_replay::InconclusiveCause::ReplayRefusedAtLimit {
                        code: expected_code,
                        limit: expected_limit,
                    },
                ) => {
                    assert_eq!(actual_code, expected_code);
                    assert_eq!(actual_limit.setting(), expected_limit.setting());
                    assert_eq!(
                        actual_limit.configured_bound(),
                        expected_limit.configured_bound()
                    );
                    assert_eq!(actual_limit.actual(), expected_limit.actual());
                }
                _ => {}
            }
        }
        (
            TerminalValue::SpillStorageFailed(actual),
            TerminalValue::SpillStorageFailed(expected),
        ) => {
            assert_eq!(actual.store, expected.store);
            assert_eq!(actual.operation, expected.operation);
            assert_eq!(actual.category, expected.category);
            assert_eq!(actual.segment, expected.segment);
        }
        (TerminalValue::ToolFailed(actual), TerminalValue::ToolFailed(expected)) => {
            assert_eq!(actual, expected)
        }
        (TerminalValue::Measured(actual), TerminalValue::Measured(expected)) => {
            assert_eq!(actual, expected)
        }
        (TerminalValue::Proved { .. }, TerminalValue::Proved { .. })
        | (TerminalValue::Shared(_), _)
        | (TerminalValue::ProofView(_), _) => {
            unreachable!("proof views handled above and shared values unwrapped")
        }
        _ => panic!("terminal variants differ"),
    }
}

pub(crate) fn assert_terminal_result(
    actual: Result<fsl_replay::TerminalValue, filament_contract_codegen::TerminalPairError>,
    expected: Result<fsl_replay::TerminalValue, filament_contract_codegen::TerminalPairError>,
) {
    use filament_contract_codegen::TerminalPairError;
    match (actual, expected) {
        (Ok(actual), Ok(expected)) => assert_terminal_value(&actual, &expected),
        (Err(TerminalPairError::MissingSettlement), Err(TerminalPairError::MissingSettlement))
        | (
            Err(TerminalPairError::UnexpectedSettlement),
            Err(TerminalPairError::UnexpectedSettlement),
        )
        | (
            Err(TerminalPairError::MissingProvedCount),
            Err(TerminalPairError::MissingProvedCount),
        ) => {}
        (
            Err(TerminalPairError::ProvedCountOutOfRange {
                success_checks: actual,
            }),
            Err(TerminalPairError::ProvedCountOutOfRange {
                success_checks: expected,
            }),
        ) => assert_eq!(actual, expected),
        (
            Err(TerminalPairError::InvalidCancellation(actual)),
            Err(TerminalPairError::InvalidCancellation(expected)),
        ) => {
            assert_eq!(actual, expected);
        }
        (actual, expected) => {
            panic!("terminal result variant mismatch: {actual:?} vs {expected:?}")
        }
    }
}

pub(crate) fn assert_terminal_option(
    actual: Option<&fsl_replay::TerminalValue>,
    expected: Option<&fsl_replay::TerminalValue>,
) {
    match (actual, expected) {
        (Some(actual), Some(expected)) => assert_terminal_value(actual, expected),
        (None, None) => {}
        _ => panic!("terminal option presence differs"),
    }
}

#[macro_export]
macro_rules! assert_terminal_result_eq {
    ($actual:expr, $expected:expr $(, $($message:tt)+)?) => {{
        $crate::assert_terminal_result($actual, $expected)
    }};
}

#[macro_export]
macro_rules! assert_terminal_option_eq {
    ($actual:expr, $expected:expr $(, $($message:tt)+)?) => {{
        $crate::assert_terminal_option($actual.as_ref(), $expected.as_ref())
    }};
}

#[macro_export]
macro_rules! assert_terminal_value_eq {
    ($actual:expr, $expected:expr $(, $($message:tt)+)?) => {{
        $crate::assert_terminal_value(&$actual, &$expected)
    }};
}

#[path = "../common/empty_model_packages.rs"]
mod model_packages_support;
pub(crate) use model_packages_support::empty_model_packages;

pub(crate) fn model_packages<'a>(
    documents: impl IntoIterator<Item = &'a [u8]>,
) -> fsl_model_intake::ModelPackageInput {
    let bounds = filament_exact::Bounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    fsl_model_intake::package_input(documents, &bounds, &storage)
        .expect("test model package documents are valid")
}

pub(crate) fn test_invocation_ref() -> fsl_replay::InvocationDocumentRef {
    fsl_replay::InvocationDocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "test:invocation-document".to_owned(),
        revision_namespace: "test".to_owned(),
        revision: "fixture-1".to_owned(),
    }
}

pub(crate) fn function_source_observation(
    invocation: &fsl_replay::InvocationDocumentRef,
    identity: filament_semantic_value::value_path::ObservationIdentity,
) -> filament_contract_codegen::FunctionSourceObservation {
    let invocation_document = serde_json::json!({
        "format": "filament.state.invocation/v1",
        "identity": {
            "authority": invocation.authority,
            "identity": invocation.identity,
        },
        "context": "test:context",
        "operation": "test:function",
        "self": {"population": "test:population", "key": "test:self"},
        "pre": {"identity": {"authority": identity.authority, "identity": identity.identity}},
        "post": {"identity": {"authority": "agent-ix", "identity": "test:post-snapshot"}},
        "parameters": {},
        "result": null,
        "created": [],
        "deleted": [],
    })
    .to_string()
    .into_bytes();
    let pre_snapshot_document = serde_json::json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": identity.authority, "identity": identity.identity},
        "observation": "pre",
        "populations": [],
    })
    .to_string()
    .into_bytes();
    filament_contract_codegen::FunctionSourceObservation {
        identity,
        invocation_document,
        pre_snapshot_document,
    }
}

mod admitted_composite_equality;
#[path = "../admitted_composite_support/fixture.rs"]
mod admitted_composite_fixture;
mod admitted_enum_equality;
#[path = "../admitted_enum_support/fixture.rs"]
mod admitted_enum_fixture;
mod admitted_quantity_units;
mod bound_census;
mod bound_populations;
mod bounded_kani_corpus;
mod caller_text_admission;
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
mod ieee_sqrt_fma;
mod inline_integer_equality;
mod integer_division_bounds;
mod integer_division_harness;
#[cfg(target_os = "linux")]
mod ir1781_x1;
mod item_entry;
mod kani_batching;
mod kani_checked_program;
mod kani_clock_material;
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
mod kani_obligations_value_clause;
mod kani_population_material;
mod kani_probes;
mod kani_run_scan;
mod kani_stdout_capture;
mod kani_test_inventory;
mod kani_tractability;
mod kani_verus_record;
mod layout;
mod live_coverage;
mod model_enum_scalar;
mod native_v2_helper_playback;
mod no_generation_panics;
mod proof_coverage_inventory;
mod installed_proof_fixtures;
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
mod smt_runtime_corpus;
mod state_clause_derived_witness;
mod state_clause_invariant_replay;
mod state_frame_obligation_identity;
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

mod kani_collection_agreement;
mod kani_collection_operation;

mod constrained_method;

mod native_driver_artifacts;

mod retained_frame_reader;
mod scalar_source_forms;
mod shadow_evidence;
mod shadow_kani;
mod shadow_refinement;
mod size_ratchet;
