//! Driver-owned native scalar controls: no Kani proof or backend falsification credit.
use super::scalar_playback::{
    replay_fixture, replay_fixture_guarded, replay_fixture_with_division_law,
    replay_fixture_with_extra, transcript, ReplayFixture,
};
use filament_contract_codegen::{
    CompletedScalarReplay, LockedSource, OriginalScalarContext, ReplayInputs, ScalarBuildError,
    ScalarDriverObservation, ScalarReplayPlan, WitnessDecodeLimits, SCALAR_PLAYBACK_BYTES,
};
use filament_contract_model::CheckedPackageReadLimits;
use filament_exact::{Bounds, Cancel, Integer, StorageBudget, StorageClass};
use fsl_replay::{InconclusiveCause, NativeOutcome, OperatorParityResult, ReplayLimits};
use ix_trace_rs::trace;
use std::{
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
        &fixture.emitted,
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
            stage_limits: fsl_replay::StageLimits::default(),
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
        "#[path=\"src/lib.rs\"] mod generated;\nuse filament_exact as rt;\nuse rt::ValueLimits;\nfn main() {{ let bounds = rt::Bounds::new({:?}, rt::Cancel::new()); let storage = rt::StorageBudget::new(rt::StorageClass::Workspace, u64::MAX);\n let outcome = generated::{}({arguments}, &bounds, &storage);\n match outcome {{ Ok(rt::Outcome::Completed(value)) => println!(\"completed:{{}}\", value.to_decimal_text(&bounds, &storage).expect(\"bounded integer output\").as_str()), Ok(rt::Outcome::Stopped(_)) => println!(\"incomplete\"), Err(error) => panic!(\"unexpected native oracle stop: {{error:?}}\") }} }}",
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
        NativeOutcome::Completed(Integer::from(value.parse::<i64>().unwrap()))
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

#[trace("TC-047", "TC-071", "FR-032-AC-26", "FR-057-AC-8")]
#[test]
fn division_replay_carries_the_observed_member_and_both_endpoints() {
    use filament_exact::{
        DivisionMember, IntegerInterval, Outcome, Refusal, SemanticStop, Stop, StorageBox,
    };

    let fixture = replay_fixture_with_division_law(
        "filament.op.integer.div",
        "x: Int[-8, 7], y: Int[2, 2]",
        "Int[-4, 3]",
        "x div y",
        "",
        None,
        Some(fsl_replay::DefinitionRole::IntegerDivisionFloor),
    );
    let plan = plan(&fixture, &[-7, 2]);
    let division = fixture.harness.identity.division_scalar.as_ref().unwrap();
    let lower = division.result_minimum;
    let upper = division.result_maximum;
    let refusal = |member, lower, upper| {
        let bounds = Bounds::new(plan.value_limits(), Cancel::new());
        let storage = StorageBudget::new(StorageClass::Workspace, 1 << 20);
        let interval = IntegerInterval::construct(
            Integer::from(lower),
            Integer::from(upper),
            &bounds,
            &storage,
        )
        .unwrap();
        Outcome::Stopped(Stop::Semantic(SemanticStop::Refused(
            Refusal::DivisionOutOfDomain {
                domain: StorageBox::admitted(interval, &bounds, &storage).unwrap(),
                member,
            },
        )))
    };
    for (member, lower, upper) in [
        (DivisionMember::Quotient, lower, upper),
        (DivisionMember::Remainder, lower, upper),
        (DivisionMember::Quotient, lower - 1, upper),
        (DivisionMember::Quotient, lower, upper + 1),
    ] {
        let projected = plan.project_division_observation(refusal(member, lower, upper));
        assert!(matches!(
            projected,
            NativeOutcome::DivisionOutOfDomain { domain, member: actual }
                if actual == member && domain.lower() == &Integer::from(lower)
                    && domain.upper() == &Integer::from(upper)
        ));
    }
    let observed = observe(&fixture, &plan, false);
    assert_eq!(observed.outcome, NativeOutcome::Completed(Integer::from(-4_i64)));
    let (wire, claim, limits, sent) = plan.complete(observed).unwrap().request();
    let report = fsl_replay::replay_operator_parity(
        wire,
        &crate::empty_model_packages(),
        claim,
        limits,
        &Cancel::new(),
    );
    assert!(matches!(report.result(), OperatorParityResult::Agrees { .. }));
    assert!(matches!(
        CompletedScalarReplay::settlement(sent, Some(report)).unwrap(),
        fsl_replay::TerminalValue::Inconclusive(_)
    ));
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
    let (wire, claim, limits, verified) = completed.request();
    let report = fsl_replay::replay_operator_parity(
        wire,
        &crate::empty_model_packages(),
        claim,
        limits,
        &Cancel::new(),
    );
    assert!(
        matches!(report.result(), OperatorParityResult::Agrees { .. }),
        "real FSL result: {:?}",
        report.result()
    );
    let terminal = CompletedScalarReplay::settlement(verified, Some(report)).unwrap();
    assert!(matches!(
        terminal,
        fsl_replay::TerminalValue::Inconclusive(InconclusiveCause::ScalarAgrees(_))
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
    let completed = original.complete(observation).unwrap();
    let (wire, claim, limits, verified) = completed.request();
    let report = fsl_replay::replay_operator_parity(
        wire,
        &crate::empty_model_packages(),
        claim,
        limits,
        &Cancel::new(),
    );
    assert!(matches!(
        report.result(),
        OperatorParityResult::Agrees { .. }
    ));
    assert!(CompletedScalarReplay::settlement(verified, Some(report)).is_ok());
    // Mutate independently retained actual driver records after a real run.
    // These are adverse assertions, never claimed as fresh executions.
    for changed in 0..8 {
        let original = plan(&fixture, &[2, 4]);
        let mut bad = observe(&fixture, &original, false);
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
            matches!(original.complete(bad), Err(ScalarBuildError::Observation)),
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
