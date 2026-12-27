// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-032 scalar playback through the public decoder and genuine routed identities.

use crate::common::proof_ceilings::proof_ceilings;
use filament_contract_codegen::{
    decode_scalar_falsification, generate_routed, parse_assertion_playback,
    routed_contract_lowering_profile, Candidate, ContractDriverResultSelection,
    ContractRequestPosition, DecodeFailure, GenerationContexts, KaniGenerationContext,
    KaniScalarObligationHarness, KindOutput, ProviderOrigin, RoutedGenerationItem,
    ScalarObligationIdentity, ScalarOriginalLimitsError, SCALAR_PLAYBACK_BYTES,
};
use filament_contract_model::{
    CheckedOccurrenceRole, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult, CheckedTerm, ContractDependencies, ContractOccurrenceKeyV1,
    ContractPackageReadResult, ContractPackageWireV1,
};
use fsl_replay::{compile_package, DependencyInput, ReplayLimits, SourceIdentity, StageLimits};
use ix_trace_rs::trace;

fn decode_from_transcript(
    identity: &ScalarObligationIdentity,
    transcript: &str,
) -> Result<Vec<i64>, DecodeFailure> {
    let parsed = parse_assertion_playback(
        transcript,
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        SCALAR_PLAYBACK_BYTES,
        usize::MAX,
    )
    .map_err(DecodeFailure::from)?;
    decode_scalar_falsification(identity, &parsed)
}

fn operation_identity(body: &CheckedTerm) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    operation.identity()
}

pub(super) struct ReplayFixture {
    pub harness: KaniScalarObligationHarness,
    pub checked: CheckedPackageV2,
    pub raw_package: fsl_replay::ReplayPackage,
    pub source: String,
    pub artifacts: Vec<filament_contract_codegen::Artifact>,
}

fn harness(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
) -> KaniScalarObligationHarness {
    replay_fixture(operation, parameters, result, expression).harness
}

pub(super) fn replay_fixture(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
) -> ReplayFixture {
    replay_fixture_with_extra(operation, parameters, result, expression, "")
}

pub(super) fn replay_fixture_with_extra(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
    extra: &str,
) -> ReplayFixture {
    replay_fixture_guarded(operation, parameters, result, expression, extra, None)
}

/// A routed fixture whose item carries one path guard: the single node whose operation is the
/// given comparison, with its `holds`.
pub(super) fn replay_fixture_guarded(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
    extra: &str,
    guard: Option<(&str, bool)>,
) -> ReplayFixture {
    replay_fixture_with_division_law(operation, parameters, result, expression, extra, guard, None)
}

