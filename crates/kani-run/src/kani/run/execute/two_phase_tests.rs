//! The two-phase run (FR-017-AC-5, FR-017-AC-63, FR-017-AC-21, FR-028-AC-23): launcher stand-ins
//! answer a launch whose vector holds `concrete-playback` (the witness phase) differently from
//! every other launch (the proof phase).

use crate::kani::run::versions::{
    KaniVersionCheckFailure, PINNED_CBMC_VERSION, PINNED_KANI_VERSION, select_version,
};
use ix_trace_rs::trace;

use super::{
    batch_tests::{FAILED, StandIn, T, block, entry, member, memory_member},
    *,
};
use crate::kani::{
    generate::caller_text::{
        CALLER_TEXT_PAYLOAD_CLASS, CallerTextHarness, generate_caller_text_kani_harness,
    },
    identity::StateFrameHarness,
    test_support::{COVER_OK, PASSED, batch_report, write_launcher},
};

const UNWIND: (&str, &str, &str) = ("Failure", "unwind", "10");

/// A report of `harness` whose checks are `(status, category, line)`.
fn report_at(harness: &str, status: &str, checks: &[(&str, &str, &str)]) -> Vec<u8> {
    let checks: Vec<_> = checks
        .iter()
        .enumerate()
        .map(|(index, (status, category, line))| {
            serde_json::json!({
                "id": index + 1,
                "status": status,
                "category": category,
                "location": { "file": "src/lib.rs", "line": line, "column": "5" },
            })
        })
        .collect();
    let result = serde_json::json!({ "harness_id": harness, "status": status, "checks": checks });
    serde_json::to_vec(&serde_json::json!({
        "metadata": { "version": "1.0" },
        "verification_results": { "results": [result] }
    }))
    .unwrap()
}

/// One check of a report: status, category and line.
type Check = (&'static str, &'static str, &'static str);

const FAIL_10: (&str, &str, &str) = ("Failure", "assertion", "10");
const COVER: (&str, &str, &str) = ("Satisfied", "cover", "11");

/// Shell that answers one launch with `report` (when given), `console` and exit status `exit`.
fn answer(
    stand_in: &StandIn,
    tag: &str,
    report: Option<&[u8]>,
    console: &str,
    exit: i32,
) -> String {
    let mut body = String::new();
    if let Some(report) = report {
        let exported = stand_in.directory.join(format!("{tag}-report.json"));
        fs::write(&exported, report).unwrap();
        body.push_str(&format!("cp '{}' \"$last\"\n", exported.display()));
    }
    let printed = stand_in.directory.join(format!("{tag}-console"));
    fs::write(&printed, console).unwrap();
    body.push_str(&format!("cat '{}'\nexit {exit}\n", printed.display()));
    body
}

/// A stand-in whose proof launch fails `FAIL_10` of `a::check` and whose witness launch answers
/// with `witness_report` and `console`.
fn failing_then(
    name: &str,
    proof_checks: &[(&str, &str, &str)],
    witness: (Option<&[u8]>, &str, i32),
) -> StandIn {
    let proof = report_at("a::check", "Failure", proof_checks);
    let stand_in = StandIn::scaffold(name);
    let proof = answer(&stand_in, "proof", Some(&proof), "", 1);
    let witness = answer(&stand_in, "witness", witness.0, witness.1, witness.2);
    stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    stand_in
}

fn run(stand_in: &StandIn, harness: &StateFrameHarness) -> KaniExecutionEvidence {
    execute_kani_obligation(&stand_in.request(harness, harness.identity.ceilings.wall_clock))
        .unwrap()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn literal_proof() -> Vec<String> {
    strings(&[
        "-Z",
        "function-contracts",
        "--harness",
        "a::check",
        "--exact",
        "--unwind",
        "4",
        "--solver",
        "cadical",
        "--output-format",
        "regular",
    ])
}

fn literal_witness() -> Vec<String> {
    strings(&[
        "-Z",
        "function-contracts",
        "-Z",
        "concrete-playback",
        "--harness",
        "a::check",
        "--exact",
        "--unwind",
        "4",
        "--solver",
        "cadical",
        "--output-format",
        "regular",
        "--concrete-playback",
        "print",
    ])
}

/// The options of a recorded launch: after `kani`, before the report export.
fn options_of(call: &[String]) -> &[String] {
    &call[1..call.len() - 4]
}

fn has_playback(call: &[String]) -> bool {
    call.iter()
        .any(|argument| argument.contains("concrete-playback"))
}

fn disagreed() -> KaniRunOutcome {
    KaniRunOutcome::Inconclusive {
        reason: KaniInconclusiveReason::WitnessDisagreed,
    }
}

fn inconclusive(reason: KaniInconclusiveReason) -> KaniRunOutcome {
    KaniRunOutcome::Inconclusive { reason }
}

fn caller_text_harness(maximum: u64) -> CallerTextHarness {
    let minimum = u64::from(maximum == 1);
    let text_type =
        filament_exact::TextType::new(minimum, maximum, filament_exact::TextProfile::Nfc).unwrap();
    generate_caller_text_kani_harness(text_type, CALLER_TEXT_PAYLOAD_CLASS).unwrap()
}

fn caller_text_request<'a>(
    stand_in: &'a StandIn,
    harness: &'a CallerTextHarness,
) -> KaniExecutionRequest<'a> {
    KaniExecutionRequest {
        cancel: &stand_in.cancel,
        installation: &stand_in.installation,
        harness: harness.into(),
        crate_directory: &stand_in.crate_directory,
        target_directory: &stand_in.target_directory,
        home_directory: None,
    }
}

#[test]
#[trace("FR-017-AC-26", "TC-050")]
fn caller_text_single_binds_identity_assertion_cover_and_source() {
    let harness = caller_text_harness(8);
    let identity = harness.identity();
    let source = &harness.rust().contents;
    let library = format!("// prefix before the generated module\n{source}");
    let sites = bound_caller_text_checks(&library, source).unwrap();
    let assertion = sites.assertion.to_string();
    let cover = sites.cover.to_string();
    let wrong_line = (sites.cover + 1).to_string();
    let passed = ("Success", "assertion", assertion.as_str());
    let covered = ("Satisfied", "cover", cover.as_str());
    let report = report_at(&identity.harness_path, "Success", &[passed, covered]);
    let stand_in = StandIn::replaying("caller-text-single", Some(&report), "", 0);
    let library_path = stand_in.crate_directory.join("src/lib.rs");
    fs::write(&library_path, &library).unwrap();
    let request = caller_text_request(&stand_in, &harness);
    let evidence = execute_kani_obligation(&request).unwrap();
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    assert_eq!(evidence.caller_text.as_ref(), Some(identity));
    assert_eq!(evidence.kind, None);
    assert_eq!(evidence.symbolic_arguments.len(), 3);
    let wire = serde_json::to_value(&evidence).unwrap();
    assert_eq!(wire["selectedHarnessPath"], identity.harness_path.as_str());
    assert_eq!(wire["callerText"]["profile"], "nfc");
    assert_eq!(wire["callerText"]["bounds"], serde_json::json!([0, 8]));
    assert_eq!(
        wire["callerText"]["payloadClass"],
        CALLER_TEXT_PAYLOAD_CLASS
    );
    assert!(wire["kind"].is_null());
    assert_eq!(options_of(&stand_in.calls()[0]), identity.options);

    let check_sites = require_in_crate(&request).unwrap();
    let finish = |report| {
        finish_single(
            &request,
            Vec::new(),
            LaunchOutcome::Completed {
                exited_successfully: true,
                exit_code: Some(0),
                terminating_signal: None,
                streams: CapturedStreams::default(),
            },
            Some(report),
            &check_sites,
        )
    };
    let reports = [
        (
            [passed, ("Unsatisfiable", "cover", cover.as_str())],
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 0,
                total: 1,
            },
        ),
        (
            [passed, ("Satisfied", "cover", wrong_line.as_str())],
            inconclusive(KaniInconclusiveReason::MissingCoverSummary),
        ),
        (
            [("Success", "assertion", wrong_line.as_str()), covered],
            inconclusive(KaniInconclusiveReason::VacuousProof),
        ),
    ];
    for (checks, expected) in reports {
        assert_eq!(
            finish(report_at(&identity.harness_path, "Success", &checks))
                .unwrap()
                .outcome,
            expected
        );
    }
    assert_eq!(
        finish(report_at(&identity.harness_path, "Success", &[passed]))
            .unwrap()
            .outcome,
        inconclusive(KaniInconclusiveReason::MissingCoverSummary)
    );
    let (_, function) = identity.harness_path.rsplit_once("::").unwrap();
    assert!(matches!(
        finish(report_at(
            &format!("foreign::{function}"),
            "Success",
            &[passed, covered]
        )),
        Err(KaniExecutionRefusal::Report(
            KaniReportRefusal::HarnessUnrequested { .. }
        ))
    ));
    assert!(matches!(
        finish(b"{".to_vec()),
        Err(KaniExecutionRefusal::Report(_))
    ));

    fs::write(&library_path, source.repeat(2)).unwrap();
    assert!(matches!(
        execute_kani_obligation(&request),
        Err(KaniExecutionRefusal::HarnessProvenanceMismatch { .. })
    ));
    fs::write(&library_path, "pub fn unrelated() {}\n").unwrap();
    assert!(matches!(
        execute_kani_obligation(&request),
        Err(KaniExecutionRefusal::HarnessNotInCrate { .. })
    ));
    assert_eq!(stand_in.calls().len(), 1);
    let absent = StandIn::scaffold("caller-text-missing-launcher");
    fs::write(absent.crate_directory.join("src/lib.rs"), source).unwrap();
    assert!(matches!(
        execute_kani_obligation(&caller_text_request(&absent, &harness)),
        Err(KaniExecutionRefusal::ToolUnavailableBeforeAdmission(_))
    ));
}

