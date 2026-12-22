//! Driver-owned native scalar controls: no Kani proof or backend falsification credit.
use super::scalar_playback::{
    ReplayFixture, replay_fixture, replay_fixture_guarded, replay_fixture_with_extra, transcript,
};
use filament_contract_codegen::{
    LockedSource, OriginalScalarContext, ReplayInputs, SCALAR_PLAYBACK_BYTES, ScalarBuildError,
    ScalarDriverObservation, ScalarReplayPlan, ScalarSentRequest, WitnessDecodeLimits,
};
use filament_contract_model::CheckedPackageReadLimits;
use filament_exact::{Bounds, Cancel, Integer, IntegerInterval, StorageBudget, StorageClass};
use fsl_replay::{NativeOutcome, OperatorParityResult, ReplayLimits};
use ix_trace_rs::trace;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Run `command` to completion, killing it when `limit` expires (portable replacement for `timeout`).
fn output_with_deadline(command: &mut Command, limit: Duration) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || {
        let mut buffer = Vec::new();
        std::io::Read::read_to_end(&mut stdout, &mut buffer).unwrap();
        buffer
    });
    let err = thread::spawn(move || {
        let mut buffer = Vec::new();
        std::io::Read::read_to_end(&mut stderr, &mut buffer).unwrap();
        buffer
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("command exceeded its {limit:?} deadline");
        }
        thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

fn source(fixture: &ReplayFixture) -> LockedSource {
    LockedSource {
        authority: "test".to_owned(),
        identity: "scalar-playback.native".to_owned(),
        bytes: fixture.source.as_bytes().to_vec(),
    }
}
pub(super) fn context(fixture: &ReplayFixture) -> OriginalScalarContext {
    context_with_cancel(fixture, Cancel::new())
}

pub(super) fn context_with_cancel(
    fixture: &ReplayFixture,
    cancel: Cancel,
) -> OriginalScalarContext {
    let source = source(fixture);
    OriginalScalarContext::new(
        fixture.checked.clone(),
        fixture.raw_package.clone(),
        &source,
        ReplayInputs {
            clocks: Default::default(),
            decode_limits: WitnessDecodeLimits {
                bytes: SCALAR_PLAYBACK_BYTES,
                values: 2,
            },
            package_name: "scalar-playback".to_owned(),
            invocation: crate::test_invocation_ref(),
            function_observation: Some(crate::function_source_observation(
                &crate::test_invocation_ref(),
                filament_semantic_value::value_path::ObservationIdentity {
                    authority: "agent-ix".to_owned(),
                    identity: "test:pre-snapshot".to_owned(),
                },
            )),
            source: source.clone(),
            dependencies: vec![],
            bounds: std::sync::Arc::new(Bounds::new(
                fixture.harness.original_scalar_limits().unwrap(),
                cancel,
            )),
            storage: std::sync::Arc::new(StorageBudget::new(StorageClass::Workspace, u64::MAX)),
            stage_limits: BTreeMap::new(),
            supplied_limits: None,
            declared_domains: vec![],
            replay_limits: ReplayLimits::default(),
        },
        "subject",
        CheckedPackageReadLimits::bounded(),
    )
    .expect("original source context")
}
pub(super) fn plan(fixture: &ReplayFixture, values: &[i64]) -> ScalarReplayPlan {
    context(fixture)
        .plan(
            &fixture.harness,
            &fixture.harness.identity,
            fixture
                .harness
                .scalar_replay_body()
                .expect("actual admitted positional body"),
            &fixture.artifacts,
            &transcript(&fixture.harness.identity, values),
        )
        .expect("original scalar plan")
}

// This is a driver, outside CG's builder. It stages the retained bytes, compiles
// the actual staged oracle, executes it at the decoded vector and retained limits,
// then independently reads back every original staged path. No expected outcome
// is supplied to this helper, and mutation is never overwritten by regeneration.
pub(super) fn observe(
    fixture: &ReplayFixture,
    plan: &ScalarReplayPlan,
    mutate: bool,
) -> ScalarDriverObservation {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let scratch = super::native_driver_artifacts::Scratch::create(&target, "ir1184-native");
    for (path, bytes) in plan.staged_entries() {
        let destination = scratch.0.join(path);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(destination, bytes).unwrap();
    }
    if mutate {
        let path = scratch.0.join("src/lib.rs");
        let original = fs::read_to_string(&path).unwrap();
        let changed = original.replace(
            "rt::IntegerArithmetic::Add",
            "rt::IntegerArithmetic::Subtract",
        );
        assert_ne!(changed, original, "kill a real generated arithmetic body");
        fs::write(path, changed).unwrap();
    }
    let exact = super::native_driver_artifacts::dependency("filament_exact");
    let arguments = plan
        .operands()
        .iter()
        .map(|value| format!("&rt::Integer::from({value}_i64)"))
        .collect::<Vec<_>>()
        .join(", ");
    let main = format!(
        "#[path=\"src/lib.rs\"] mod generated;\nuse filament_exact as rt;\nfn main() {{ let bounds = rt::Bounds::new({:?}, rt::Cancel::new()); let storage = rt::StorageBudget::new(rt::StorageClass::Workspace, u64::MAX);\n let outcome = generated::{}({arguments}, &bounds, &storage);\n match outcome {{ rt::Outcome::Completed(value) => println!(\"completed:{{value}}\"), rt::Outcome::Refused(rt::Refusal::IntegerOutOfDomain {{..}}) => println!(\"out_of_range\"), rt::Outcome::Undefined(_) => println!(\"undefined\"), rt::Outcome::Stopped(_) => println!(\"incomplete\"), other => panic!(\"unexpected native outcome: {{other:?}}\") }} }}",
        plan.value_limits(),
        fixture.harness.identity.oracle_symbol
    );
    fs::write(scratch.0.join("driver.rs"), main).unwrap();
    let binary = scratch.0.join("driver");
    let mut compiler = Command::new("rustc");
    super::native_driver_artifacts::compiler(&mut compiler);
    let compile = compiler
        .args(["--edition=2021", "--cap-lints=allow"])
        .arg(scratch.0.join("driver.rs"))
        .arg("--extern")
        .arg(format!("filament_exact={}", exact.display()))
        .arg("-o")
        .arg(&binary);
    for path in super::native_driver_artifacts::dependency_search_paths() {
        compile
            .arg("-L")
            .arg(format!("dependency={}", path.display()));
    }
    let compile = output_with_deadline(compile, Duration::from_secs(120));
    assert!(
        compile.status.success(),
        "compile the original staged artifact: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let execution = output_with_deadline(&mut Command::new(&binary), Duration::from_secs(30));
    assert!(
        execution.status.success(),
        "native execution: {}",
        String::from_utf8_lossy(&execution.stderr)
    );
    let output = String::from_utf8(execution.stdout).unwrap();
    let outcome = if let Some(value) = output.trim().strip_prefix("completed:") {
        NativeOutcome::Completed(value.parse::<Integer>().unwrap())
    } else {
        match output.trim() {
            "out_of_range" => NativeOutcome::RefusedOutOfRange,
            "undefined" => NativeOutcome::Undefined,
            "incomplete" => NativeOutcome::Incomplete,
            other => panic!("unknown actual driver output: {other}"),
        }
    };
    ScalarDriverObservation {
        staged_entries: plan
            .staged_entries()
            .iter()
            .map(|(path, _)| (path.clone(), fs::read(scratch.0.join(path)).unwrap()))
            .collect(),
        identity: fixture.harness.identity.clone(),
        harness: filament_contract_codegen::Artifact::new(
            fixture.harness.rust.path.clone(),
            fs::read_to_string(scratch.0.join("src/lib.rs")).unwrap(),
        ),
        record: filament_contract_codegen::Artifact::new(
            fixture.harness.record.path.clone(),
            fs::read_to_string(scratch.0.join(&fixture.harness.record.path)).unwrap(),
        ),
        operands: plan.operands().to_vec(),
        value_limits: plan.value_limits(),
        source: source(fixture),
        package: fixture.checked.clone(),
        outcome,
    }
}

#[trace(
    "TC-047",
    "FR-032-AC-1",
    "FR-032-AC-4",
    "FR-032-AC-15",
    "FR-032-AC-16",
    "FR-032-AC-17",
    "FR-032-AC-18"
)]
#[test]
fn original_scalar_driver_executes_independent_repeated_draws_and_binds_real_qsl() {
    let fixture = replay_fixture(
        "filament.op.integer.add",
        "x: Int[0, 9]",
        "Int[0, 18]",
        "x + x",
    );
    let body = fixture.harness.scalar_replay_body().unwrap();
    let admitted = fixture.checked.resolved_graph().nodes.iter().find(|node| matches!(&node.body, filament_contract_model::CheckedTerm::Application { operation, .. } if operation.identity() == Some("filament.op.integer.add"))).unwrap();
    assert_eq!(
        body.node, admitted.node_id,
        "CG retains the actual admitted application"
    );
    assert_eq!(
        body.operands,
        fixture
            .checked
            .scalar_application_operands(&admitted.node_id, &body.occurrence)
            .unwrap(),
        "complete positional body comes independently from the IR reader"
    );
    assert_eq!(body.operands.len(), 2);
    assert_eq!(
        body.operands[0].child, body.operands[1].child,
        "two draws of the same parameter, never deduplicated"
    );
    assert!(fixture.harness.record.contents.contains("operator_parity"));
    let original = plan(&fixture, &[2, 4]);
    assert_eq!(original.operands(), [2, 4]);
    let observation = observe(&fixture, &original, false);
    assert_eq!(
        observation.outcome,
        NativeOutcome::Completed(Integer::from(6_i64))
    );
    let completed = original.complete(observation).unwrap();
    let (wire, claim, limits, _verified) = completed.request();
    let sent = ScalarSentRequest {
        wire: wire.clone(),
        claim: claim.clone(),
        replay_limits: limits,
    };
    let report = fsl_replay::replay_operator_parity(
        wire.clone(),
        &crate::empty_model_packages(),
        claim.clone(),
        limits,
        &mut crate::test_output_owner(),
    );
    assert!(
        matches!(report.result(), OperatorParityResult::Agrees { .. }),
        "real FSL result: {:?}",
        report.result()
    );
    assert!(matches!(
        completed
            .settlement(&sent, Some(&report))
            .unwrap(),
        filament_contract_codegen::ScalarSettlement::Parity(result) if std::ptr::eq(result, report.result())
    ));

    // Both are otherwise genuine membership-valid FSL claims. Structural
    // identity alone cannot authenticate the original range or opaque kind.
    let mut range = claim.clone();
    let fsl_replay::ScalarOperation::Add { left, .. } = &mut range.operation else {
        panic!("addition")
    };
    left.range = IntegerInterval::spanning(Integer::from(0_i64), Integer::from(8_i64));
    let range_report = fsl_replay::replay_operator_parity(
        wire.clone(),
        &crate::empty_model_packages(),
        range,
        limits,
        &mut crate::test_output_owner(),
    );
    assert!(matches!(
        range_report.result(),
        OperatorParityResult::Agrees { .. }
    ));
    assert!(matches!(
        completed.settlement(&sent, Some(&range_report)),
        Err(ScalarBuildError::Report)
    ));
    let mut kind = claim.clone();
    kind.obligation_kind = "other_opaque_kind".to_owned();
    let kind_report = fsl_replay::replay_operator_parity(
        wire.clone(),
        &crate::empty_model_packages(),
        kind,
        limits,
        &mut crate::test_output_owner(),
    );
    assert!(matches!(
        kind_report.result(),
        OperatorParityResult::Agrees { .. }
    ));
    assert!(matches!(
        completed.settlement(&sent, Some(&kind_report)),
        Err(ScalarBuildError::Report)
    ));

    let mut changed = body.clone();
    changed.operands[0].range.upper -= 1;
    assert!(matches!(
        context(&fixture).plan(
            &fixture.harness,
            &fixture.harness.identity,
            &changed,
            &fixture.artifacts,
            &transcript(&fixture.harness.identity, &[2, 4])
        ),
        Err(ScalarBuildError::BodyMismatch)
    ));
    let mutant_plan = plan(&fixture, &[4, 2]);
    let mutant = observe(&fixture, &mutant_plan, true);
    assert_ne!(
        mutant.outcome,
        NativeOutcome::Completed(Integer::from(6_i64)),
        "the actual compiled mutant changed the arithmetic"
    );
    assert!(matches!(
        mutant_plan.complete(mutant),
        Err(ScalarBuildError::Observation)
    ));
}