pub(super) fn replay_fixture_with_division_law(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
    extra: &str,
    guard: Option<(&str, bool)>,
    law: Option<fsl_replay::DefinitionRole>,
) -> ReplayFixture {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20),
            "test.scalar_playback",
        ),
    );
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction subject using v({parameters}): {result} pure {{ {expression} }}\n{extra}"
    );
    let division = law.map(|role| {
        fsl_replay::admit_integer_division(&[role.reference()], None)
            .expect("the test compiler admits its selected division role")
    });
    let compiled = compile_package(
        fsl_replay::CompileRequest {
            integer_division: division.as_ref(),
            ..fsl_replay::CompileRequest::new(
                fsl_replay::CompileUnit {
                    source: SourceIdentity::new("test", "scalar-playback.native"),
                    package_name: "scalar-playback".to_owned(),
                    path: "scalar-playback.native",
                    bytes: source.as_bytes(),
                },
                &crate::empty_model_packages(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            )
        },
        &exec,
    )
    .expect("FSL compiles the authored scalar source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let checked = match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        other => panic!("IR admits the emitted package: {other:?}"),
    };
    let applications = checked
        .resolved_graph()
        .nodes
        .iter()
        .filter(|node| operation_identity(&node.body) == Some(operation))
        .collect::<Vec<_>>();
    let [application] = applications.as_slice() else {
        panic!(
            "one authored scalar application for {operation}, found {}",
            applications.len()
        )
    };
    let node_id = application.node_id.clone();
    let conversion = checked
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            operation_identity(&node.body) == Some("filament.op.numeric.narrow")
                && matches!(&node.body, CheckedTerm::Application { arguments, .. }
                    if matches!(arguments.first(), Some(CheckedTerm::Reference { target }) if target == &node_id))
        })
        .expect("authored result narrowing");
    let occurrence = |node_id: &filament_contract_model::CheckedNodeId| {
        let entries = checked
            .source_map()
            .iter()
            .filter(|entry| {
                &entry.node_id == node_id && entry.role == CheckedOccurrenceRole::Expression
            })
            .collect::<Vec<_>>();
        let [entry] = entries.as_slice() else {
            panic!("one authored expression occurrence")
        };
        ContractOccurrenceKeyV1 {
            node_id: node_id.clone(),
            role: entry.role.clone(),
            ordinal: entry.ordinal,
        }
    };
    let selection = ContractDriverResultSelection::OwnResult {
        application: occurrence(&node_id),
        conversion: Some(occurrence(&conversion.node_id)),
    };
    let guard_node = guard.map(|(comparison, holds)| {
        let comparisons = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| operation_identity(&node.body) == Some(comparison))
            .collect::<Vec<_>>();
        let [comparison] = comparisons.as_slice() else {
            panic!("one authored guard comparison")
        };
        (comparison.node_id.clone(), holds)
    });
    let mut positions = vec![
        ContractRequestPosition::DriverItem {
            node_id: node_id.clone(),
            result_selection: selection.clone(),
        },
        ContractRequestPosition::ContextRoot {
            node_id: conversion.node_id.clone(),
        },
    ];
    let mut roots = vec![node_id.clone(), conversion.node_id.clone()];
    if let Some((guard_id, _)) = &guard_node {
        positions.push(ContractRequestPosition::ContextRoot {
            node_id: guard_id.clone(),
        });
        roots.push(guard_id.clone());
    }
    let lowered = checked
        .lower(
            &roots,
            &routed_contract_lowering_profile(),
            &bounds,
            exec.storage().budget(),
        )
        .expect("bounded routed package lowering completes");
    let admitted = match ContractPackageWireV1::read_with_source(
        lowered.package.canonical_bytes().unwrap(),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
        &checked,
    ) {
        Ok(ContractPackageReadResult::Admitted(package)) => package,
        other => panic!("IR admits routed package: {other:?}"),
    };
    let mut requirement = crate::common::requirements::requirement_for(&checked, &selection)
        .expect("an own-result requirement");
    if let Some((guard_id, holds)) = &guard_node {
        requirement.path_condition = vec![filament_contract_codegen::RequirementGuard {
            occurrence: crate::common::requirements::occurrence(&occurrence(guard_id)),
            holds: *holds,
        }];
    }
    let records = crate::common::requirements::records(&std::collections::BTreeMap::from([(
        0,
        requirement.clone(),
    )]));
    let route = RoutedGenerationItem::from_descriptor(
        0,
        node_id,
        Candidate::new(fsl_foundation::BackendId::new("kani")),
        &negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        },
    )
    .expect("linked Kani route")
    .with_scalar_selection(&admitted, selection.clone())
    .with_requirement(requirement);
    let generated = generate_routed(
        crate::generation_context::generation_context!(),
        &checked,
        &admitted,
        &positions,
        &[route],
        &GenerationContexts {
            kani: Some(KaniGenerationContext {
                ceilings: proof_ceilings(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
                requirement_records: &records,
            }),
        },
    )
    .expect("actual routed scalar generation");
    let [item] = generated.items.as_slice() else {
        panic!("one routed item")
    };
    let KindOutput::Kani {
        harness: Some(harness),
        ..
    } = &item.output
    else {
        panic!("routed scalar harness: {:?}", item.output)
    };
    ReplayFixture {
        harness: (**harness).clone(),
        checked: *checked,
        raw_package: fsl_replay::ReplayPackage::read(compiled.package().bytes(), u64::MAX).unwrap(),
        source,
        artifacts: generated
            .oracle_artifacts
            .expect("retained original scalar package"),
    }
}