fn caller_text_console(
    heading: &str,
    original_harness: &str,
    callee: &str,
    message: &str,
) -> String {
    format!(
        "Concrete playback unit test for `{heading}`:\n```\n\
         /// Test generated for harness `{original_harness}`\n\
         /// Check for `assertion`: \"\"{message}\"\"\n\n\
         #[test]\nfn playback() {{\n\
         let concrete_vals: Vec<Vec<u8>> = vec![\n\
         // 2\nvec![2, 0, 0, 0, 0, 0, 0, 0],\n\
         // 0\nvec![0, 0, 0, 0, 0, 0, 0, 0],\n\
         // 0\nvec![0, 0, 0, 0, 0, 0, 0, 0],\n\
         ];\nkani::concrete_playback_run(concrete_vals, {callee});\n}}\n```\n"
    )
}

#[test]
#[trace("FR-017-AC-26", "TC-050")]
fn caller_text_playback_checks_the_invoked_function() {
    use crate::kani::output::playback::select_counterexample;

    let selection = "caller_text_nfc_1_1::admit_nfc_1_1";
    for (symbol, expected) in [("admit_nfc_1_1", true), ("admit_nfc_0_8", false)] {
        let console = caller_text_console(selection, selection, symbol, CALLER_TEXT_ASSERTION);
        let selected = select_counterexample(&console, Some(selection)).unwrap();
        assert_eq!(
            caller_text_playback_matches(selected.test(), selection),
            expected
        );
    }
}

#[test]
#[trace("FR-017-AC-26", "TC-050")]
fn caller_text_batch_holds_failed_member_for_its_own_playback() {
    let correct = caller_text_harness(8);
    let mutant = caller_text_harness(1).wrong_admission_for_test();
    let correct_path = &correct.identity().harness_path;
    let mutant_path = &mutant.identity().harness_path;
    let (_, correct_callee) = correct_path.rsplit_once("::").unwrap();
    let (_, mutant_callee) = mutant_path.rsplit_once("::").unwrap();
    let library = format!("{}\n{}", correct.rust().contents, mutant.rust().contents);
    let report = |harness: &CallerTextHarness, status, assertion| {
        let source = &harness.rust().contents;
        let sites = bound_caller_text_checks(&library, source).unwrap();
        report_at(
            &harness.identity().harness_path,
            status,
            &[
                (assertion, "assertion", &sites.assertion.to_string()),
                ("Satisfied", "cover", &sites.cover.to_string()),
            ],
        )
    };
    let good = report(&correct, "Success", "Success");
    let failed = report(&mutant, "Failure", "Failure");
    let mut batch: serde_json::Value = serde_json::from_slice(&failed).unwrap();
    let good: serde_json::Value = serde_json::from_slice(&good).unwrap();
    batch["verification_results"]["results"]
        .as_array_mut()
        .unwrap()
        .push(good["verification_results"]["results"][0].clone());
    let batch = serde_json::to_vec(&batch).unwrap();

    for (name, console, falsified) in [
        (
            "matched",
            caller_text_console(
                mutant_path,
                mutant_path,
                mutant_callee,
                CALLER_TEXT_ASSERTION,
            ),
            true,
        ),
        (
            "foreign",
            caller_text_console(
                mutant_path,
                correct_path,
                mutant_callee,
                CALLER_TEXT_ASSERTION,
            ),
            false,
        ),
        (
            "foreign-callee",
            caller_text_console(
                mutant_path,
                mutant_path,
                correct_callee,
                CALLER_TEXT_ASSERTION,
            ),
            false,
        ),
        (
            "wrong-assertion",
            caller_text_console(
                mutant_path,
                mutant_path,
                mutant_callee,
                "a different assertion",
            ),
            false,
        ),
        ("no-playback", String::new(), false),
    ] {
        let stand_in =
            StandIn::replaying_phases(name, (Some(&batch), "", 1), (Some(&failed), &console, 1));
        fs::write(stand_in.crate_directory.join("src/lib.rs"), &library).unwrap();
        let requests = [
            caller_text_request(&stand_in, &correct),
            caller_text_request(&stand_in, &mutant),
        ];
        let [proof_group, witness_group] =
            <[_; 2]>::try_from(execute_kani_obligations(&requests).unwrap()).unwrap();
        assert_eq!(proof_group.members, [0]);
        assert_eq!(witness_group.members, [1]);
        let verified = proof_group.evidence.unwrap();
        assert_eq!(verified[0].outcome, KaniRunOutcome::Verified);
        assert_eq!(
            verified[0].selected_harness_path.as_deref(),
            Some(correct_path.as_str())
        );
        let witnessed = witness_group.evidence.unwrap();
        let result = &witnessed[0];
        assert_eq!(result.caller_text.as_ref(), Some(mutant.identity()));
        assert_eq!(
            result.selected_harness_path.as_deref(),
            Some(mutant_path.as_str())
        );
        let proof = result.proof_phase.as_ref().unwrap();
        assert_eq!(proof.selected_harness_path, result.selected_harness_path);
        assert_eq!(
            proof.outcome,
            inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample)
        );
        if falsified {
            assert!(matches!(
                &result.outcome,
                KaniRunOutcome::Falsified { counterexample }
                    if counterexample.contains(CALLER_TEXT_ASSERTION)
                        && counterexample.contains(mutant_path.as_str())
            ));
        } else {
            assert_eq!(
                result.outcome,
                inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample)
            );
        }
        let calls = stand_in.calls();
        assert_eq!(calls.len(), 2);
        assert!(!has_playback(&calls[0]));
        assert!(has_playback(&calls[1]));
        assert_eq!(options_of(&calls[1]), mutant.identity().witness_options);
    }
}