#[trace(
    "TC-047",
    "FR-032-AC-4",
    "FR-032-AC-6",
    "FR-032-AC-15",
    "FR-032-AC-17",
    "FR-032-AC-18"
)]
#[test]
fn scalar_actual_sent_context_and_every_driver_tie_are_independently_checked() {
    let fixture = replay_fixture_with_extra(
        "filament.op.integer.add",
        "x: Int[0, 9]",
        "Int[0, 18]",
        "x + x",
        "function elsewhere using v(): Int[0, 18] pure { 0 }\n",
    );
    let original = plan(&fixture, &[2, 4]);
    let observation = observe(&fixture, &original, false);
    let completed = original.complete(observation.clone()).unwrap();
    let (wire, claim, limits, _verified) = completed.request();
    let invocation = crate::test_invocation_ref();
    let source_observation = crate::function_source_observation(
        &invocation,
        filament_semantic_value::value_path::ObservationIdentity {
            authority: "agent-ix".to_owned(),
            identity: "test:pre-snapshot".to_owned(),
        },
    );
    let selected_pre = fsl_semantics::model::observation::function_source_pre_reference(
        &source_observation.invocation_document,
        &invocation,
        Default::default(),
    )
    .expect("FSL admits the source invocation identity");
    fsl_semantics::model::observation::check_function_source_observation(
        &source_observation.pre_snapshot_document,
        &selected_pre,
        &invocation,
        &source_observation.identity,
        Default::default(),
    )
    .expect("FSL admits the source observation identity");
    let report = fsl_replay::replay_operator_parity(
        wire.clone(),
        &crate::empty_model_packages(),
        claim.clone(),
        limits,
        &mut crate::test_output_owner(),
    );
    assert!(
        matches!(report.result(), OperatorParityResult::Agrees { .. }),
        "unexpected operator parity result: {:?}",
        report.result()
    );
    let sent = ScalarSentRequest {
        wire: wire.clone(),
        claim: claim.clone(),
        replay_limits: limits,
    };
    assert!(
        completed.settlement(&sent, None).is_err(),
        "absent report supplies no settlement"
    );
    let mut other_wire = wire.clone();
    other_wire.replay_target = fsl_replay::RequestTargetWire::function(
        fsl_replay::QualifiedName::new(vec![fsl_replay::Identifier::new("elsewhere").unwrap()])
            .unwrap(),
        fsl_replay::OccurrenceKey::new(claim.node.clone(), claim.occurrence.clone()),
    );
    let other_sent = ScalarSentRequest {
        wire: other_wire.clone(),
        claim: claim.clone(),
        replay_limits: limits,
    };
    let other_report = fsl_replay::replay_operator_parity(
        other_wire,
        &crate::empty_model_packages(),
        claim.clone(),
        limits,
        &mut crate::test_output_owner(),
    );
    assert_eq!(
        other_report.claim(),
        report.claim(),
        "the actual equal-claim/different-function report exposes why claim equality is insufficient"
    );
    assert!(matches!(
        completed.settlement(&other_sent, Some(&other_report),),
        Err(ScalarBuildError::SentContext)
    ));
    let smaller_limits = limits.with_input_bytes(limits.input_bytes - 1);
    let changed_budget_report = fsl_replay::replay_operator_parity(
        wire.clone(),
        &crate::empty_model_packages(),
        claim.clone(),
        smaller_limits,
        &mut crate::test_output_owner(),
    );
    let changed_budget = ScalarSentRequest {
        wire: wire.clone(),
        claim: claim.clone(),
        replay_limits: smaller_limits,
    };
    assert_eq!(changed_budget_report.claim(), report.claim());
    assert!(matches!(
        completed.settlement(&changed_budget, Some(&changed_budget_report),),
        Err(ScalarBuildError::SentContext)
    ));
    let mut changed_bytes = wire.clone();
    changed_bytes.byte_provision[0].2.push(b' ');
    let changed_bytes_report = fsl_replay::replay_operator_parity(
        changed_bytes.clone(),
        &crate::empty_model_packages(),
        claim.clone(),
        limits,
        &mut crate::test_output_owner(),
    );
    assert_eq!(changed_bytes_report.claim(), report.claim());
    assert!(matches!(
        completed.settlement(
            &ScalarSentRequest {
                wire: changed_bytes,
                claim: claim.clone(),
                replay_limits: limits
            },
            Some(&changed_bytes_report),
        ),
        Err(ScalarBuildError::SentContext)
    ));

    // Genuine facade reports over counterfactual claims exercise every outcome
    // class. These mutations are binding negatives, never fresh native executions.
    for member in 0..7 {
        let mut changed = claim.clone();
        match member {
            0 => changed.generated = NativeOutcome::Completed(Integer::from(7_i64)),
            1 => changed.generated = NativeOutcome::Incomplete,
            2 => changed.generated = NativeOutcome::ExecutionFault,
            3 => {
                let fsl_replay::ScalarOperation::Add { left, .. } = &mut changed.operation else {
                    panic!("addition")
                };
                left.value = 10;
            }
            4 => changed.limits.integer_bits = 0,
            5 => {
                changed.occurrence = fsl_replay::Origin::new(
                    fsl_replay::Role::new("expression"),
                    claim.occurrence.ordinal() + 1,
                )
            }
            6 => {
                changed.result_range =
                    IntegerInterval::spanning(Integer::from(0_i64), Integer::from(5_i64))
            }
            _ => unreachable!(),
        }
        let actual = ScalarSentRequest {
            wire: wire.clone(),
            claim: changed.clone(),
            replay_limits: limits,
        };
        let changed_report = fsl_replay::replay_operator_parity(
            wire.clone(),
            &crate::empty_model_packages(),
            changed,
            limits,
            &mut crate::test_output_owner(),
        );
        match member {
            0 => assert!(matches!(
                changed_report.result(),
                OperatorParityResult::Diverged { .. }
            )),
            1 | 2 => assert!(matches!(
                changed_report.result(),
                OperatorParityResult::GeneratedFault(_)
            )),
            3 => assert!(matches!(
                changed_report.result(),
                OperatorParityResult::RefusedInput(_)
            )),
            4 => assert!(matches!(
                changed_report.result(),
                OperatorParityResult::Incomplete(_)
            )),
            5 => assert!(matches!(
                changed_report.result(),
                OperatorParityResult::Refused(_)
            )),
            _ => {}
        }
        assert!(
            matches!(
                completed.settlement(&actual, Some(&changed_report),),
                Err(ScalarBuildError::Report)
            ),
            "full actual-sent/report member {member}"
        );
    }

    // Mutate independently retained actual driver records after a real run.
    // These are adverse assertions, never claimed as fresh executions.
    for changed in 0..8 {
        let mut bad = observation.clone();
        match changed {
            0 => bad.staged_entries[0].1.push(0),
            1 => bad.identity.oracle_symbol.push_str("_other"),
            2 => bad.harness.contents.push(' '),
            3 => bad.record.contents.push(' '),
            4 => bad.operands.swap(0, 1),
            5 => bad.value_limits.integer_bits -= 1,
            6 => bad.source.bytes.push(b' '),
            7 => bad.source.identity.push_str("-other"),
            _ => unreachable!(),
        }
        assert!(
            matches!(
                plan(&fixture, &[2, 4]).complete(bad),
                Err(ScalarBuildError::Observation)
            ),
            "driver tie {changed}"
        );
    }
    for member in 0..3 {
        let mut identity = fixture.harness.identity.clone();
        match member {
            0 => identity.node_id.package = "other-package".into(),
            1 => identity
                .node_id
                .path
                .push(filament_contract_model::CheckedNodePathSegment::Name(
                    "other-path".into(),
                )),
            2 => identity.node_id.ordinal += 1,
            _ => unreachable!(),
        }
        assert!(
            matches!(
                context(&fixture).plan(
                    &fixture.harness,
                    &identity,
                    fixture.harness.scalar_replay_body().unwrap(),
                    &fixture.artifacts,
                    &transcript(&fixture.harness.identity, &[2, 4])
                ),
                Err(ScalarBuildError::BodyMismatch)
            ),
            "structural member {member}"
        );
    }
    let mut changed_artifacts = fixture.artifacts.clone();
    changed_artifacts[0].contents.push(' ');
    assert!(matches!(
        context(&fixture).plan(
            &fixture.harness,
            &fixture.harness.identity,
            fixture.harness.scalar_replay_body().unwrap(),
            &changed_artifacts,
            &transcript(&fixture.harness.identity, &[2, 4])
        ),
        Err(ScalarBuildError::Artifacts)
    ));
    assert!(matches!(
        completed
            .settlement(&sent, Some(&report))
            .unwrap(),
        filament_contract_codegen::ScalarSettlement::Parity(result) if std::ptr::eq(result, report.result())
    ));
}