/// A routed Boolean `Implies` scalar harness: routed generation binds its artifact package like
/// any scalar harness, but the family has no operator-parity route.
pub(super) fn routed_implies_fixture() -> ReplayFixture {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20),
            "test.scalar_playback.implies",
        ),
    );
    let source = "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction subject using v(p: Boolean, q: Boolean): Boolean pure { p implies q }\n".to_owned();
    let compiled = compile_package(
        fsl_replay::CompileRequest::new(
            fsl_replay::CompileUnit {
                source: SourceIdentity::new("test", "scalar-playback.native"),
                package_name: "scalar-playback".to_owned(),
                path: "scalar-playback.native",
                bytes: source.as_bytes(),
            },
            &crate::empty_model_packages(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("FSL compiles the authored source");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let checked = match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        other => panic!("IR admits the emitted package: {other:?}"),
    };
    let application = checked
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| operation_identity(&node.body) == Some("filament.op.boolean.implies"))
        .expect("one authored implication");
    let node_id = application.node_id.clone();
    let entries = checked
        .source_map()
        .iter()
        .filter(|entry| entry.node_id == node_id && entry.role == CheckedOccurrenceRole::Expression)
        .collect::<Vec<_>>();
    let [entry] = entries.as_slice() else {
        panic!("one authored expression occurrence")
    };
    let selection = ContractDriverResultSelection::OwnResult {
        application: ContractOccurrenceKeyV1 {
            node_id: node_id.clone(),
            role: entry.role.clone(),
            ordinal: entry.ordinal,
        },
        conversion: None,
    };
    let positions = [ContractRequestPosition::DriverItem {
        node_id: node_id.clone(),
        result_selection: selection.clone(),
    }];
    let lowered = checked
        .lower(
            std::slice::from_ref(&node_id),
            &routed_contract_lowering_profile(),
            &bounds,
            exec.storage().budget(),
        )
        .expect("bounded routed implication lowering completes");
    let admitted = match ContractPackageWireV1::read(
        lowered.package.canonical_bytes().unwrap(),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("IR admits routed package: {other:?}"),
    };
    let requirement = crate::common::requirements::requirement_for(&checked, &selection)
        .expect("an own-result requirement");
    let records = crate::common::requirements::records(&std::collections::BTreeMap::from([(
        0,
        requirement.clone(),
    )]));
    let route = RoutedGenerationItem::from_descriptor(
        0,
        node_id,
        Candidate::new(fsl_foundation::BackendId::new("kani")),
        &negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        },
    )
    .expect("linked Kani route")
    .with_scalar_selection(&admitted, selection)
    .with_requirement(requirement);
    let generated = generate_routed(
        crate::generation_context::generation_context!(),
        &checked,
        &admitted,
        &positions,
        &[route],
        &GenerationContexts {
            kani: Some(KaniGenerationContext {
                ceilings: proof_ceilings(),
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
                requirement_records: &records,
            }),
        },
    )
    .expect("actual routed implication generation");
    let [item] = generated.items.as_slice() else {
        panic!("one routed item")
    };
    let KindOutput::Kani {
        harness: Some(harness),
        ..
    } = &item.output
    else {
        panic!("routed implication harness: {:?}", item.output)
    };
    ReplayFixture {
        harness: (**harness).clone(),
        checked: *checked,
        raw_package: fsl_replay::ReplayPackage::read(compiled.package().bytes(), u64::MAX).unwrap(),
        source,
        artifacts: generated
            .oracle_artifacts
            .expect("retained original scalar package"),
    }
}