#[test]
#[trace("FR-017-AC-4", "FR-017-AC-23")]
fn a_single_postcondition_cannot_take_check_credit_from_another_member() {
    let stand_in = StandIn::scaffold("postcondition-member-binding");
    let harness = member("a", "check", 4);
    let request = stand_in.request(&harness, T);
    let check_sites = BoundCheckSites {
        totality: None,
        postcondition: Some(PostconditionChecks {
            assertion: 10,
            cover: 11,
        }),
        ..BoundCheckSites::default()
    };
    let finish = |member, checks| {
        finish_single(
            &request,
            Vec::new(),
            LaunchOutcome::Completed {
                exited_successfully: true,
                exit_code: Some(0),
                terminating_signal: None,
                streams: CapturedStreams::default(),
            },
            Some(report_at(member, "Success", checks)),
            &check_sites,
        )
    };
    let good = [("Success", "assertion", "10"), COVER];
    assert_eq!(
        finish("a::check", &good).unwrap().outcome,
        KaniRunOutcome::Verified
    );
    let substitute = [("Success", "assertion", "12"), COVER];
    assert_eq!(
        finish("a::check", &substitute).unwrap().outcome,
        inconclusive(KaniInconclusiveReason::VacuousProof)
    );
    assert!(matches!(
        finish("outside::check", &good),
        Err(KaniExecutionRefusal::Report(KaniReportRefusal::HarnessUnrequested { harness }))
            if harness == "outside::check"
    ));
}

#[test]
#[trace("FR-015-AC-179", "FR-017-AC-23")]
fn preservation_requires_each_sealed_return_assertion_even_with_a_verified_sibling() {
    const RECEIVER: &str = "the receiver invariant holds";
    use crate::kani::{
        generate::clause::{FALLIBLE_RESULT_ASSERTION_MARKER, PRESERVATION_RESULT_COVER},
        run::user_source::aggregate_invariant_operation_outcomes,
    };
    let stand_in = StandIn::scaffold("preservation-return-sites");
    let harness = member("a", "check", 4);
    let request = stand_in.request(&harness, T);
    let source = format!(
        "kani::cover!(true, \"admitted pre-state is reachable for operation transfer\");\n\
         kani::cover!(true, \"{PRESERVATION_RESULT_COVER}\");\n\
         assert!(true, \"{RECEIVER}\");\n\
         {FALLIBLE_RESULT_ASSERTION_MARKER}\nassert!(actual >= 0, \"lower\");\n\
         {FALLIBLE_RESULT_ASSERTION_MARKER}\nassert!(actual <= 9, \"upper\");\n"
    );
    let library = format!("// staged user source\n{source}");
    let sites = bound_preservation_return_checks(&library, &source, RECEIVER).unwrap();
    assert_eq!(sites.receiver_assertion, 4);
    assert_eq!(sites.assertions, [6, 8]);
    assert!(
        bound_preservation_return_checks(&format!("{library}{source}"), &source, RECEIVER)
            .is_none()
    );
    let check_sites = BoundCheckSites {
        preservation_return: Some(sites),
        ..BoundCheckSites::default()
    };
    let premise = ("Satisfied", "cover", "2");
    let success = ("Satisfied", "cover", "3");
    let receiver = ("Success", "assertion", "4");
    let lower = ("Success", "assertion", "6");
    let upper = ("Success", "assertion", "8");
    for (checks, expected) in [
        (
            vec![premise, success, receiver, lower, upper],
            KaniRunOutcome::Verified,
        ),
        (
            vec![premise, success, lower, upper],
            inconclusive(KaniInconclusiveReason::VacuousProof),
        ),
        (
            vec![premise, success, receiver, lower],
            inconclusive(KaniInconclusiveReason::VacuousProof),
        ),
        (
            vec![
                premise,
                success,
                receiver,
                lower,
                ("Success", "assertion", "9"),
            ],
            inconclusive(KaniInconclusiveReason::VacuousProof),
        ),
    ] {
        let evidence = finish_single(
            &request,
            Vec::new(),
            LaunchOutcome::Completed {
                exited_successfully: true,
                exit_code: Some(0),
                terminating_signal: None,
                streams: CapturedStreams::default(),
            },
            Some(report_at("a::check", "Success", &checks)),
            &check_sites,
        )
        .unwrap();
        let (_, aggregate) =
            aggregate_invariant_operation_outcomes(&[KaniRunOutcome::Verified, evidence.outcome]);
        assert_eq!(aggregate, expected);
    }
}

#[test]
#[trace("FR-017-AC-63")]
fn proof_and_witness_share_the_callers_expired_deadline() {
    let stand_in = StandIn::scaffold("postcondition-deadline");
    let harness = member("a", "check", 4);
    let installation = stand_in.installation.clone().with_deadline(Instant::now());
    let mut request = stand_in.request(&harness, T);
    request.installation = &installation;
    for phase in [Phase::Proof, Phase::Witness] {
        let evidence =
            run_phase_single(&request, phase, false, &BoundCheckSites::default()).unwrap();
        assert_eq!(
            evidence.outcome,
            inconclusive(KaniInconclusiveReason::TimedOut)
        );
        assert_eq!(evidence.exit_code, None);
    }
}

/// (a) A failed proof run, then a witness run failing the same check and printing a playback, is
/// falsified carrying that playback verbatim, from two launches with the literal vectors, equal
/// ceilings, and both phases' evidence bound together.
#[trace("TC-027", "FR-017-AC-63")]
#[trace("TC-025", "FR-015-AC-72")]
#[test]
fn the_witness_phase_falsifies_with_its_playback_under_the_literal_vectors() {
    let witness = report_at("a::check", "Failure", &[FAIL_10, COVER]);
    let console = block("a::check", "assertion", "falsify_a");
    let stand_in = failing_then(
        "two-phase-falsified",
        &[FAIL_10, COVER],
        (Some(&witness), &console, 1),
    );
    let harness = member("a", "check", 4);
    let evidence = run(&stand_in, &harness);
    assert!(matches!(
        &evidence.outcome,
        KaniRunOutcome::Falsified { counterexample } if counterexample.contains("fn from_falsify_a")
    ));
    let calls = stand_in.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(options_of(&calls[0]), literal_proof());
    assert_eq!(options_of(&calls[1]), literal_witness());
    let proof = evidence.proof_phase.as_deref().expect("the proof phase");
    assert_eq!(proof.arguments, calls[0]);
    assert_eq!(evidence.arguments, calls[1]);
    assert_eq!(proof.ceilings, evidence.ceilings);
    assert!(harness.identity.ceilings.memory_bytes > KANI_MEMORY_LIMIT);
    assert_eq!(proof.ceilings.memory_bytes, KANI_MEMORY_LIMIT);
    assert_eq!(
        proof.ceilings.wall_clock,
        harness.identity.ceilings.wall_clock
    );
    assert_eq!(proof.harness_path, evidence.harness_path);
    assert_eq!(
        proof.outcome,
        inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample),
        "the proof vector prints no playback"
    );
    let wire = serde_json::to_value(&evidence).unwrap();
    assert_eq!(wire["proofPhase"]["arguments"][1], "-Z");
    // A family that is not a bounded shadow records no size figures, in either phase (FR-015-AC-72).
    assert_eq!(evidence.shadow_size, None);
    assert_eq!(proof.shadow_size, None);
    assert!(wire.get("shadowSize").is_none(), "{wire}");
    assert!(wire["proofPhase"].get("shadowSize").is_none(), "{wire}");
}

