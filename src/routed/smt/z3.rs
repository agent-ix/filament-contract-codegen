// SPDX-License-Identifier: AGPL-3.0-or-later

//! Optional Z3 cross-check execution for FSL-authored temporal SMT queries.

use std::{ffi::OsString, path::Path};

use crate::kani::run::process::{ProcessError, ProcessFailurePhase};
use filament_exact::Cancel;
use fsl_replay::{CrossCheck, CrossCheckRun, CrossCheckVerdict, SmtQueryKind};
use ix_trace_rs::implements;

use super::{
    parse_solver_status, ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun, SolverStatus,
};

/// A Z3 invocation's kind, exact FSL query, and interpreted status.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Z3QueryResult {
    /// The query role selected by FSL.
    pub kind: SmtQueryKind,
    /// The exact bytes encoded by FSL and sent to Z3.
    pub query_bytes: Vec<u8>,
    /// The solver response for a started process.
    pub status: SolverStatus,
    /// The termination signal retained for a signaled child process.
    pub termination_signal: Option<i32>,
}

/// The aggregate result and the query invocations that support it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Z3CrossCheckResult {
    /// FSL's representation of the optional Z3 cross-check.
    pub run: CrossCheckRun,
    /// Started invocations in FSL query order. An unavailable start has no row.
    pub queries: Vec<Z3QueryResult>,
}

/// Run Z3 over the existing FSL-encoded temporal query records.
///
/// The caller supplies the same records sent to cvc5. Their bytes are passed
/// unchanged to Z3. Z3's verdict is only cross-check evidence and cannot settle
/// the proof itself.
#[implements("FR-290-AC-21")]
pub fn run_z3_cross_check(
    encoded: &[(SmtQueryKind, Vec<u8>)],
    executable: Option<&Path>,
    arguments: &[OsString],
    limits: ProcessLimits,
    cancel: &Cancel,
) -> Z3CrossCheckResult {
    let Some(executable) = executable else {
        return absent_result(Vec::new());
    };
    if encoded.is_empty() {
        return ran_result(Vec::new(), CrossCheckVerdict::Inconclusive);
    }
    run_encoded_queries(encoded.to_vec(), |query_bytes| {
        let process = match super::run_bounded_process(ProcessRequest {
            executable: executable.to_path_buf(),
            arguments: arguments.to_vec(),
            stdin: query_bytes.to_vec(),
            limits,
            cancel: cancel.clone(),
        }) {
            Ok(process) => process,
            Err(ProcessError::Io {
                phase: ProcessFailurePhase::Wait | ProcessFailurePhase::Other,
                ..
            }) => return Some((SolverStatus::ProcessFailed, None)),
            Err(ProcessError::Io { .. }) => return None,
        };
        if matches!(process.outcome, ProcessOutcome::MissingTool) {
            return None;
        }
        Some(status_for_process(&process))
    })
}

#[implements("FR-290-AC-21")]
fn status_for_process(process: &ProcessRun) -> (SolverStatus, Option<i32>) {
    match &process.outcome {
        ProcessOutcome::MissingTool => (SolverStatus::MissingTool, None),
        ProcessOutcome::InputOverLimit => {
            (SolverStatus::Stopped(super::ReachedLimit::InputBytes), None)
        }
        ProcessOutcome::TimedOut => (SolverStatus::Stopped(super::ReachedLimit::WallClock), None),
        ProcessOutcome::OutputOverLimit { .. } => (
            SolverStatus::Stopped(super::ReachedLimit::OutputBytes),
            None,
        ),
        ProcessOutcome::Cancelled { .. } => (SolverStatus::Cancelled, None),
        ProcessOutcome::Completed { success: true, .. } if process.started => (
            process
                .stdout
                .as_deref()
                .map_or(SolverStatus::MalformedResponse, parse_solver_status),
            None,
        ),
        ProcessOutcome::Completed {
            success: false,
            signal,
            ..
        } => (SolverStatus::ProcessFailed, *signal),
        ProcessOutcome::Completed { .. }
        | ProcessOutcome::OutputUnread { .. }
        | ProcessOutcome::InputUnread { .. } => (SolverStatus::ProcessFailed, None),
    }
}

#[implements("FR-290-AC-21")]
fn run_encoded_queries(
    encoded: Vec<(SmtQueryKind, Vec<u8>)>,
    mut invoke: impl FnMut(&[u8]) -> Option<(SolverStatus, Option<i32>)>,
) -> Z3CrossCheckResult {
    let mut queries = Vec::with_capacity(encoded.len());
    for (kind, query_bytes) in encoded {
        let Some((status, termination_signal)) = invoke(&query_bytes) else {
            return absent_result(queries);
        };
        let result = Z3QueryResult {
            kind,
            query_bytes,
            status,
            termination_signal,
        };
        let sat = result.status == SolverStatus::Sat;
        queries.push(result);
        if sat {
            return ran_result(queries, CrossCheckVerdict::Refuted);
        }
    }
    let verdict = if queries
        .iter()
        .all(|query| query.status == SolverStatus::Unsat)
    {
        CrossCheckVerdict::Proved
    } else {
        CrossCheckVerdict::Inconclusive
    };
    ran_result(queries, verdict)
}