fn identity(
    operation: &str,
    parameters: &str,
    result: &str,
    expression: &str,
) -> ScalarObligationIdentity {
    harness(operation, parameters, result, expression).identity
}

fn sum() -> ScalarObligationIdentity {
    identity(
        "filament.op.integer.add",
        "x: Int[0, 9], y: Int[10, 20]",
        "Int[0, 29]",
        "x + y",
    )
}

pub(super) fn transcript(identity: &ScalarObligationIdentity, values: &[i64]) -> String {
    let entries = values
        .iter()
        .map(|value| format!("// {value}\nvec!{:?},\n", value.to_le_bytes()))
        .collect::<String>();
    format!(
        "/// Test generated for harness `{}::{}`\n/// Check for `assertion`: \"scalar parity\"\nfn playback() {{\nlet concrete_vals: Vec<Vec<u8>> = vec![\n{entries}];\nkani::concrete_playback_run(concrete_vals, harness);\n}}",
        identity.module_symbol, identity.harness_symbol,
    )
}

fn refusal(identity: &ScalarObligationIdentity, text: &str, code: &str) -> DecodeFailure {
    let error = decode_from_transcript(identity, text).expect_err("must refuse playback");
    assert_eq!(error.code, code);
    error
}

#[trace("FR-032-AC-2", "FR-032-AC-3")]
#[test]
fn routed_draw_order_is_preserved_with_distinct_domains() {
    let identity = sum();
    assert_eq!(identity.operation_identity, "filament.op.integer.add");
    assert_eq!(
        identity
            .arguments
            .iter()
            .map(|arg| (arg.minimum, arg.maximum))
            .collect::<Vec<_>>(),
        [(0, 9), (10, 20)],
    );
    assert_eq!(
        decode_from_transcript(&identity, &transcript(&identity, &[3, 17])),
        Ok(vec![3, 17])
    );
    let error = refusal(
        &identity,
        &transcript(&identity, &[17, 3]),
        "cg_scalar_witness_operand_out_of_domain",
    );
    assert_eq!(error.context, identity.arguments[0].identifier);
    let product = identity_for_product();
    assert_eq!(
        decode_from_transcript(&product, &transcript(&product, &[4, 130])),
        Ok(vec![4, 130])
    );
}

fn identity_for_product() -> ScalarObligationIdentity {
    identity(
        "filament.op.integer.mul",
        "x: Int[1, 9], y: Int[100, 200]",
        "Int[100, 1800]",
        "x * y",
    )
}

#[trace("FR-032-AC-2", "FR-032-AC-3")]
#[test]
fn negate_and_literal_singleton_keep_every_draw() {
    let negate = identity(
        "filament.op.integer.negate",
        "x: Int[1, 9]",
        "Int[-9, -1]",
        "-x",
    );
    assert_eq!(
        decode_from_transcript(&negate, &transcript(&negate, &[7])),
        Ok(vec![7])
    );
    let literal = identity(
        "filament.op.integer.add",
        "x: Int[0, 9]",
        "Int[0, 10]",
        "x + 1",
    );
    assert_eq!(
        (literal.arguments[1].minimum, literal.arguments[1].maximum),
        (1, 1)
    );
    assert_eq!(
        decode_from_transcript(&literal, &transcript(&literal, &[4, 1])),
        Ok(vec![4, 1])
    );
    refusal(
        &literal,
        &transcript(&literal, &[4]),
        "kani_witness_arity_mismatch",
    );
    for value in [0, 2] {
        let error = refusal(
            &literal,
            &transcript(&literal, &[4, value]),
            "cg_scalar_witness_operand_out_of_domain",
        );
        assert_eq!(error.context, literal.arguments[1].identifier);
    }
}