/// (b) A witness run that does not reproduce the proof run's failed (class, location) set is
/// `WitnessDisagreed`, never `Falsified` from either phase, and a witness that reproduces it in
/// another order is the control that stays falsified.
#[trace("TC-027", "FR-017-AC-5", "FR-017-AC-63")]
#[test]
fn a_witness_that_does_not_reproduce_the_failed_checks_disagrees() {
    let fail_other_location = ("Failure", "assertion", "11");
    let fail_other_class = ("Failure", "overflow", "10");
    let fail_12 = ("Failure", "assertion", "12");
    let fail_overflow_12 = ("Failure", "overflow", "12");
    let cases: Vec<(&str, Vec<Check>, &str, Vec<Check>)> = vec![
        (
            "verifies",
            vec![FAIL_10],
            "Success",
            vec![("Success", "assertion", "10"), COVER],
        ),
        (
            "other-location",
            vec![FAIL_10],
            "Failure",
            vec![fail_other_location],
        ),
        (
            "other-class",
            vec![FAIL_10],
            "Failure",
            vec![fail_other_class],
        ),
        ("plus-one", vec![FAIL_10], "Failure", vec![FAIL_10, fail_12]),
        (
            "subset-of-two",
            vec![FAIL_10, fail_overflow_12],
            "Failure",
            vec![FAIL_10],
        ),
        (
            "differs-from-two",
            vec![FAIL_10, fail_overflow_12],
            "Failure",
            vec![FAIL_10, fail_12],
        ),
        (
            "cover-unsatisfied",
            vec![FAIL_10],
            "Success",
            vec![
                ("Success", "assertion", "10"),
                ("Unsatisfiable", "cover", "11"),
            ],
        ),
        (
            "unwinding",
            vec![FAIL_10],
            "Failure",
            vec![("Failure", "unwind", "10")],
        ),
        (
            "unwinding-beside-match",
            vec![FAIL_10],
            "Failure",
            vec![FAIL_10, ("Failure", "unwind", "9")],
        ),
    ];
    for (name, proof, status, checks) in cases {
        let witness = report_at("a::check", status, &checks);
        let console = block("a::check", "assertion", "falsify_a");
        let stand_in = failing_then(
            &format!("two-phase-{name}"),
            &proof,
            (
                Some(&witness),
                &console,
                if status == "Success" { 0 } else { 1 },
            ),
        );
        let evidence = run(&stand_in, &member("a", "check", 4));
        assert_eq!(evidence.outcome, disagreed(), "{name}");
        assert_eq!(stand_in.calls().len(), 2, "{name}");
        assert_eq!(
            serde_json::to_value(&evidence).unwrap()["outcome"]["reason"],
            "witness_disagreed",
            "{name}"
        );
    }
    let proof = [FAIL_10, fail_overflow_12];
    let reordered = report_at("a::check", "Failure", &[fail_overflow_12, FAIL_10, COVER]);
    let stand_in = failing_then(
        "two-phase-reordered",
        &proof,
        (
            Some(&reordered),
            &block("a::check", "assertion", "falsify_a"),
            1,
        ),
    );
    assert!(matches!(
        run(&stand_in, &member("a", "check", 4)).outcome,
        KaniRunOutcome::Falsified { .. }
    ));
}

/// A witness that reproduces the failed checks but prints no counterexample block is inconclusive
/// with no counterexample.
#[trace("TC-027", "FR-017-AC-5", "FR-017-AC-63")]
#[test]
fn a_matching_witness_without_a_playback_has_no_counterexample() {
    let witness = report_at("a::check", "Failure", &[FAIL_10, COVER]);
    let console = block("a::check", "cover", "cover_a");
    let stand_in = failing_then(
        "two-phase-no-playback",
        &[FAIL_10],
        (Some(&witness), &console, 1),
    );
    let evidence = run(&stand_in, &member("a", "check", 4));
    assert_eq!(
        evidence.outcome,
        inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample),
        "a playback printed for a satisfied cover is never a counterexample"
    );
}

/// (c) A witness launch that overruns the wall-clock ceiling, and one that would finish with a
/// verifying report only at 1.25 times it, are stopped at the unchanged ceiling.
#[trace(
    "TC-027",
    "TC-039",
    "TC-070",
    "FR-017-AC-63",
    "FR-028-AC-2",
    "FR-056-AC-9"
)]
#[test]
fn a_witness_phase_is_stopped_at_the_unchanged_wall_clock_ceiling() {
    let verifying = report_at(
        "a::check",
        "Success",
        &[("Success", "assertion", "10"), COVER],
    );
    for (name, sleep) in [("overrun", "20"), ("one-and-a-quarter", "2.5")] {
        let mut harness = member("a", "check", 4);
        harness.identity.ceilings.wall_clock = Duration::from_secs(2);
        let proof = report_at("a::check", "Failure", &[FAIL_10]);
        let stand_in = StandIn::scaffold(&format!("two-phase-wall-{name}"));
        let proof = answer(&stand_in, "proof", Some(&proof), "", 1);
        let exported = stand_in.directory.join("verifying.json");
        fs::write(&exported, &verifying).unwrap();
        let witness = format!(
            "sleep {sleep}\ncp '{}' \"$last\"\nexit 0\n",
            exported.display()
        );
        stand_in.install(&format!(
            "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
        ));
        let evidence = run(&stand_in, &harness);
        assert_eq!(
            evidence.outcome,
            inconclusive(KaniInconclusiveReason::TimedOut),
            "{name}"
        );
        assert_eq!(stand_in.calls().len(), 2, "{name}: no third launch");
        assert!(harness.identity.ceilings.memory_bytes > KANI_MEMORY_LIMIT);
        assert_eq!(evidence.ceilings.memory_bytes, KANI_MEMORY_LIMIT, "{name}");
        assert_eq!(
            evidence.ceilings.wall_clock, harness.identity.ceilings.wall_clock,
            "{name}"
        );
        assert_eq!(
            evidence.proof_phase.as_deref().unwrap().ceilings,
            evidence.ceilings,
            "{name}"
        );
    }
}

/// (c) A witness launch the environment kills with SIGKILL (as a memory cap does) exports no
/// report: the run is `NoVerdict`, which the runner takes as it finds it and never relabels as a
/// memory outcome (FR-028-AC-25).
#[trace("TC-027", "TC-039", "FR-017-AC-63", "FR-028-AC-25")]
#[test]
fn a_witness_phase_killed_by_the_environment_is_no_verdict() {
    let harness = member("a", "check", 4);
    let proof = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = StandIn::scaffold("two-phase-witness-sigkill");
    let proof = answer(&stand_in, "proof", Some(&proof), "", 1);
    stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\nkill -9 $$\nelse\n{proof}\nfi\n"
    ));
    let evidence = run(&stand_in, &harness);
    assert_eq!(
        evidence.outcome,
        inconclusive(KaniInconclusiveReason::NoVerdict)
    );
    assert_eq!(evidence.exit_code, None);
    assert_eq!(stand_in.calls().len(), 2, "no third launch");
}

/// (c) A witness whose report states the exit status `out_of_memory` lists no failed checks, yet
/// is `FailedWithoutCounterexample` with cause `out_of_memory` (never `WitnessDisagreed`), with no
/// third launch and ceilings equal to the proof launch's (FR-017-AC-63, FR-028-AC-25). The control
/// is a witness with no such status and no checks, which is `WitnessDisagreed`.
#[trace("TC-027", "TC-039", "FR-017-AC-63", "FR-028-AC-25")]
#[test]
fn a_witness_report_stating_out_of_memory_is_failed_without_counterexample() {
    let harness = member("a", "check", 4);
    let stating = |status: Option<&str>| {
        let mut result = serde_json::json!({
            "harness_id": "a::check", "status": "Failure", "checks": []
        });
        let mut document = serde_json::json!({
            "metadata": { "version": "1.0" },
            "verification_results": { "results": [result.take()] }
        });
        if let Some(status) = status {
            document["error_details"] = serde_json::json!([
                { "harness_id": "a::check", "has_errors": true, "exit_status": status }
            ]);
        }
        serde_json::to_vec(&document).unwrap()
    };
    let wire = |evidence: &KaniExecutionEvidence| serde_json::to_value(evidence).unwrap();

    let stand_in = failing_then(
        "two-phase-witness-oom",
        &[FAIL_10],
        (Some(&stating(Some("out_of_memory"))), "", 1),
    );
    let evidence = run(&stand_in, &harness);
    assert_eq!(
        evidence.outcome,
        inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample)
    );
    assert_eq!(
        wire(&evidence)["failureCause"],
        serde_json::json!({ "kind": "out_of_memory" })
    );
    assert_eq!(stand_in.calls().len(), 2, "no third launch");
    assert!(harness.identity.ceilings.memory_bytes > KANI_MEMORY_LIMIT);
    assert_eq!(evidence.ceilings.memory_bytes, KANI_MEMORY_LIMIT);
    assert_eq!(
        evidence.ceilings.wall_clock,
        harness.identity.ceilings.wall_clock
    );
    assert_eq!(
        evidence.proof_phase.as_deref().unwrap().ceilings,
        evidence.ceilings
    );

    let control = failing_then(
        "two-phase-witness-no-status",
        &[FAIL_10],
        (Some(&stating(None)), "", 1),
    );
    assert_eq!(
        run(&control, &harness).outcome,
        inconclusive(KaniInconclusiveReason::WitnessDisagreed),
        "a witness listing no failed checks and stating no cause still disagrees"
    );
}

