//! Stand-in controls for original launch persistence; none is authentic backend evidence.

use std::sync::{Arc, Mutex};

use ix_trace_rs::trace;

use super::{
    batch_tests::{block, cancel_running, entry, member, StandIn, CANCELLATION_BARRIER, FAILED, T},
    *,
};
use crate::kani::{
    run::capture::KaniLaunchObserver,
    test_support::{batch_report, PASSED},
};

#[derive(Debug)]
struct Event {
    phase: Phase,
    pid: u32,
    arguments: Vec<String>,
    selections: Vec<String>,
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
    report: Result<Option<Vec<u8>>, KaniReportRefusal>,
}

#[derive(Debug, Default)]
struct Observer {
    events: Mutex<Vec<Event>>,
    fail: Option<Phase>,
}

impl KaniLaunchObserver for Observer {
    fn observe(&self, capture: KaniLaunchCapture<'_>) -> std::io::Result<()> {
        let (stdout, stderr) = match capture.outcome {
            LaunchOutcome::Completed { streams, .. } => {
                (Some(streams.stdout.clone()), Some(streams.stderr.clone()))
            }
            _ => (None, None),
        };
        self.events.lock().unwrap().push(Event {
            phase: capture.phase,
            pid: capture.launcher_pid,
            arguments: capture.arguments.to_vec(),
            selections: capture.selections.to_vec(),
            stdout,
            stderr,
            report: capture
                .report
                .map(|bytes| bytes.map(<[u8]>::to_vec))
                .map_err(Clone::clone),
        });
        if self.fail == Some(capture.phase) {
            Err(std::io::Error::other("capture destination refused"))
        } else {
            Ok(())
        }
    }
}

fn observed(mut stand_in: StandIn, fail: Option<Phase>) -> (StandIn, Arc<Observer>) {
    let observer = Arc::new(Observer {
        fail,
        ..Observer::default()
    });
    stand_in.installation = stand_in
        .installation
        .clone()
        .with_launch_observer(observer.clone());
    (stand_in, observer)
}

fn no_report_file(stand_in: &StandIn) {
    assert!(fs::read_dir(&stand_in.target_directory)
        .unwrap()
        .all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("filament-kani-report-")
        }));
}

#[test]
#[trace("FR-017-AC-69")]
fn launch_observer_keeps_original_binary_bytes_and_one_group_event() {
    let harnesses = [member("a", "check", 4), member("b", "check", 4)];
    let report = batch_report(&[
        entry("a::check", "Success", &[PASSED]),
        entry("b::check", "Success", &[PASSED]),
    ]);
    let (stand_in, observer) = observed(
        batch_tests::no_verdict_diagnostics::printing(
            "capture-originals",
            Some(&report),
            "",
            "",
            0,
        ),
        None,
    );
    fs::write(stand_in.directory.join("stdout"), b"original\0stdout\xff\n").unwrap();
    fs::write(stand_in.directory.join("stderr"), b"original\0stderr\xfe\n").unwrap();
    stand_in.containing(&[&harnesses[0], &harnesses[1]]);
    let requests: Vec<_> = harnesses.iter().map(|h| stand_in.request(h, T)).collect();
    let result = execute_kani_obligations(&requests).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].evidence.as_ref().unwrap().len(), 2);
    let events = observer.events.lock().unwrap();
    assert_eq!(
        events.len(),
        1,
        "one event per process, not per member/probe"
    );
    let event = &events[0];
    assert!(event.pid > 0);
    assert_eq!(event.phase, Phase::Proof);
    assert_eq!(
        event.stdout.as_deref(),
        Some(b"original\0stdout\xff\n".as_slice())
    );
    assert_eq!(
        event.stderr.as_deref(),
        Some(b"original\0stderr\xfe\n".as_slice())
    );
    assert_eq!(event.report, Ok(Some(report)));
    assert_eq!(event.selections, ["a::check", "b::check"]);
    assert_eq!(event.arguments, stand_in.calls()[0]);
    no_report_file(&stand_in);
}