#[trace("FR-032-AC-2", "FR-032-AC-3")]
#[test]
fn subtraction_decodes_signed_extreme_operands_without_evaluating_them() {
    let identity = identity(
        "filament.op.integer.sub",
        "x: Int[-9223372036854775808, 9223372036854775807], y: Int[0, 0]",
        "Int[-9223372036854775808, 9223372036854775807]",
        "x - y",
    );
    for values in [[i64::MIN, 0], [i64::MAX, 0], [-1, 0]] {
        assert_eq!(
            decode_from_transcript(&identity, &transcript(&identity, &values)),
            Ok(values.to_vec())
        );
    }
}

#[trace("FR-032-AC-3")]
#[test]
fn inclusive_endpoints_and_adjacent_values_use_each_operands_range() {
    let identity = sum();
    for values in [[0, 10], [9, 20], [0, 20], [9, 10]] {
        assert_eq!(
            decode_from_transcript(&identity, &transcript(&identity, &values)),
            Ok(values.to_vec())
        );
    }
    for (values, index) in [
        ([-1, 10], 0),
        ([10, 10], 0),
        ([0, 9], 1),
        ([0, 21], 1),
        ([-1, 21], 0),
    ] {
        let error = refusal(
            &identity,
            &transcript(&identity, &values),
            "cg_scalar_witness_operand_out_of_domain",
        );
        assert_eq!(error.context, identity.arguments[index].identifier);
    }
}

#[trace("FR-032-AC-2")]
#[test]
fn harness_arity_width_and_comment_failures_are_distinct() {
    let identity = sum();
    let good = transcript(&identity, &[3, 17]);
    let wrong_harness = good.replace(
        &format!("{}::{}", identity.module_symbol, identity.harness_symbol),
        "other::harness",
    );
    refusal(
        &identity,
        &wrong_harness,
        "cg_witness_harness_identity_mismatch",
    );
    for values in [vec![], vec![3], vec![3, 17, 19]] {
        refusal(
            &identity,
            &transcript(&identity, &values),
            "kani_witness_arity_mismatch",
        );
    }
    for bytes in [
        "[3]",
        "[3, 0, 0, 0, 0, 0, 0]",
        "[3, 0, 0, 0, 0, 0, 0, 0, 0]",
    ] {
        refusal(
            &identity,
            &good.replace("[3, 0, 0, 0, 0, 0, 0, 0]", bytes),
            "kani_witness_width_mismatch",
        );
    }
    refusal(
        &identity,
        &good.replace("// 3\n", "// 4\n"),
        "kani_witness_comment_mismatch",
    );
    refusal(
        &identity,
        &good.replace("// 3\n", "// invalid\n"),
        "kani_witness_comment_mismatch",
    );
}

#[trace("FR-032-AC-2")]
#[test]
fn assertion_selection_and_malformed_blocks_use_adapter_refusals() {
    let identity = sum();
    let good = transcript(&identity, &[3, 17]);
    let cover = good.replace("`assertion`", "`cover`");
    assert_eq!(
        decode_from_transcript(&identity, &format!("{cover}\n{good}")),
        Ok(vec![3, 17])
    );
    for (text, code) in [
        ("no block".to_owned(), "kani_witness_harness_missing"),
        (cover, "kani_witness_cover_refused"),
        (
            format!("{good}\n{good}"),
            "kani_witness_multiple_assertions_refused",
        ),
        (
            good.replace("`assertion`", "`other`"),
            "kani_witness_check_kind_refused",
        ),
        (
            good.replace("/// Check for", "/// Missing"),
            "kani_witness_check_missing",
        ),
        (
            good.replace("\"scalar parity\"", "missing quote"),
            "kani_witness_check_text_missing",
        ),
        (
            good.replace("let concrete_vals", "let missing"),
            "kani_witness_concrete_vals_missing",
        ),
        (
            good.replace("];\nkani", ";\nkani"),
            "kani_witness_concrete_vals_malformed",
        ),
        (good.replace("// 3\n", ""), "kani_witness_comment_missing"),
        (
            good.replace("[3, 0, 0, 0, 0, 0, 0, 0]", "[999]"),
            "kani_witness_byte_invalid",
        ),
    ] {
        refusal(&identity, &text, code);
    }
}