/// (c) A witness launch exiting unsuccessfully with no report is `NoVerdict`.
#[trace("TC-027", "FR-017-AC-63")]
#[test]
fn a_witness_phase_with_no_report_after_a_failed_exit_has_no_verdict() {
    let stand_in = failing_then(
        "two-phase-no-verdict",
        &[FAIL_10],
        (None, "error: bad argument", 2),
    );
    let evidence = run(&stand_in, &member("a", "check", 4));
    assert_eq!(
        evidence.outcome,
        inconclusive(KaniInconclusiveReason::NoVerdict)
    );
    assert_eq!(stand_in.calls().len(), 2);
}

/// (c) A witness launch cancelled by its source is `Cancelled`, and its proof evidence stays.
#[trace("TC-027", "FR-017-AC-63", "FR-040-AC-3")]
#[test]
fn a_witness_phase_cancelled_by_its_source_is_cancelled() {
    let proof = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = StandIn::scaffold("two-phase-cancelled");
    let proof = answer(&stand_in, "proof", Some(&proof), "", 1);
    let started = stand_in.directory.join("witness-started");
    let witness = format!("echo started > '{}'\nsleep 30\n", started.display());
    stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    let harness = member("a", "check", 4);
    let evidence = std::thread::scope(|scope| {
        let worker = scope.spawn(|| run(&stand_in, &harness));
        // A run that ends without launching the witness fails here instead of waiting forever.
        while !started.is_file() {
            assert!(!worker.is_finished(), "the witness was never launched");
            std::thread::yield_now();
        }
        stand_in
            .cancel
            .cancel(filament_exact::CancelCause::Requested);
        worker.join().unwrap()
    });
    assert!(matches!(evidence.outcome, KaniRunOutcome::Cancelled { .. }));
    assert!(evidence.proof_phase.is_some());
    assert_eq!(stand_in.calls().len(), 2);
}

/// A refused witness report refuses the run with `WitnessPhaseRefused` retaining proof evidence.
#[trace("TC-027", "FR-017-AC-63", "FR-017-AC-42")]
#[test]
fn a_refused_witness_report_refuses_the_run_with_the_proof_evidence() {
    let proof_report = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = StandIn::scaffold("two-phase-report-refused");
    let proof = answer(&stand_in, "proof", Some(&proof_report), "", 1)
        .replace("exit 1\n", "sleep 1\nexit 1\n");
    let witness = answer(&stand_in, "witness", Some(b"not json"), "", 1)
        .replace("exit 1\n", "sleep 1\nexit 1\n");
    stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    let refusal = execute_kani_obligation(&stand_in.request(&member("a", "check", 4), T))
        .expect_err("a refused witness report refuses the run");
    let KaniExecutionRefusal::WitnessPhaseRefused {
        refusal,
        proof_evidence,
    } = refusal
    else {
        panic!("expected WitnessPhaseRefused: {refusal:?}");
    };
    assert!(matches!(*refusal, KaniExecutionRefusal::Report(_)));
    assert_eq!(proof_evidence.len(), 1);
    assert_eq!(
        proof_evidence[0].outcome,
        inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample)
    );
}

/// (c) A proof launcher that disappears before witness admission refuses with the proof evidence.
#[trace("TC-027", "FR-017-AC-63", "FR-017-AC-42")]
#[test]
fn a_launcher_disappearing_before_witness_admission_refuses_with_proof_evidence() {
    let proof = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = StandIn::scaffold("two-phase-launch-refused");
    let exported = stand_in.directory.join("proof-report.json");
    fs::write(&exported, &proof).unwrap();
    stand_in.install(&format!(
        // Keep the proof process alive long enough for the host memory scope to confirm it.
        "cp '{}' \"$last\"\nrm -f \"$0\"\nsleep 1\nexit 1\n",
        exported.display()
    ));
    let refusal = execute_kani_obligation(&stand_in.request(&member("a", "check", 4), T))
        .expect_err("a refused witness launch refuses the run");
    let KaniExecutionRefusal::WitnessPhaseRefused {
        refusal,
        proof_evidence,
    } = refusal
    else {
        panic!("expected WitnessPhaseRefused: {refusal:?}");
    };
    let KaniExecutionRefusal::ToolUnavailableBeforeAdmission(KaniToolError::Io {
        tool: KaniTool::Launcher,
        path,
        error,
    }) = *refusal
    else {
        panic!("expected pre-admission launcher refusal: {refusal:?}");
    };
    assert_eq!(path, stand_in.installation.launcher);
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(proof_evidence.len(), 1);
    assert_eq!(
        proof_evidence[0].outcome,
        inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample)
    );
}

/// (d, f) Only a failed non-unwinding check launches the witness phase: every other proof report
/// makes exactly one launch whose vector holds no `concrete-playback`.
#[trace("TC-027", "FR-017-AC-5", "FR-017-AC-63")]
#[test]
fn a_proof_phase_that_does_not_fail_a_property_launches_no_witness() {
    let cases: Vec<(&str, Option<Vec<u8>>, i32, KaniRunOutcome)> = vec![
        (
            "unwind-only",
            Some(report_at("a::check", "Failure", &[UNWIND])),
            1,
            inconclusive(KaniInconclusiveReason::UnwindBoundExhausted),
        ),
        (
            "unwind-beside-assertion",
            Some(report_at(
                "a::check",
                "Failure",
                &[FAIL_10, ("Failure", "unwind", "9")],
            )),
            1,
            inconclusive(KaniInconclusiveReason::UnwindBoundExhausted),
        ),
        (
            "no-failed-check",
            Some(report_at("a::check", "Failure", &[])),
            1,
            inconclusive(KaniInconclusiveReason::FailedWithoutCounterexample),
        ),
        (
            "verified",
            Some(report_at(
                "a::check",
                "Success",
                &[("Success", "assertion", "10"), COVER],
            )),
            0,
            KaniRunOutcome::Verified,
        ),
        (
            "cover-unsatisfied",
            Some(report_at(
                "a::check",
                "Success",
                &[
                    ("Success", "assertion", "10"),
                    ("Unsatisfiable", "cover", "11"),
                ],
            )),
            0,
            KaniRunOutcome::CoverUnsatisfied {
                satisfied: 0,
                total: 1,
            },
        ),
        (
            "no-report",
            None,
            2,
            inconclusive(KaniInconclusiveReason::NoVerdict),
        ),
    ];
    for (name, report, exit, expected) in cases {
        let stand_in = StandIn::scaffold(&format!("two-phase-single-{name}"));
        let body = answer(&stand_in, "only", report.as_deref(), "", exit);
        stand_in.install(&body);
        let evidence = run(&stand_in, &member("a", "check", 4));
        assert_eq!(evidence.outcome, expected, "{name}");
        assert!(evidence.proof_phase.is_none(), "{name}");
        let calls = stand_in.calls();
        assert_eq!(calls.len(), 1, "{name}: exactly one launch");
        assert!(!has_playback(&calls[0]), "{name}");
    }
}