#[test]
#[trace("FR-017-AC-69", "FR-028-AC-21", "TC-039")]
fn memory_stop_overrides_success_report_when_observer_persistence_fails() {
    let harness = member("memory_capture", "check", 4);
    let mut stand_in = StandIn::scaffold("memory-stop-capture-collision");
    stand_in.containing(&[&harness]);
    stand_in.installation = stand_in
        .installation
        .clone()
        .with_memory_stop_for_test(64 * 1024 * 1024);
    let report_present = stand_in.directory.join("success-report-written");
    let success_report = batch_tests::VERIFY_EVERY_HARNESS
        .strip_suffix("exit 0\n")
        .expect("verification fixture ends with an explicit success exit");
    stand_in.install(&format!(
        "{success_report}[ -s \"$last\" ] && touch '{}'\nsleep 0.2\nexit 0",
        report_present.display(),
    ));
    let (stand_in, observer) = observed(stand_in, Some(Phase::Proof));

    let result = execute_kani_obligation(&stand_in.request(&harness, T));
    assert!(
        report_present.is_file(),
        "the launcher wrote a success report"
    );
    assert!(matches!(
        result,
        Err(KaniExecutionRefusal::CaptureStopped {
            outcome: KaniRunOutcome::Inconclusive {
                reason: KaniInconclusiveReason::MemoryExhausted
            },
            ..
        })
    ));
    let events = observer.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].report,
        Ok(None),
        "no partial success report is persisted"
    );
    no_report_file(&stand_in);
}

#[test]
#[trace("FR-028-AC-21", "TC-039")]
fn missing_memory_scope_terminal_evidence_refuses_and_suppresses_success_report() {
    let harness = member("memory_terminal_missing", "check", 4);
    let mut stand_in = StandIn::scaffold("memory-terminal-missing-report");
    stand_in.containing(&[&harness]);
    stand_in.installation = stand_in
        .installation
        .clone()
        .with_memory_observation_failure_for_test("terminal scope result was unavailable");
    let report_present = stand_in.directory.join("success-report-written");
    let success_report = batch_tests::VERIFY_EVERY_HARNESS
        .strip_suffix("exit 0\n")
        .expect("verification fixture ends with an explicit success exit");
    stand_in.install(&format!(
        "{success_report}[ -s \"$last\" ] && touch '{}'\nexit 0",
        report_present.display(),
    ));
    let (stand_in, observer) = observed(stand_in, Some(Phase::Proof));

    let result = execute_kani_obligation(&stand_in.request(&harness, T));
    assert!(
        report_present.is_file(),
        "the launcher wrote a success report"
    );
    assert!(
        matches!(
            &result,
            Err(KaniExecutionRefusal::CaptureRefused { refusal, .. })
                if matches!(
                    refusal.as_ref(),
                    KaniExecutionRefusal::MemoryEnforcementFailed { detail }
                        if detail.contains("terminal scope result was unavailable")
                )
        ),
        "unexpected public settlement result: {result:?}"
    );
    let events = observer.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].report, Ok(None));
    no_report_file(&stand_in);
}

#[test]
#[trace("FR-017-AC-69")]
fn launch_observer_owner_identity_applies_to_both_phase_plans() {
    let harnesses = [member("a", "check", 4), member("b", "check", 4)];
    let base = StandIn::verifying("capture-identity");
    let shared = Arc::new(Observer::default());
    let first = base.installation.clone().with_launch_observer(shared);
    let clone = first.clone();
    let distinct = base
        .installation
        .clone()
        .with_launch_observer(Arc::new(Observer::default()));
    for (other, expected) in [(&clone, 1), (&distinct, 2), (&base.installation, 2)] {
        let mut requests = [
            base.request(&harnesses[0], T),
            base.request(&harnesses[1], T),
        ];
        requests[0].installation = &first;
        requests[1].installation = other;
        for phase in [Phase::Proof, Phase::Witness] {
            assert_eq!(
                plan_groups(requests.iter().enumerate(), phase).len(),
                expected
            );
        }
    }
}