#[trace("FR-032-AC-3")]
#[test]
fn typed_schema_byte_ceiling_decode_and_domain_refusals() {
    let identity = sum();
    let oversized = "x".repeat(SCALAR_PLAYBACK_BYTES + 1);
    refusal(&identity, &oversized, "cg_witness_decode_bytes_limit");
    let mut at_limit = transcript(&identity, &[3, 17]);
    at_limit.push_str(&" ".repeat(SCALAR_PLAYBACK_BYTES - at_limit.len()));
    assert_eq!(
        decode_from_transcript(&identity, &at_limit),
        Ok(vec![3, 17])
    );
    let malformed = transcript(&identity, &[-1, 17]).replace("// 17\n", "// 18\n");
    refusal(&identity, &malformed, "kani_witness_comment_mismatch");
    let mut invalid = identity.clone();
    invalid.arguments[0].minimum = 10;
    let error = refusal(
        &invalid,
        &at_limit,
        "cg_scalar_witness_schema_range_invalid",
    );
    assert_eq!(error.context, invalid.arguments[0].identifier);
}

#[trace("FR-032-AC-2")]
#[test]
fn scalar_decoder_rejects_playback_above_its_limit_after_a_loose_parse() {
    let identity = sum();
    let mut oversized = transcript(&identity, &[3, 17]);
    oversized.push_str(&" ".repeat(SCALAR_PLAYBACK_BYTES + 1 - oversized.len()));
    let playback = parse_assertion_playback(
        &oversized,
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        SCALAR_PLAYBACK_BYTES + 1,
        usize::MAX,
    )
    .expect("the output reader accepts the caller's larger limit");
    let refusal = decode_scalar_falsification(&identity, &playback)
        .expect_err("scalar decoder enforces its own smaller byte limit");
    assert_eq!(refusal.code, "cg_witness_decode_bytes_limit");
    assert_eq!(
        refusal.context,
        format!("{};bytes={SCALAR_PLAYBACK_BYTES}", identity.module_symbol)
    );
}

/// The decoder accepts the two-operand division identities of the catalog's scalar projection
/// (it only checks arity and ranges); a one-operand schema for them is an arity mismatch.
#[trace("FR-032-AC-3")]
#[test]
fn decoder_accepts_division_identities_with_their_operand_arity() {
    let valid = transcript(&sum(), &[3, 17]);
    for operation in [
        "filament.op.integer.div",
        "filament.op.integer.rem",
        "filament.op.integer.mod",
    ] {
        let mut division = sum();
        division.operation_identity = operation.to_owned();
        assert_eq!(
            decode_from_transcript(&division, &valid).expect("division decodes"),
            vec![3, 17],
            "{operation}"
        );
        let mut wrong_arity = division.clone();
        wrong_arity.arguments.pop();
        refusal(
            &wrong_arity,
            &valid,
            "cg_scalar_witness_schema_arity_mismatch",
        );
    }
}

#[trace("FR-032-AC-3")]
#[test]
fn unsupported_operator_and_invalid_persisted_schema_refuse_typed_playback() {
    let identity = sum();
    let valid = transcript(&identity, &[3, 17]);
    for operation in [
        "filament.op.boolean.implies",
        "filament.op.integer.lt",
        "filament.op.integer.eq",
        "unknown",
    ] {
        let mut unsupported = identity.clone();
        unsupported.operation_identity = operation.to_owned();
        refusal(
            &unsupported,
            &valid,
            "cg_scalar_witness_operation_unsupported",
        );
    }
    let mut wrong_arity = identity.clone();
    wrong_arity.arguments.pop();
    refusal(
        &wrong_arity,
        &valid,
        "cg_scalar_witness_schema_arity_mismatch",
    );
    let mut duplicate = identity.clone();
    duplicate.arguments[1].identifier = duplicate.arguments[0].identifier.clone();
    refusal(
        &duplicate,
        &valid,
        "cg_scalar_witness_schema_duplicate_binding",
    );
}