fn three_with_middle_failing() -> Vec<u8> {
    batch_report(&[
        entry("a::check", "Success", &[PASSED, COVER_OK]),
        entry("b::check", "Failure", &[FAILED, COVER_OK]),
        entry("c::check", "Success", &[PASSED, COVER_OK]),
    ])
}

/// (e) In a batch of three whose proof report fails only the middle member, the outer members are
/// classified from the proof report and the middle member alone gets a witness launch, a single
/// run; the member the proof entry holds is never classified as lacking a counterexample.
#[trace("TC-027", "FR-017-AC-63", "FR-017-AC-21")]
#[test]
fn a_batch_relaunches_only_the_failed_member_as_a_single_witness_run() {
    let witness = report_at("b::check", "Failure", &[FAIL_10, COVER]);
    let witness_script_stand_in = StandIn::scaffold("two-phase-batch-three");
    let proof = answer(
        &witness_script_stand_in,
        "proof",
        Some(&three_with_middle_failing()),
        "",
        1,
    );
    let console = block("b::check", "assertion", "falsify_b");
    let witness = answer(
        &witness_script_stand_in,
        "witness",
        Some(&witness),
        &console,
        1,
    );
    witness_script_stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    let harnesses = [
        member("a", "check", 4),
        member("b", "check", 4),
        member("c", "check", 4),
    ];
    let runs = witness_script_stand_in.batch(&harnesses, T).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].members, [0, 2]);
    let outer = runs[0].evidence.as_ref().unwrap();
    assert!(
        outer
            .iter()
            .all(|evidence| evidence.outcome == KaniRunOutcome::Verified)
    );
    assert!(outer.iter().all(|evidence| evidence.proof_phase.is_none()));
    assert_eq!(runs[1].members, [1]);
    let middle = runs[1].evidence.as_ref().unwrap();
    assert!(matches!(
        middle[0].outcome,
        KaniRunOutcome::Falsified { .. }
    ));
    assert!(middle[0].batch.is_none(), "a group of one is a single run");
    let calls = witness_script_stand_in.calls();
    assert_eq!(calls.len(), 2);
    assert!(!has_playback(&calls[0]));
    let mut single = vec!["kani".to_owned()];
    single.extend(harnesses[1].identity.witness_options.iter().cloned());
    assert_eq!(calls[1][..single.len()], single[..]);
    let proof_phase = middle[0].proof_phase.as_deref().unwrap();
    assert_eq!(proof_phase.batch.as_ref().unwrap().members.len(), 3);
}

fn four_with_middle_two_failing() -> Vec<u8> {
    batch_report(&[
        entry("a::check", "Success", &[PASSED, COVER_OK]),
        entry("b::check", "Failure", &[FAILED, COVER_OK]),
        entry("c::check", "Failure", &[FAILED, COVER_OK]),
        entry("d::check", "Success", &[PASSED, COVER_OK]),
    ])
}

/// A witness group classifies each held member from its own entry and its own playback, and the
/// batch result gains one group run for it.
#[trace("TC-027", "FR-017-AC-21", "FR-017-AC-63")]
#[test]
fn a_witness_group_classifies_each_held_member_from_its_own_playback() {
    let witness = batch_report(&[
        entry("b::check", "Failure", &[FAILED, COVER_OK]),
        entry("c::check", "Failure", &[FAILED, COVER_OK]),
    ]);
    let console = format!(
        "{}{}",
        block("b::check", "assertion", "falsify_b"),
        block("c::check", "assertion", "falsify_c")
    );
    let stand_in = StandIn::scaffold("two-phase-witness-group");
    let proof = answer(
        &stand_in,
        "proof",
        Some(&four_with_middle_two_failing()),
        "",
        1,
    );
    let witness = answer(&stand_in, "witness", Some(&witness), &console, 1);
    stand_in.install(&format!(
        "if [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    let harnesses = [
        member("a", "check", 4),
        member("b", "check", 4),
        member("c", "check", 4),
        member("d", "check", 4),
    ];
    let runs = stand_in.batch(&harnesses, T).unwrap();
    assert_eq!(runs[1].members, [1, 2]);
    let held = runs[1].evidence.as_ref().unwrap();
    assert!(matches!(
        &held[0].outcome,
        KaniRunOutcome::Falsified { counterexample } if counterexample.contains("falsify_b")
    ));
    assert!(matches!(
        &held[1].outcome,
        KaniRunOutcome::Falsified { counterexample } if counterexample.contains("falsify_c")
    ));
    assert!(held.iter().all(|evidence| evidence.proof_phase.is_some()));
    assert!(held.iter().all(|evidence| evidence.batch.is_some()));
}

/// FR-017-AC-21: held members whose witness vectors are equal but whose identity ceilings differ
/// start separate witness processes, each holding only the members of its own ceilings.
#[trace("TC-043", "FR-017-AC-21", "FR-017-AC-63")]
#[test]
fn held_members_with_different_ceilings_form_separate_witness_runs() {
    let low: u64 = 64 * 1024 * 1024;
    let high: u64 = 96 * 1024 * 1024;
    let stand_in = StandIn::scaffold("two-phase-witness-ceilings");
    let mut arms = String::new();
    for (pair, (first, second)) in [("ab", ("a", "b")), ("cd", ("c", "d"))] {
        let failing = batch_report(&[
            entry(&format!("{first}::check"), "Failure", &[FAILED, COVER_OK]),
            entry(&format!("{second}::check"), "Failure", &[FAILED, COVER_OK]),
        ]);
        let console = format!(
            "{}{}",
            block(&format!("{first}::check"), "assertion", "falsify"),
            block(&format!("{second}::check"), "assertion", "falsify")
        );
        let proof = answer(&stand_in, &format!("proof-{pair}"), Some(&failing), "", 1);
        let witness = answer(
            &stand_in,
            &format!("witness-{pair}"),
            Some(&failing),
            &console,
            1,
        );
        arms.push_str(&format!(
            "*{first}::check*)\nif [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n;;\n"
        ));
    }
    stand_in.install(&format!("case \"$ids\" in\n{arms}esac\n"));
    let harnesses = [
        memory_member("a", low),
        memory_member("b", low),
        memory_member("c", high),
        memory_member("d", high),
    ];
    let runs = stand_in.batch(&harnesses, T).unwrap();
    let members: Vec<_> = runs.iter().map(|run| run.members.clone()).collect();
    assert_eq!(
        members,
        [vec![0, 1], vec![2, 3]],
        "the proof groups hold every member, so only one witness group for each ceiling remains"
    );
    let calls = stand_in.calls();
    assert_eq!(calls.len(), 4, "{calls:?} {runs:?}");
    for call in &calls {
        assert_eq!(
            call.iter()
                .filter(|argument| *argument == "--harness")
                .count(),
            2
        );
    }
    assert!(!has_playback(&calls[0]) && !has_playback(&calls[1]));
    assert!(has_playback(&calls[2]) && has_playback(&calls[3]));
    for run in &runs {
        let held = run.evidence.as_ref().unwrap();
        assert!(
            held.iter()
                .all(|evidence| matches!(evidence.outcome, KaniRunOutcome::Falsified { .. }))
        );
    }
}

/// FR-015-AC-9 and AD-004: the proof vector holds no concrete-playback option and the witness
/// vector is the proof vector with `-Z concrete-playback` before `--harness` and
/// `--concrete-playback print` last, equal to the literal single vector recorded before the
/// two-phase run.
#[trace("TC-025", "FR-015-AC-9")]
#[test]
fn the_witness_vector_is_the_proof_vector_with_the_playback_options() {
    use crate::kani::abi::{adapter_options, witness_options};
    let proof = adapter_options("a::check", 4, KaniSolver::Cadical, false);
    let witness = witness_options("a::check", 4, KaniSolver::Cadical, false);
    assert_eq!(proof, literal_proof());
    assert_eq!(witness, literal_witness());
    assert!(!has_playback(&proof));
    assert_eq!(
        crate::kani::test_support::witness_of(&proof),
        witness,
        "the test builder agrees with the production vector"
    );
    let harness = member("a", "check", 4);
    assert_eq!(harness.identity.options, proof);
    assert_eq!(harness.identity.witness_options, witness);
    let stubbed = witness_options("a::check", 4, KaniSolver::Cadical, true);
    assert_eq!(
        stubbed
            .iter()
            .filter(|option| *option == "stubbing")
            .count(),
        1
    );
}

/// FR-028-AC-23: the run's evidence names the vector that produced each part of the verdict.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn a_two_phase_verdict_names_the_vector_of_each_phase() {
    let witness = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = failing_then(
        "two-phase-evidence-vectors",
        &[FAIL_10],
        (Some(&witness), "", 1),
    );
    let evidence = run(&stand_in, &member("a", "check", 4));
    let proof = evidence.proof_phase.as_deref().unwrap();
    assert!(!has_playback(&proof.arguments));
    assert!(has_playback(&evidence.arguments));
    assert_eq!(proof.unwind, evidence.unwind);
    assert_eq!(proof.solver, evidence.solver);
}