fn plan_error(fixture: &ReplayFixture, values: &[i64]) -> ScalarBuildError {
    context(fixture)
        .plan(
            &fixture.harness,
            &fixture.harness.identity,
            fixture
                .harness
                .scalar_replay_body()
                .expect("a guarded harness retains the admitted replay body"),
            &fixture.artifacts,
            &transcript(&fixture.harness.identity, values),
        )
        .expect_err("the playback is refused")
}

fn playback_code(error: &ScalarBuildError) -> &str {
    match error {
        ScalarBuildError::Playback(failure) => failure.code.as_str(),
        other => panic!("expected a playback refusal, got {other:?}"),
    }
}

/// A harness narrowed by its guard keeps the admitted replay body, so a witness inside the
/// narrowed range reaches the parity plan and one outside it is refused.
#[trace("FR-032-AC-19", "FR-022-AC-33", "TC-047")]
#[test]
fn a_narrowed_guarded_harness_plans_witnesses_inside_its_narrowed_range() {
    let fixture = replay_fixture_guarded(
        "filament.op.integer.add",
        "x: Int[0, 9]",
        "Int[0, 200]",
        "if x > 5 then x + 100 else 0",
        "",
        Some(("filament.op.integer.gt", true)),
    );
    let arguments = fixture
        .harness
        .identity
        .arguments
        .iter()
        .map(|argument| (argument.minimum, argument.maximum))
        .collect::<Vec<_>>();
    assert_eq!(arguments, [(6, 9), (100, 100)]);
    let planned = plan(&fixture, &[6, 100]);
    assert_eq!(planned.operands(), [6_i64, 100]);
    assert_eq!(
        playback_code(&plan_error(&fixture, &[5, 100])),
        "cg_scalar_witness_operand_out_of_domain"
    );
}

/// The builder reads the guard inputs of a real guarded harness: its playback holds the operands
/// and then the guard input, which never becomes an operand of the parity plan.
#[trace("FR-032-AC-19", "FR-022-AC-33", "TC-047")]
#[test]
fn a_guard_input_playback_plans_through_the_builder() {
    let fixture = replay_fixture_guarded(
        "filament.op.integer.add",
        "x: Int[0, 9], y: Int[0, 9]",
        "Int[0, 200]",
        "if x < y then x + 100 else 0",
        "",
        Some(("filament.op.integer.lt", true)),
    );
    assert_eq!(fixture.harness.identity.guard_inputs.len(), 1);
    let planned = plan(&fixture, &[3, 100, 9]);
    assert_eq!(planned.operands(), [3_i64, 100]);
    assert_eq!(
        playback_code(&plan_error(&fixture, &[3, 100])),
        "kani_witness_arity_mismatch"
    );
    assert_eq!(
        playback_code(&plan_error(&fixture, &[3, 100, 10])),
        "cg_scalar_witness_guard_out_of_domain"
    );
}