#[test]
#[trace("FR-017-AC-69")]
fn launch_observer_has_zero_events_for_pre_spawn_stops_and_spawn_error() {
    for grouped in [false, true] {
        for cancelled in [false, true] {
            let mut harness = member("a", "check", 4);
            let (stand_in, observer) = observed(
                StandIn::verifying("capture-not-started"),
                Some(Phase::Proof),
            );
            if cancelled {
                stand_in
                    .cancel
                    .cancel(filament_exact::CancelCause::Requested);
            } else {
                harness.identity.ceilings.wall_clock = Duration::ZERO;
            }
            let request = stand_in.request(&harness, harness.identity.ceilings.wall_clock);
            if grouped {
                let result = run_group(
                    &[(0, &request), (1, &request)],
                    Phase::Proof,
                    &[BoundCheckSites::default(), BoundCheckSites::default()],
                );
                assert!(matches!(
                    (cancelled, result),
                    (
                        true,
                        Err(KaniExecutionRefusal::BatchCancelled {
                            source: KaniCancellationSource::Requested,
                            members: 2
                        })
                    ) | (
                        false,
                        Err(KaniExecutionRefusal::BatchTimedOut { members: 2, .. })
                    )
                ));
            } else {
                let result =
                    run_phase_single(&request, Phase::Proof, false, &BoundCheckSites::default())
                        .unwrap();
                assert!(matches!(
                    (cancelled, result.outcome),
                    (
                        true,
                        KaniRunOutcome::Cancelled {
                            source: KaniCancellationSource::Requested
                        }
                    ) | (
                        false,
                        KaniRunOutcome::Inconclusive {
                            reason: KaniInconclusiveReason::TimedOut
                        }
                    )
                ));
            }
            assert!(observer.events.lock().unwrap().is_empty());
            assert!(stand_in.calls().is_empty());
        }
    }
    let harness = member("a", "check", 4);
    let (stand_in, observer) =
        observed(StandIn::scaffold("capture-spawn-error"), Some(Phase::Proof));
    let result = run_phase_single(
        &stand_in.request(&harness, T),
        Phase::Proof,
        false,
        &BoundCheckSites::default(),
    );
    assert!(matches!(
        result,
        Err(KaniExecutionRefusal::ToolUnavailableBeforeAdmission(_))
    ));
    assert!(observer.events.lock().unwrap().is_empty());
}

