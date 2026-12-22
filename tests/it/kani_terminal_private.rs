//! Private orchestration: reuse bounded report stand-ins without reversing kani layer imports.
use crate::kani::{
    run::execute::batch_tests::no_verdict_diagnostics::failure_cause, terminal::run_terminal_value,
};
use fsl_replay::{Certification, IncompleteCause, ProofBasis, TerminalValue};
use ix_trace_rs::trace;

#[trace(
    "FR-017-AC-37",
    "FR-029-AC-32",
    "FR-029-AC-33",
    "FR-029-AC-34",
    "TC-027",
    "TC-040"
)]
#[test]
fn bounded_single_reports_project_resource_causes_and_keep_other_failures() {
    failure_cause::single_failure_reports(|status, evidence| {
        assert!(
            evidence.checks.is_empty(),
            "fixture {status} has no listed checks"
        );
        let projected = run_terminal_value(evidence, None);
        match status {
            "out_of_memory" => assert!(matches!(
                projected,
                Ok(TerminalValue::Incomplete(
                    IncompleteCause::ResourceExhausted
                ))
            )),
            "timeout" => assert!(matches!(
                projected,
                Ok(TerminalValue::Incomplete(IncompleteCause::TimedOut))
            )),
            _ => assert!(matches!(projected, Ok(TerminalValue::Failed))),
        }
    });
}

#[trace("FR-017-AC-38", "FR-029-AC-32", "TC-027", "TC-040")]
#[test]
fn bounded_failed_check_reports_keep_both_absent_cause_shapes_failed() {
    failure_cause::unattributed_failure_reports(|label, evidence| {
        assert!(
            !evidence.checks.is_empty(),
            "fixture {label} lists a failed assertion"
        );
        assert!(
            matches!(
                run_terminal_value(evidence, None),
                Ok(TerminalValue::Failed)
            ),
            "fixture {label}"
        );
    });
}

#[trace("FR-017-AC-39", "FR-029-AC-33", "TC-043", "TC-040")]
#[test]
fn bounded_five_member_batch_keeps_classifications_and_agrees_on_timeouts() {
    failure_cause::batch_failure_reports(|evidence| {
        let projected = evidence
            .iter()
            .map(|member| run_terminal_value(member, None).unwrap())
            .collect::<Vec<_>>();
        let [
            proved,
            failed_first,
            timeout_first,
            timeout_second,
            failed_second,
        ] = projected.as_slice()
        else {
            panic!("expected five terminal projections");
        };
        assert!(matches!(
            proved,
            TerminalValue::Proved {
                basis: ProofBasis::Checks { success_checks },
                certification: Certification::Uncertified
            } if *success_checks == evidence[0].success_checks
        ));
        assert!(matches!(failed_first, TerminalValue::Failed));
        assert!(matches!(
            timeout_first,
            TerminalValue::Incomplete(IncompleteCause::TimedOut)
        ));
        assert!(matches!(
            timeout_second,
            TerminalValue::Incomplete(IncompleteCause::TimedOut)
        ));
        assert!(matches!(failed_second, TerminalValue::Failed));
        assert!(evidence[0].success_checks > 0);
    });
}

#[trace("FR-017-AC-40", "FR-029-AC-32", "FR-029-AC-35", "TC-027", "TC-040")]
#[test]
fn bounded_cause_changes_only_terminal_projection_and_retains_evidence() {
    failure_cause::cause_independent_classification(|status, evidence| {
        let before = evidence.clone();
        let projected = run_terminal_value(evidence, None);
        match status {
            "out_of_memory" => assert!(matches!(
                projected,
                Ok(TerminalValue::Incomplete(
                    IncompleteCause::ResourceExhausted
                ))
            )),
            "exit_code_64" | "cbmc_exploded" => {
                assert!(matches!(projected, Ok(TerminalValue::Failed)))
            }
            _ => panic!("unexpected fixture {status}"),
        }
        assert_eq!(evidence, &before);
    });
}