#[trace("FR-032-AC-3")]
#[test]
fn original_renderer_limits_are_retained_with_genuine_routed_source() {
    let harness = harness(
        "filament.op.integer.add",
        "x: Int[0, 9]",
        "Int[0, 10]",
        "x + 1",
    );
    let limits = harness
        .original_scalar_limits()
        .expect("generation retained its actual value limits");
    assert_eq!(
        limits,
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS
    );
    assert!(harness
        .rust
        .contents
        .contains("let execution_owner = (rt::Bounds::new(rt::ValueLimits {"));
    assert!(harness
        .rust
        .contents
        .contains("rt::StorageBudget::new(rt::StorageClass::Workspace,"));
    assert_eq!(
        harness
            .identity
            .arguments
            .iter()
            .map(|arg| (arg.minimum, arg.maximum))
            .collect::<Vec<_>>(),
        [(0, 9), (1, 1)]
    );
    assert!(harness
        .rust
        .contents
        .contains("exact >= i128::from(0_i64) && exact <= i128::from(10_i64)"));
}

#[trace("FR-032-AC-3")]
#[test]
fn original_limits_refuse_changed_retained_identity_source_or_record() {
    let harness = harness(
        "filament.op.integer.sub",
        "x: Int[0, 9], y: Int[0, 9]",
        "Int[-9, 9]",
        "x - y",
    );
    assert_eq!(
        harness.original_scalar_limits().unwrap(),
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS
    );
    let mut identity_changed = harness.clone();
    identity_changed.identity.arguments[0].maximum = 8;
    let mut source_changed = harness.clone();
    source_changed
        .rust
        .contents
        .push_str("\n// changed retained source");
    let mut record_changed = harness.clone();
    record_changed.record.contents.push(' ');
    for changed in [identity_changed, source_changed, record_changed] {
        assert_eq!(
            changed.original_scalar_limits(),
            Err(ScalarOriginalLimitsError::GeneratedArtifactChanged)
        );
    }
    assert_eq!(
        harness.original_scalar_limits().unwrap(),
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS
    );
}

fn guard_transcript(identity: &ScalarObligationIdentity, entries: &[(&str, &[u8])]) -> String {
    let entries = entries
        .iter()
        .map(|(comment, bytes)| format!("// {comment}\nvec!{bytes:?},\n"))
        .collect::<String>();
    format!(
        "/// Test generated for harness `{}::{}`\n/// Check for `assertion`: \"scalar parity\"\nfn playback() {{\nlet concrete_vals: Vec<Vec<u8>> = vec![\n{entries}];\nkani::concrete_playback_run(concrete_vals, harness);\n}}",
        identity.module_symbol, identity.harness_symbol,
    )
}