#[test]
#[trace("FR-017-AC-69")]
fn launch_observer_started_stops_keep_original_single_and_group_failure() {
    for grouped in [false, true] {
        for cancelled in [false, true] {
            let mut harness = member("a", "check", 4);
            let (stand_in, observer) = observed(
                StandIn::running("capture-started-stop", CANCELLATION_BARRIER),
                Some(Phase::Proof),
            );
            let run = || {
                let request = stand_in.request(&harness, harness.identity.ceilings.wall_clock);
                if grouped {
                    run_group(
                        &[(0, &request), (1, &request)],
                        Phase::Proof,
                        &[BoundCheckSites::default(), BoundCheckSites::default()],
                    )
                    .map(|_| ())
                } else {
                    run_phase_single(&request, Phase::Proof, false, &BoundCheckSites::default())
                        .map(|_| ())
                }
            };
            let result = if cancelled {
                cancel_running(
                    &stand_in,
                    &stand_in.cancel,
                    [
                        filament_exact::CancelCause::Requested,
                        filament_exact::CancelCause::Deadline,
                    ],
                    run,
                )
            } else {
                // One member's timeout doubles for the group; both still start before it expires.
                // Starting includes creating and confirming the memory scope.
                harness.identity.ceilings.wall_clock = Duration::from_secs(2);
                let request = stand_in.request(&harness, harness.identity.ceilings.wall_clock);
                if grouped {
                    run_group(
                        &[(0, &request), (1, &request)],
                        Phase::Proof,
                        &[BoundCheckSites::default(), BoundCheckSites::default()],
                    )
                    .map(|_| ())
                } else {
                    run_phase_single(&request, Phase::Proof, false, &BoundCheckSites::default())
                        .map(|_| ())
                }
            };
            match (grouped, cancelled, result.unwrap_err()) {
                (true, true, KaniExecutionRefusal::CaptureRefused { refusal, .. }) => {
                    assert!(matches!(
                        *refusal,
                        KaniExecutionRefusal::BatchCancelled {
                            source: KaniCancellationSource::Requested,
                            members: 2
                        }
                    ))
                }
                (true, false, KaniExecutionRefusal::CaptureRefused { refusal, .. }) => {
                    assert!(matches!(
                        *refusal,
                        KaniExecutionRefusal::BatchTimedOut { members: 2, .. }
                    ))
                }
                (false, true, KaniExecutionRefusal::CaptureStopped { outcome, .. }) => {
                    assert!(matches!(
                        outcome,
                        KaniRunOutcome::Cancelled {
                            source: KaniCancellationSource::Requested
                        }
                    ))
                }
                (false, false, KaniExecutionRefusal::CaptureStopped { outcome, .. }) => {
                    assert!(matches!(
                        outcome,
                        KaniRunOutcome::Inconclusive {
                            reason: KaniInconclusiveReason::TimedOut
                        }
                    ))
                }
                (_, _, other) => panic!("original stopped kind lost: {other:?}"),
            }
            let events = observer.events.lock().unwrap();
            assert_eq!(events.len(), 1);
            assert!(events[0].pid > 0);
            assert!(events[0].stdout.is_none() && events[0].stderr.is_none());
            no_report_file(&stand_in);
        }
    }
}