fn absent_result(queries: Vec<Z3QueryResult>) -> Z3CrossCheckResult {
    Z3CrossCheckResult {
        run: CrossCheckRun::Absent {
            tool: "z3".to_owned(),
        },
        queries,
    }
}

fn ran_result(queries: Vec<Z3QueryResult>, verdict: CrossCheckVerdict) -> Z3CrossCheckResult {
    Z3CrossCheckResult {
        run: CrossCheckRun::Ran(CrossCheck {
            tool: "z3".to_owned(),
            verdict,
        }),
        queries,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, num::NonZeroUsize, time::Duration};

    use fsl_replay::{CrossCheckRun, CrossCheckVerdict, SmtQueryKind};
    use ix_trace_rs::trace;

    use super::{run_encoded_queries, run_z3_cross_check, status_for_process, Z3QueryResult};
    use crate::kani::run::process::{ProcessOutcome, ProcessRun};
    use crate::routed::smt::{ProcessLimits, SolverStatus};

    /// Rust test-double for a Z3 process: records exact stdin and returns queued statuses.
    struct Z3Double {
        responses: Vec<Option<(SolverStatus, Option<i32>)>>,
        queries: RefCell<Vec<Vec<u8>>>,
    }

    impl Z3Double {
        fn new(responses: Vec<Option<SolverStatus>>) -> Self {
            Self {
                responses: responses
                    .into_iter()
                    .map(|response| response.map(|status| (status, None)))
                    .collect(),
                queries: RefCell::new(Vec::new()),
            }
        }

        fn invoke(&self, query: &[u8]) -> Option<(SolverStatus, Option<i32>)> {
            let mut queries = self.queries.borrow_mut();
            queries.push(query.to_vec());
            self.responses.get(queries.len() - 1).copied().flatten()
        }
    }

    fn encoded() -> Vec<(SmtQueryKind, Vec<u8>)> {
        vec![
            (
                SmtQueryKind::InductionBase { depth: 2 },
                b"base bytes".to_vec(),
            ),
            (
                SmtQueryKind::InductionStep { depth: 2 },
                b"step bytes".to_vec(),
            ),
        ]
    }

    fn verdict(result: &super::Z3CrossCheckResult) -> Option<CrossCheckVerdict> {
        match &result.run {
            CrossCheckRun::Ran(check) => Some(check.verdict),
            CrossCheckRun::Absent { .. } => None,
        }
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_unconfigured_is_absent_without_starting_a_query() {
        let result = run_z3_cross_check(
            &encoded(),
            None,
            &[],
            ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
            },
            &filament_exact::Cancel::new(),
        );
        assert_eq!(
            result.run,
            CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
        assert!(result.queries.is_empty());
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_preserves_bytes_and_proves_only_when_all_queries_are_unsat() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unsat), Some(SolverStatus::Unsat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Proved));
        assert_eq!(
            *double.queries.borrow(),
            vec![b"base bytes".to_vec(), b"step bytes".to_vec()]
        );
        assert_eq!(result.queries.len(), 2);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_short_circuits_base_sat_before_step() {
        let double = Z3Double::new(vec![Some(SolverStatus::Sat), Some(SolverStatus::Unsat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Refuted));
        assert_eq!(*double.queries.borrow(), vec![b"base bytes".to_vec()]);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_unknown_base_then_sat_step_is_refuted() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unknown), Some(SolverStatus::Sat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Refuted));
        assert_eq!(double.queries.borrow().len(), 2);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_sat_on_step_refutes_after_unsat_base() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unsat), Some(SolverStatus::Sat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Refuted));
        assert_eq!(double.queries.borrow().len(), 2);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_has_no_sat_means_non_unsat_results_are_inconclusive() {
        let double = Z3Double::new(vec![
            Some(SolverStatus::Stopped(
                crate::routed::smt::ReachedLimit::WallClock,
            )),
            Some(SolverStatus::Unsat),
        ]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        let _query_shape: Vec<Z3QueryResult> = result.queries;
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_signal_termination_is_inconclusive_and_retains_the_signal() {
        let double = ProcessRun {
            executable: "/usr/bin/z3".into(),
            arguments: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
            },
            started: true,
            stdout: Some(Vec::new()),
            stderr: Some(Vec::new()),
            outcome: ProcessOutcome::Completed {
                success: false,
                exit_code: None,
                signal: Some(9),
            },
        };
        let response = status_for_process(&double);
        let result = run_encoded_queries(encoded(), |_| Some(response));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(result.queries[0].status, SolverStatus::ProcessFailed);
        assert_eq!(result.queries[0].termination_signal, Some(9));
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_start_failure_discards_partial_verdict_as_absent() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unsat), None]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(
            result.run,
            CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
        assert_eq!(result.queries.len(), 1);
        assert_eq!(double.queries.borrow().len(), 2);
    }
}