/// What a launcher stand-in does when asked for its version (no `--harness`), then `verify`.
fn versioned(name: &str, version: &str, verify: &str) -> StandIn {
    let stand_in = StandIn::scaffold(name);
    install_versioned(&stand_in, version, verify);
    stand_in
}

fn install_versioned(stand_in: &StandIn, version: &str, verify: &str) {
    if version == VERSION_OUTPUT {
        stand_in.install(&format!(
            "if [ -z \"$ids\" ]; then\n{version}\nfi\n{verify}"
        ));
    } else {
        write_launcher(
            &stand_in.installation.launcher,
            &format!(
                "CALLS='{}'\nVERSION_CALLS='{}'\nPOLICY_KANI='{}'\nPOLICY_CBMC='{}'\nif [ \"$1\" = --version ]; then\n  printf 'VERSION\\n' >> \"$VERSION_CALLS\"\n{version}\nfi\n{}\n{verify}",
                stand_in.directory.join("calls").display(),
                stand_in.directory.join("version-calls").display(),
                PINNED_KANI_VERSION,
                PINNED_CBMC_VERSION,
                super::batch_tests::PROLOGUE,
            ),
        );
    }
}

const VERSION_OUTPUT: &str =
    "printf 'Kani Rust Verifier 0.68.0 (cargo plugin)\\nCBMC 6.11.0\\n'\nexit 0";

fn reported() -> KaniToolVersions {
    KaniToolVersions::Reported {
        kani: "0.68.0".to_owned(),
        cbmc: "6.11.0".to_owned(),
    }
}

fn verifying_body() -> &'static str {
    "results=; sep=\nfor id in $ids; do\n  results=\"$results$sep{\\\"harness_id\\\":\\\"$id\\\",\\\"status\\\":\\\"Success\\\",\\\"checks\\\":[{\\\"id\\\":1,\\\"status\\\":\\\"Success\\\",\\\"category\\\":\\\"assertion\\\",\\\"location\\\":{\\\"file\\\":\\\"src/lib.rs\\\",\\\"line\\\":\\\"1\\\"}},{\\\"id\\\":2,\\\"status\\\":\\\"Satisfied\\\",\\\"category\\\":\\\"cover\\\",\\\"location\\\":{\\\"file\\\":\\\"src/lib.rs\\\",\\\"line\\\":\\\"2\\\"}}]}\"\n  sep=,\ndone\nprintf '{\"metadata\":{\"version\":\"1.0\"},\"verification_results\":{\"results\":[%s]}}' \"$results\" > \"$last\"\nexit 0\n"
}

fn version_probe_count(stand_in: &StandIn) -> usize {
    fs::read_to_string(stand_in.directory.join("version-calls"))
        .unwrap_or_default()
        .lines()
        .count()
}

#[cfg(target_os = "linux")]
#[test]
#[trace("FR-028-AC-21", "TC-039")]
fn both_version_probes_observe_the_applied_memory_ceiling() {
    const CEILING: u64 = 64_000_000;
    const CHILD: &str = "FILAMENT_KANI_TIGHT_VERSION_SCOPE";
    if std::env::var_os(CHILD).is_some() {
        let group = fs::read_to_string("/proc/self/cgroup").unwrap();
        let scope = Path::new("/sys/fs/cgroup").join(group.trim().strip_prefix("0::/").unwrap());
        assert_eq!(
            fs::read_to_string(scope.join("memory.max")).unwrap().trim(),
            CEILING.to_string()
        );
        println!("\nKani Rust Verifier {PINNED_KANI_VERSION} (cargo plugin)");
        println!("CBMC {PINNED_CBMC_VERSION}");
        return;
    }
    let executable = std::env::current_exe().unwrap();
    let version = format!(
        "{CHILD}=1 exec '{}' --exact --nocapture kani::run::execute::two_phase_tests::both_version_probes_observe_the_applied_memory_ceiling",
        executable.display(),
    );
    let stand_in = versioned("version-memory-ceiling", &version, verifying_body());
    let harness = memory_member("memory_ceiling", CEILING);
    stand_in.containing(&[&harness]);
    assert_eq!(run(&stand_in, &harness).outcome, KaniRunOutcome::Verified);
    assert_eq!(version_probe_count(&stand_in), 2);
}

fn verified_run(stand_in: &StandIn) -> KaniExecutionEvidence {
    let harness = member("a", "check", 4);
    let evidence = run(stand_in, &harness);
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    evidence
}

/// FR-028-AC-23: the evidence records the Kani and CBMC releases the launcher reported.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_the_evidence_records_the_versions_the_launcher_reports() {
    let stand_in = versioned("tool-versions-reported", VERSION_OUTPUT, verifying_body());
    assert_eq!(verified_run(&stand_in).tool_versions, reported());
}

/// FR-028-AC-23: a falsified two-phase run records the versions on both phases' evidence.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_both_phases_of_a_falsified_run_record_the_versions() {
    let witness = report_at("a::check", "Failure", &[FAIL_10]);
    let proof = report_at("a::check", "Failure", &[FAIL_10]);
    let stand_in = StandIn::scaffold("tool-versions-two-phase");
    let proof = answer(&stand_in, "proof", Some(&proof), "", 1);
    let witness = answer(&stand_in, "witness", Some(&witness), "", 1);
    stand_in.install(&format!(
        "if [ -z \"$ids\" ]; then\n{VERSION_OUTPUT}\nfi\nif [ \"$witness\" = yes ]; then\n{witness}\nelse\n{proof}\nfi\n"
    ));
    let evidence = run(&stand_in, &member("a", "check", 4));
    let proof_phase = evidence.proof_phase.as_deref().expect("a proof phase");
    assert_eq!(evidence.tool_versions, reported());
    assert_eq!(proof_phase.tool_versions, reported());
}

/// FR-028-AC-23: a batch member's evidence records the versions.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_a_batch_members_evidence_records_the_versions() {
    let stand_in = versioned("tool-versions-batch", VERSION_OUTPUT, verifying_body());
    let harnesses = [member("a", "one", 4), member("a", "two", 4)];
    let timeout = harnesses[0].identity.ceilings.wall_clock;
    let groups = stand_in.batch(&harnesses, timeout).unwrap();
    let evidence: Vec<_> = groups
        .into_iter()
        .flat_map(|group| group.evidence.unwrap())
        .collect();
    assert_eq!(evidence.len(), 2);
    assert!(evidence.iter().all(|e| e.tool_versions == reported()));
}