#[derive(Debug)]
/// Fails the stdout poll of the proof launch only, so the version probe before it is read.
struct Unread {
    calls: std::path::PathBuf,
}
impl super::super::owners::PollOperation for Unread {
    fn poll(
        &self,
        fds: &mut [rustix::event::PollFd<'_>],
        timeout: Option<&rustix::time::Timespec>,
    ) -> Result<usize, rustix::io::Errno> {
        let ready = rustix::event::poll(fds, timeout)?;
        let calls = fs::read_to_string(&self.calls).unwrap_or_default();
        if calls.lines().any(|argument| argument == "--harness") {
            return Err(rustix::io::Errno::IO);
        }
        Ok(ready)
    }
}

#[test]
#[trace("FR-017-AC-69", "FR-017-AC-14", "FR-017-AC-19", "FR-017-AC-25")]
fn launch_observer_failure_retains_stream_and_report_refusals_without_prefixes() {
    let harness = member("a", "check", 4);
    for case in ["over-limit", "unread", "report"] {
        let oversized_report = vec![b' '; 16 * 1024 * 1024 + 1];
        let report = (case == "report").then_some(oversized_report.as_slice());
        let (mut stand_in, observer) = observed(
            StandIn::replaying("capture-refusal", report, "", 0),
            Some(Phase::Proof),
        );
        if case == "over-limit" {
            fs::write(
                stand_in.directory.join("console"),
                vec![b'x'; super::super::launch::CAPTURE_LIMIT + 1],
            )
            .unwrap();
        }
        if case == "unread" {
            let owners = stand_in
                .installation
                .owners()
                .with_stdout_poll(Arc::new(Unread {
                    calls: stand_in.directory.join("calls"),
                }));
            stand_in.installation =
                KaniInstallation::with_owners(stand_in.installation.launcher.clone(), owners)
                    .with_launch_observer(observer.clone());
        }
        let refusal = run_phase_single(
            &stand_in.request(&harness, T),
            Phase::Proof,
            false,
            &BoundCheckSites::default(),
        )
        .unwrap_err();
        let expected_code = match case {
            "over-limit" => Some(OUTPUT_OVER_LIMIT_CODE),
            "unread" => Some(OUTPUT_UNREAD_CODE),
            _ => None,
        };
        assert_eq!(refusal.code(), expected_code, "{case}: {refusal:?}");
        let KaniExecutionRefusal::CaptureRefused { refusal, error } = refusal else {
            panic!("both failures must survive")
        };
        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        assert!(matches!(
            (case, refusal.as_ref()),
            ("over-limit", KaniExecutionRefusal::OutputOverLimit { .. })
                | ("unread", KaniExecutionRefusal::OutputUnread { .. })
                | (
                    "report",
                    KaniExecutionRefusal::Report(KaniReportRefusal::TooLarge { .. })
                )
        ));
        let consumer = super::super::scalar::KaniScalarNativeError::Kani(
            KaniExecutionRefusal::CaptureRefused { refusal, error },
        );
        assert_eq!(
            consumer.class(),
            super::super::scalar::KaniScalarNativeErrorClass::EnvironmentFault
        );
        let events = observer.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        if case == "report" {
            assert!(matches!(
                events[0].report,
                Err(KaniReportRefusal::TooLarge { .. })
            ));
        } else {
            assert!(events[0].stdout.is_none() && events[0].stderr.is_none());
        }
        no_report_file(&stand_in);
    }
}

#[test]
#[trace("FR-017-AC-69", "FR-017-AC-63")]
fn launch_observer_failure_stops_proof_or_retains_proof_on_witness_failure() {
    for grouped in [false, true] {
        let harnesses = [member("a", "check", 4), member("b", "check", 4)];
        let count = if grouped { 2 } else { 1 };
        let entries = [
            entry("a::check", "Failure", &[FAILED]),
            entry("b::check", "Failure", &[FAILED]),
        ];
        let failed = batch_report(&entries[..count]);
        let console = if grouped {
            format!(
                "{}{}",
                block("a::check", "assertion", "a"),
                block("b::check", "assertion", "b")
            )
        } else {
            block("a::check", "assertion", "a")
        };
        for fail in [Phase::Proof, Phase::Witness] {
            let (stand_in, observer) = observed(
                StandIn::replaying_phases(
                    "capture-phases",
                    (Some(&failed), "", 1),
                    (Some(&failed), &console, 1),
                ),
                Some(fail),
            );
            stand_in.containing(&harnesses[..count].iter().collect::<Vec<_>>());
            let requests: Vec<_> = harnesses[..count]
                .iter()
                .map(|h| stand_in.request(h, T))
                .collect();
            let result = if grouped {
                execute_kani_obligations(&requests)
                    .unwrap()
                    .pop()
                    .unwrap()
                    .evidence
                    .map(|_| ())
            } else {
                execute_kani_obligation(&requests[0]).map(|_| ())
            };
            if fail == Phase::Proof {
                assert!(matches!(result, Err(KaniExecutionRefusal::Capture { .. })));
            } else {
                let Err(KaniExecutionRefusal::WitnessPhaseRefused {
                    refusal,
                    proof_evidence,
                }) = result
                else {
                    panic!("retain original proof")
                };
                assert!(matches!(*refusal, KaniExecutionRefusal::Capture { .. }));
                assert_eq!(proof_evidence.len(), count);
                assert!(!proof_evidence[0].checks.is_empty());
            }
            let events = observer.events.lock().unwrap();
            let expected = if fail == Phase::Proof {
                vec![Phase::Proof]
            } else {
                vec![Phase::Proof, Phase::Witness]
            };
            assert_eq!(
                events.iter().map(|event| event.phase).collect::<Vec<_>>(),
                expected
            );
            assert!(events.iter().all(|event| event.selections.len() == count));
            assert_eq!(
                stand_in.calls().len(),
                expected.len(),
                "no retry or dependent launch"
            );
            no_report_file(&stand_in);
        }
    }
}