/// A guard input is part of the schema: a repeated identifier or an inverted integer range is
/// refused before any value is read.
#[trace("FR-032-AC-19")]
#[test]
fn a_malformed_guard_input_schema_is_refused() {
    use filament_contract_codegen::{ScalarGuardDomain, ScalarGuardInput};
    let base = sum();
    let guard = |identifier: &str, domain| ScalarGuardInput {
        identifier: identifier.to_owned(),
        parameter: base.node_id.clone(),
        domain,
    };
    let three = 3_i64.to_le_bytes();
    let seventeen = 17_i64.to_le_bytes();
    let nine = 9_i64.to_le_bytes();
    let integer = |minimum, maximum| ScalarGuardDomain::Integer { minimum, maximum };

    let mut inverted = base.clone();
    inverted.guard_inputs = vec![guard("guard_0", integer(9, 0))];
    refusal(
        &inverted,
        &guard_transcript(
            &inverted,
            &[("3", &three), ("17", &seventeen), ("9", &nine)],
        ),
        "cg_scalar_witness_schema_range_invalid",
    );

    let mut twice = base.clone();
    twice.guard_inputs = vec![
        guard("guard_0", integer(0, 9)),
        guard("guard_0", integer(0, 9)),
    ];
    let entries = [
        ("3", &three[..]),
        ("17", &seventeen[..]),
        ("9", &nine[..]),
        ("9", &nine[..]),
    ];
    refusal(
        &twice,
        &guard_transcript(&twice, &entries),
        "cg_scalar_witness_schema_duplicate_binding",
    );

    let mut shadowing = base.clone();
    shadowing.guard_inputs = vec![guard(&base.arguments[0].identifier, integer(0, 9))];
    refusal(
        &shadowing,
        &guard_transcript(
            &shadowing,
            &[("3", &three), ("17", &seventeen), ("9", &nine)],
        ),
        "cg_scalar_witness_schema_duplicate_binding",
    );
}

#[trace("FR-032-AC-19")]
#[test]
fn guard_entries_follow_the_operands_and_never_reach_the_operand_vector() {
    use filament_contract_codegen::{ScalarGuardDomain, ScalarGuardInput};
    let base = sum();
    let node = base.node_id.clone();
    let guard = |identifier: &str, domain| ScalarGuardInput {
        identifier: identifier.to_owned(),
        parameter: node.clone(),
        domain,
    };
    let mut integer = base.clone();
    integer.guard_inputs = vec![guard(
        "guard_0",
        ScalarGuardDomain::Integer {
            minimum: 0,
            maximum: 9,
        },
    )];
    let mut boolean = base.clone();
    boolean.guard_inputs = vec![guard("guard_0", ScalarGuardDomain::Boolean)];
    let three = 3_i64.to_le_bytes();
    let seventeen = 17_i64.to_le_bytes();
    let nine = 9_i64.to_le_bytes();
    let ten = 10_i64.to_le_bytes();

    let valid = guard_transcript(&integer, &[("3", &three), ("17", &seventeen), ("9", &nine)]);
    assert_eq!(decode_from_transcript(&integer, &valid), Ok(vec![3, 17]));
    let valid = guard_transcript(
        &boolean,
        &[("3", &three), ("17", &seventeen), ("true", &[1])],
    );
    assert_eq!(decode_from_transcript(&boolean, &valid), Ok(vec![3, 17]));

    refusal(
        &integer,
        &guard_transcript(&integer, &[("3", &three), ("17", &seventeen)]),
        "kani_witness_arity_mismatch",
    );
    refusal(
        &integer,
        &guard_transcript(
            &integer,
            &[("3", &three), ("17", &seventeen), ("9", &[9, 0, 0, 0])],
        ),
        "kani_witness_width_mismatch",
    );
    refusal(
        &boolean,
        &guard_transcript(
            &boolean,
            &[
                ("3", &three),
                ("17", &seventeen),
                ("1", &[1, 0, 0, 0, 0, 0, 0, 0]),
            ],
        ),
        "kani_witness_width_mismatch",
    );
    refusal(
        &boolean,
        &guard_transcript(&boolean, &[("3", &three), ("17", &seventeen), ("2", &[2])]),
        "cg_scalar_witness_guard_out_of_domain",
    );
    refusal(
        &integer,
        &guard_transcript(&integer, &[("3", &three), ("17", &seventeen), ("10", &ten)]),
        "cg_scalar_witness_guard_out_of_domain",
    );
    // An identity without guard inputs decodes as before.
    let plain = sum();
    assert_eq!(
        decode_from_transcript(&plain, &transcript(&plain, &[3, 17])),
        Ok(vec![3, 17])
    );
}