/// FR-028-AC-23: malformed or unsuccessful selection probes refuse before proof launch with their
/// probe phase and cause; no PATH tool is substituted.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_malformed_or_failed_version_probe_is_typed_unavailable_before_proof() {
    let unparseable = versioned(
        "tool-versions-unparseable",
        "printf 'cargo-kani, no releases here\\n'\nexit 0",
        verifying_body(),
    );
    let harness = member("a", "check", 4);
    assert!(matches!(
        execute_kani_obligation(&unparseable.request(&harness, harness.identity.ceilings.wall_clock)),
        Err(KaniExecutionRefusal::ToolVersionMismatch {
            point: Some(filament_process_runner::version::VersionProbePoint::Selection),
            cause: Some(_),
            observed,
            ..
        }) if matches!(observed.as_slice(), [KaniToolVersionObservation::Unrecognized { .. }])
    ));
    assert!(unparseable.calls().is_empty());
    let failing = versioned(
        "tool-versions-failed",
        &VERSION_OUTPUT.replace("exit 0", "exit 3"),
        verifying_body(),
    );
    assert!(matches!(
        execute_kani_obligation(&failing.request(&harness, harness.identity.ceilings.wall_clock)),
        Err(KaniExecutionRefusal::ToolVersionMismatch {
            point: Some(filament_process_runner::version::VersionProbePoint::Selection),
            cause: Some(_),
            observed,
            ..
        }) if matches!(observed.as_slice(), [KaniToolVersionObservation::Unrecognized { .. }])
    ));
    assert!(failing.calls().is_empty());
}

/// FR-028-AC-23: each run independently probes at selection and immediately before launch.
#[trace("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93", "TC-039")]
#[test]
fn tc_039_each_run_probes_at_selection_and_before_launch() {
    let stand_in = versioned("tool-versions-once", VERSION_OUTPUT, verifying_body());
    let mut launch_count = 0;
    for _ in 0..2 {
        let selection = select_version(
            &stand_in.installation,
            &stand_in.cancel,
            None,
            KANI_MEMORY_LIMIT,
        )
        .unwrap_or_else(|_| panic!("each invocation selects its own version"));
        let (_, versions) = admit_version_then(
            selection,
            &stand_in.installation,
            &stand_in.cancel,
            None,
            KANI_MEMORY_LIMIT,
            |versions| {
                launch_count += 1;
                Ok(versions.clone())
            },
        )
        .unwrap_or_else(|_| panic!("version admission does not refuse"))
        .unwrap_or_else(|_| panic!("version probes do not stop"));
        assert_eq!(versions, reported());
    }
    assert_eq!(launch_count, 2);
    assert_eq!(version_probe_count(&stand_in), 4);
    assert!(
        stand_in.calls().is_empty(),
        "the seam launches no real proof"
    );
}

/// FR-028-AC-23: a failed selection probe refuses that run and is not remembered by a later run.
#[trace("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93", "TC-039")]
#[test]
fn tc_039_a_failed_probe_is_not_remembered() {
    let stand_in = StandIn::scaffold("tool-versions-retry");
    let marker = stand_in.directory.join("probed-once");
    let version = format!(
        "if [ ! -e '{m}' ]; then : > '{m}'; exit 3; fi\n{VERSION_OUTPUT}",
        m = marker.display()
    );
    install_versioned(&stand_in, &version, verifying_body());
    let first = select_version(
        &stand_in.installation,
        &stand_in.cancel,
        None,
        KANI_MEMORY_LIMIT,
    );
    assert!(matches!(
        first,
        Err(KaniVersionCheckFailure::Unavailable { .. })
    ));
    assert!(stand_in.calls().is_empty());
    let second = select_version(
        &stand_in.installation,
        &stand_in.cancel,
        None,
        KANI_MEMORY_LIMIT,
    )
    .unwrap_or_else(|_| panic!("the next selection retries the launcher"));
    let mut launch_count = 0;
    let (_, versions) = admit_version_then(
        second,
        &stand_in.installation,
        &stand_in.cancel,
        None,
        KANI_MEMORY_LIMIT,
        |versions| {
            launch_count += 1;
            Ok(versions.clone())
        },
    )
    .unwrap_or_else(|_| panic!("the retry's observations admit"))
    .unwrap_or_else(|_| panic!("the retry probes do not stop"));
    assert_eq!(versions, reported());
    assert_eq!(launch_count, 1);
    assert_eq!(version_probe_count(&stand_in), 3);
    assert!(
        stand_in.calls().is_empty(),
        "the seam launches no real proof"
    );
}

/// FR-028-AC-23: a clone given another launcher reports that launcher's versions, not the
/// original's.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_a_clone_with_another_launcher_reports_that_launchers_versions() {
    let first = versioned("tool-versions-first", VERSION_OUTPUT, verifying_body());
    assert!(select_version(&first.installation, &first.cancel, None, KANI_MEMORY_LIMIT).is_ok());
    let second = versioned(
        "tool-versions-second",
        &VERSION_OUTPUT.replace("0.68.0", "1.1.1"),
        verifying_body(),
    );
    let mut moved = first;
    moved.installation.launcher = second.installation.launcher.clone();
    let selection = select_version(&moved.installation, &moved.cancel, None, KANI_MEMORY_LIMIT)
        .unwrap_or_else(|_| panic!("the launcher has a parseable reported version"));
    let result = admit_version_then(
        selection,
        &moved.installation,
        &moved.cancel,
        None,
        KANI_MEMORY_LIMIT,
        |_| Ok(()),
    );
    assert!(
        matches!(result, Err(KaniExecutionRefusal::ToolVersionMismatch { observed, .. })
        if observed.iter().any(|version| matches!(version,
            KaniToolVersionObservation::Reported { kani, .. } if kani == "1.1.1")))
    );
    assert!(
        moved.calls().is_empty(),
        "unsupported launchers never reach proof"
    );
}

/// FR-028-AC-23: the probe never writes into the caller's working directory.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_the_probe_runs_in_the_launchers_directory() {
    let stand_in = versioned(
        "tool-versions-cwd",
        &format!("pwd > probe-cwd\n{VERSION_OUTPUT}"),
        verifying_body(),
    );
    verified_run(&stand_in);
    let recorded = fs::read_to_string(stand_in.directory.join("probe-cwd")).unwrap();
    assert_eq!(
        Path::new(recorded.trim()).canonicalize().unwrap(),
        stand_in.directory.canonicalize().unwrap()
    );
}

/// FR-028-AC-23: a cancelled run does not ask the launcher for its version, even one that would
/// hang on it; a later run on the same installation still records the releases.
#[trace("TC-039", "FR-028-AC-23")]
#[test]
fn tc_039_a_cancelled_run_does_not_probe_and_a_later_run_still_records_the_versions() {
    let stand_in = versioned(
        "tool-versions-cancelled",
        &format!("sleep 45\n{VERSION_OUTPUT}"),
        verifying_body(),
    );
    let cancelled = Cancel::new();
    cancelled.cancel(filament_exact::CancelCause::Requested);
    let started = Instant::now();
    assert!(matches!(
        select_version(&stand_in.installation, &cancelled, None, KANI_MEMORY_LIMIT),
        Err(KaniVersionCheckFailure::Stopped { .. })
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(version_probe_count(&stand_in), 0);

    let healthy = versioned(
        "tool-versions-after-cancel",
        VERSION_OUTPUT,
        verifying_body(),
    );
    let cancelled_installation = healthy.installation.clone();
    assert!(matches!(
        select_version(&cancelled_installation, &cancelled, None, KANI_MEMORY_LIMIT),
        Err(KaniVersionCheckFailure::Stopped { .. })
    ));
    assert_eq!(verified_run(&healthy).tool_versions, reported());
}
