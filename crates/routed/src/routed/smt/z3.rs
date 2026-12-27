// SPDX-License-Identifier: AGPL-3.0-or-later

//! Optional Z3 cross-check execution for FSL-authored temporal SMT queries.

use std::{ffi::OsString, num::NonZeroU64, path::PathBuf};

use crate::replay::{CrossCheck, CrossCheckRun, CrossCheckVerdict, SmtQueryKind};
use filament_exact::Cancel;
#[cfg(test)]
use filament_process_runner::process::{ProcessError, ProcessFailurePhase};
use filament_process_runner::version::ToolVersionSet;
use fsl_analyze::analyze::BackendTool;
use fsl_analyze::provider::InductionQueryPart;
use fsl_replay_base::limits::SmtRunLimits;
use fsl_replay_base::outcome::accounting::AccountingError;
use ix_trace_rs::implements;

use super::execution::{CheckedSolver, CheckedSolverRun, ItemBudget, SolverRunLimits, SolverTool};
use super::refinement::RefinementRole;
use super::{
    next_attempt, ProcessLimits, ProcessOutcome, ProcessRun, SolverRunError, SolverStatus,
};
#[cfg(test)]
use super::{run_query_bytes_with, ProcessRequest};

const Z3_TOOL: &str = "z3";

/// A Z3 invocation's kind, exact FSL query, and interpreted status.
#[derive(Debug)]
pub struct Z3QueryResult<Kind = SmtQueryKind> {
    /// The query role selected by FSL.
    pub kind: Kind,
    /// The distinct CG invocation identity for this cross-check.
    pub attempt: NonZeroU64,
    /// The exact bytes encoded by FSL and sent to Z3.
    pub query_bytes: Vec<u8>,
    /// The solver response for a started process.
    pub status: SolverStatus,
    /// The termination signal retained for a signaled child process.
    pub termination_signal: Option<i32>,
    /// The complete bounded-process record, absent when the process layer returns an error.
    pub process: Option<ProcessRun>,
    /// The observed version independently confirmed before the query.
    pub checked_version: Option<ToolVersionSet>,
    /// Typed probe or process failure when no query process record is available.
    pub process_error: Option<SolverRunError>,
}

/// The aggregate result and the query invocations that support it.
#[derive(Debug)]
pub struct Z3CrossCheckResult<Kind = SmtQueryKind> {
    /// FSL's representation of the optional Z3 cross-check.
    pub run: CrossCheckRun,
    /// Query attempts in FSL order. A probe refusal retains its typed failure
    /// without a query process record. A completed or stopped query retains its
    /// bounded process record.
    pub queries: Vec<Z3QueryResult<Kind>>,
}

impl<Kind> Z3CrossCheckResult<Kind> {
    pub(super) fn checked_tool(&self) -> Result<Option<BackendTool>, AccountingError> {
        checked_z3_tool(
            self.queries
                .iter()
                .map(|query| (query.process.as_ref(), query.checked_version.as_ref())),
        )
    }
}

/// Project the single checked identity shared by the item's started Z3 queries.
#[implements("FR-058-AC-11")]
pub(super) fn checked_z3_tool<'a>(
    runs: impl IntoIterator<Item = (Option<&'a ProcessRun>, Option<&'a ToolVersionSet>)>,
) -> Result<Option<BackendTool>, AccountingError> {
    let mut checked = None;
    for (process, version) in runs {
        if !process.is_some_and(|process| process.started) {
            continue;
        }
        let Some([version]) = version.map(ToolVersionSet::versions) else {
            return Err(AccountingError::Identity);
        };
        if version.component() != Z3_TOOL || checked.is_some_and(|prior| prior != version) {
            return Err(AccountingError::Identity);
        }
        checked = Some(version);
    }
    checked
        .map(|version| BackendTool::new(version.component(), version.release()))
        .transpose()
        .map_err(|_| AccountingError::Identity)
}

struct Z3Invocation {
    status: SolverStatus,
    termination_signal: Option<i32>,
    process: Option<ProcessRun>,
    version: Option<ToolVersionSet>,
    error: Option<SolverRunError>,
}

/// Caller-selected Z3 executable and its separate argument vector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Z3SolverSelection {
    /// Absolute executable path chosen by the caller.
    pub executable: PathBuf,
    /// Arguments passed directly to Z3, without shell interpretation.
    pub arguments: Vec<OsString>,
}

/// Run Z3 over the existing FSL-encoded temporal query records.
///
/// The caller supplies the same records sent to cvc5. Their bytes are passed
/// unchanged to Z3. Z3's verdict is only cross-check evidence and cannot settle
/// the proof itself.
#[implements("FR-290-AC-21")]
pub fn run_z3_cross_check(
    encoded: &[(SmtQueryKind, Vec<u8>)],
    selection: Option<&Z3SolverSelection>,
    limits: ProcessLimits,
    cancel: &Cancel,
) -> Z3CrossCheckResult {
    run_z3_cross_check_with_budget(
        encoded,
        selection,
        &mut ItemBudget::new(SolverRunLimits {
            process: limits,
            deadline: None,
            query: SmtRunLimits::default(),
        }),
        cancel,
    )
}

#[implements("FR-290-AC-21", "FR-045-AC-3", "FR-045-AC-8")]
pub(super) fn run_z3_cross_check_with_budget<Kind: CrossCheckRole + Clone>(
    encoded: &[(Kind, Vec<u8>)],
    selection: Option<&Z3SolverSelection>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
) -> Z3CrossCheckResult<Kind> {
    run_z3_cross_check_with_budget_and_attempt(encoded, selection, budget, cancel, None)
}

#[implements("FR-290-AC-21", "FR-045-AC-3", "FR-045-AC-8")]
pub(super) fn run_z3_cross_check_with_budget_and_attempt<Kind: CrossCheckRole + Clone>(
    encoded: &[(Kind, Vec<u8>)],
    selection: Option<&Z3SolverSelection>,
    budget: &mut ItemBudget,
    cancel: &Cancel,
    first_attempt: Option<NonZeroU64>,
) -> Z3CrossCheckResult<Kind> {
    let Some(selection) = selection else {
        return absent_result(Vec::new());
    };
    let mut solver = CheckedSolver::new(SolverTool::Z3, &selection.executable);
    run_encoded_queries_with_attempt(encoded.iter().cloned(), first_attempt, |bytes| {
        let CheckedSolverRun {
            process,
            status,
            version,
            process_error,
            ..
        } = solver
            .run_query(selection.arguments.clone(), bytes, budget, cancel.clone())
            .unwrap_or_else(|error| CheckedSolverRun::refused(error, cancel));
        Some(Z3Invocation {
            status,
            termination_signal: process.as_ref().and_then(termination_signal),
            process,
            version,
            error: process_error,
        })
    })
}

pub(super) trait CrossCheckRole {
    fn sat_verdict(&self) -> CrossCheckVerdict;
}

impl CrossCheckRole for SmtQueryKind {
    fn sat_verdict(&self) -> CrossCheckVerdict {
        match self {
            Self::Unrolling { .. } | Self::InductionBase { .. } => CrossCheckVerdict::Refuted,
            Self::InductionStep { .. } => CrossCheckVerdict::Inconclusive,
        }
    }
}

impl CrossCheckRole for RefinementRole {
    fn sat_verdict(&self) -> CrossCheckVerdict {
        match self {
            Self::Base => CrossCheckVerdict::Refuted,
            Self::Step { .. } => CrossCheckVerdict::Inconclusive,
        }
    }
}

impl CrossCheckRole for InductionQueryPart {
    fn sat_verdict(&self) -> CrossCheckVerdict {
        match self {
            Self::Base => CrossCheckVerdict::Refuted,
            Self::Step | Self::BaseWitness | Self::StepWitness => CrossCheckVerdict::Inconclusive,
        }
    }
}

#[implements("FR-290-AC-21", "FR-045-AC-3")]
#[cfg(test)]
pub(super) fn run_z3_cross_check_with(
    encoded: &[(SmtQueryKind, Vec<u8>)],
    selection: Option<&Z3SolverSelection>,
    limits: ProcessLimits,
    cancel: &Cancel,
    mut invoke: impl FnMut(ProcessRequest) -> Result<ProcessRun, ProcessError>,
) -> Z3CrossCheckResult {
    let Some(selection) = selection else {
        return absent_result(Vec::new());
    };
    run_encoded_queries(encoded.iter().cloned(), |query_bytes| {
        let (status, process) = match run_query_bytes_with(
            query_bytes,
            selection.executable.clone(),
            selection.arguments.clone(),
            limits,
            cancel.clone(),
            &mut invoke,
        ) {
            Ok(result) => result,
            Err(
                error @ SolverRunError::Process(ProcessError::Io {
                    phase:
                        ProcessFailurePhase::CaptureSetup
                        | ProcessFailurePhase::Wait
                        | ProcessFailurePhase::Other,
                    ..
                }),
            ) => {
                return Some(Z3Invocation {
                    status: SolverStatus::ProcessFailed,
                    termination_signal: None,
                    process: None,
                    version: None,
                    error: Some(error),
                });
            }
            Err(_) => return None,
        };
        Some(Z3Invocation {
            status,
            termination_signal: termination_signal(&process),
            process: Some(process),
            version: None,
            error: None,
        })
    })
}

#[implements("FR-290-AC-16", "FR-290-AC-21", "FR-045-AC-3")]
#[cfg(test)]
fn status_for_process(process: &ProcessRun) -> (SolverStatus, Option<i32>) {
    (
        super::solver_process_status(process),
        termination_signal(process),
    )
}

fn termination_signal(process: &ProcessRun) -> Option<i32> {
    match &process.outcome {
        ProcessOutcome::Completed {
            success: false,
            signal,
            ..
        } => *signal,
        _ => None,
    }
}

#[implements("FR-290-AC-21")]
#[cfg(test)]
fn run_encoded_queries<Kind: CrossCheckRole>(
    encoded: impl IntoIterator<Item = (Kind, Vec<u8>)>,
    invoke: impl FnMut(&[u8]) -> Option<Z3Invocation>,
) -> Z3CrossCheckResult<Kind> {
    run_encoded_queries_with_attempt(encoded, None, invoke)
}

#[implements("FR-290-AC-21")]
fn run_encoded_queries_with_attempt<Kind: CrossCheckRole>(
    encoded: impl IntoIterator<Item = (Kind, Vec<u8>)>,
    mut first_attempt: Option<NonZeroU64>,
    mut invoke: impl FnMut(&[u8]) -> Option<Z3Invocation>,
) -> Z3CrossCheckResult<Kind> {
    let mut queries = Vec::new();
    for (kind, query_bytes) in encoded {
        let Ok(attempt) = first_attempt.take().map_or_else(next_attempt, Ok) else {
            return absent_result(queries);
        };
        let Some(invocation) = invoke(&query_bytes) else {
            return absent_result(queries);
        };
        let result = Z3QueryResult {
            kind,
            attempt,
            query_bytes,
            status: invocation.status,
            termination_signal: invocation.termination_signal,
            process: invocation.process,
            checked_version: invocation.version,
            process_error: invocation.error,
        };
        let sat_verdict = (result.status == SolverStatus::Sat).then(|| result.kind.sat_verdict());
        let unavailable = result.status == SolverStatus::MissingTool
            || matches!(&result.process_error, Some(SolverRunError::Version(_)));
        let admission_stop = matches!(
            result.status,
            SolverStatus::StoppedAtInputLimit | SolverStatus::StoppedAtOutputLimit
        ) && !result.process.as_ref().is_some_and(|run| run.started);
        queries.push(result);
        if unavailable {
            return absent_result(queries);
        }
        if admission_stop {
            return if queries
                .iter()
                .any(|query| query.process.as_ref().is_some_and(|run| run.started))
            {
                ran_result(queries, CrossCheckVerdict::Inconclusive)
            } else {
                absent_result(queries)
            };
        }
        if let Some(verdict) = sat_verdict {
            return ran_result(queries, verdict);
        }
    }
    let verdict = if !queries.is_empty()
        && queries
            .iter()
            .all(|query| query.status == SolverStatus::Unsat)
    {
        CrossCheckVerdict::Proved
    } else {
        CrossCheckVerdict::Inconclusive
    };
    ran_result(queries, verdict)
}

fn absent_result<Kind>(queries: Vec<Z3QueryResult<Kind>>) -> Z3CrossCheckResult<Kind> {
    Z3CrossCheckResult {
        run: cross_check_run(None),
        queries,
    }
}

fn ran_result<Kind>(
    queries: Vec<Z3QueryResult<Kind>>,
    verdict: CrossCheckVerdict,
) -> Z3CrossCheckResult<Kind> {
    Z3CrossCheckResult {
        run: cross_check_run(Some(verdict)),
        queries,
    }
}

fn cross_check_run(verdict: Option<CrossCheckVerdict>) -> CrossCheckRun {
    let tool = Z3_TOOL.to_owned();
    match verdict {
        Some(verdict) => CrossCheckRun::Ran(CrossCheck { tool, verdict }),
        None => CrossCheckRun::Absent { tool },
    }
}

pub(super) fn single_cross_check(status: Option<SolverStatus>) -> CrossCheckRun {
    cross_check_run(match status {
        None | Some(SolverStatus::MissingTool) => None,
        Some(SolverStatus::Sat) => Some(CrossCheckVerdict::Refuted),
        Some(SolverStatus::Unsat) => Some(CrossCheckVerdict::Proved),
        Some(_) => Some(CrossCheckVerdict::Inconclusive),
    })
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        num::{NonZeroU64, NonZeroUsize},
        time::Duration,
    };

    use crate::replay::{CrossCheckRun, CrossCheckVerdict, SmtQueryKind};
    use fsl_analyze::provider::InductionQueryPart;
    use ix_trace_rs::trace;

    use super::{
        run_encoded_queries, run_z3_cross_check, status_for_process, Z3Invocation, Z3QueryResult,
    };
    use crate::routed::smt::{ProcessLimits, SolverStatus};
    use filament_process_runner::process::{
        run_bounded_process, ProcessError, ProcessFailurePhase, ProcessOutcome, ProcessRequest,
        ProcessRun,
    };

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

        fn invoke(&self, query: &[u8]) -> Option<Z3Invocation> {
            let mut queries = self.queries.borrow_mut();
            queries.push(query.to_vec());
            self.responses
                .get(queries.len() - 1)
                .copied()
                .flatten()
                .map(|(status, termination_signal)| Z3Invocation {
                    status,
                    termination_signal,
                    process: None,
                    version: None,
                    error: None,
                })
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

    fn verdict<Kind>(result: &super::Z3CrossCheckResult<Kind>) -> Option<CrossCheckVerdict> {
        match &result.run {
            CrossCheckRun::Ran(check) => Some(check.verdict),
            CrossCheckRun::Absent { .. } => None,
        }
    }

    #[test]
    #[trace("FR-058-AC-11", "FSpec-FR-331-AC-104")]
    fn checked_tool_requires_a_started_query_with_one_consistent_version() {
        use filament_process_runner::version::{ToolVersion, ToolVersionSet};
        use fsl_replay_base::outcome::accounting::AccountingError;

        let process = |started| ProcessRun {
            executable: "/fixture/z3".into(),
            arguments: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::MIN,
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::MIN,
                memory_bytes: None,
            },
            started,
            stdout: None,
            stderr: None,
            memory_enforcement_error: None,
            outcome: if started {
                ProcessOutcome::TimedOut
            } else {
                ProcessOutcome::MissingTool
            },
        };
        let stopped = process(true);
        let never_started = process(false);
        let z3 = ToolVersionSet::new([ToolVersion::new("z3", "4.16.0")]);
        let different = ToolVersionSet::new([ToolVersion::new("z3", "4.15.0")]);
        let wrong_tool = ToolVersionSet::new([ToolVersion::new("cvc5", "1.4.2")]);
        let ambiguous = ToolVersionSet::new([
            ToolVersion::new("z3", "4.16.0"),
            ToolVersion::new("z3", "4.15.0"),
        ]);
        let only_unstarted = [(None, Some(&z3)), (Some(&never_started), Some(&z3))];
        assert_eq!(super::checked_z3_tool(only_unstarted), Ok(None));
        let tool = super::checked_z3_tool([
            (Some(&stopped), Some(&z3)),
            (Some(&never_started), Some(&different)),
            (Some(&stopped), Some(&z3)),
        ])
        .unwrap()
        .unwrap();
        assert_eq!((tool.name(), tool.version()), ("z3", "4.16.0"));
        for other in [None, Some(&different), Some(&wrong_tool), Some(&ambiguous)] {
            assert_eq!(
                super::checked_z3_tool([(Some(&stopped), Some(&z3)), (Some(&stopped), other)]),
                Err(AccountingError::Identity)
            );
        }
    }

    #[test]
    #[trace("FR-058-AC-6", "FR-058-AC-12")]
    fn paired_refinement_queries_keep_their_native_roles_and_distinct_attempts() {
        use crate::routed::smt::refinement::RefinementRole;

        let encoded = [
            (RefinementRole::Base, b"initial query".to_vec()),
            (RefinementRole::Step { row: 6 }, b"step query".to_vec()),
        ];
        for (step_status, comparison) in [
            (SolverStatus::Unsat, CrossCheckVerdict::Proved),
            (SolverStatus::Sat, CrossCheckVerdict::Inconclusive),
        ] {
            let double = Z3Double::new(vec![Some(SolverStatus::Unsat), Some(step_status)]);
            let result = run_encoded_queries(encoded.iter().cloned(), |bytes| double.invoke(bytes));
            assert_eq!(result.queries.len(), encoded.len());
            assert!(result
                .queries
                .iter()
                .zip(&encoded)
                .all(|(observed, (role, bytes))| {
                    &observed.kind == role && &observed.query_bytes == bytes
                }));
            assert_ne!(result.queries[0].attempt, result.queries[1].attempt);
            assert_eq!(verdict(&result), Some(comparison));
        }
    }

    #[test]
    #[trace("FR-058-AC-6", "FR-058-AC-9")]
    fn authored_induction_step_sat_is_inconclusive_after_unsat_base() {
        let encoded = [
            (InductionQueryPart::Base, b"authored base".to_vec()),
            (InductionQueryPart::Step, b"authored step".to_vec()),
        ];
        let double = Z3Double::new(vec![Some(SolverStatus::Unsat), Some(SolverStatus::Sat)]);
        let result = run_encoded_queries(encoded, |bytes| double.invoke(bytes));
        assert_eq!(result.queries.len(), 2);
        assert_eq!(result.queries[1].kind, InductionQueryPart::Step);
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_unconfigured_is_absent_without_starting_a_query() {
        let result = run_z3_cross_check(
            &encoded(),
            None,
            ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                memory_bytes: None,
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
    fn z3_double_unknown_base_then_sat_step_is_inconclusive() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unknown), Some(SolverStatus::Sat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(double.queries.borrow().len(), 2);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn temporal_and_hyper_step_sat_is_inconclusive_after_unsat_base() {
        let double = Z3Double::new(vec![Some(SolverStatus::Unsat), Some(SolverStatus::Sat)]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(double.queries.borrow().len(), 2);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_has_no_sat_means_non_unsat_results_are_inconclusive() {
        let double = Z3Double::new(vec![
            Some(SolverStatus::StoppedAtWallClockLimit),
            Some(SolverStatus::Unsat),
        ]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        let _query_shape: Vec<Z3QueryResult> = result.queries;
    }

    #[trace("FR-290-AC-21", "TC-059", "FR-045-AC-3")]
    #[test]
    fn z3_memory_limit_stop_is_typed_and_aggregates_as_inconclusive() {
        let double = Z3Double::new(vec![
            Some(SolverStatus::StoppedAtMemoryLimit),
            Some(SolverStatus::Unsat),
        ]);
        let result = run_encoded_queries(encoded(), |query| double.invoke(query));

        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(result.queries.len(), 2);
        assert_eq!(result.queries[0].status, SolverStatus::StoppedAtMemoryLimit);
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_double_signal_termination_is_inconclusive_and_retains_the_signal() {
        let double = run_bounded_process(ProcessRequest {
            executable: std::env::current_exe().expect("unit test executable path is available"),
            arguments: vec![
                "--exact".into(),
                "routed::smt::z3::tests::rust_signal_double_process_entry".into(),
                "--nocapture".into(),
            ],
            stdin: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(5),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                memory_bytes: None,
            },
            cancel: filament_exact::Cancel::new(),
        })
        .expect("Rust test double runs as a bounded child");
        assert!(double.started);
        assert!(matches!(
            &double.outcome,
            ProcessOutcome::Completed {
                success: false,
                signal: Some(9),
                ..
            }
        ));
        let (status, termination_signal) = status_for_process(&double);
        let mut process = Some(double);
        let result = run_encoded_queries(
            vec![(
                SmtQueryKind::InductionBase { depth: 2 },
                b"base bytes".to_vec(),
            )],
            |_| {
                Some(Z3Invocation {
                    status,
                    termination_signal,
                    process: process.take(),
                    version: None,
                    error: None,
                })
            },
        );
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(result.queries[0].status, SolverStatus::ProcessFailed);
        assert_eq!(result.queries[0].termination_signal, Some(9));
        assert!(matches!(
            result.queries[0]
                .process
                .as_ref()
                .map(|process| &process.outcome),
            Some(ProcessOutcome::Completed {
                signal: Some(9),
                ..
            })
        ));
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn rust_signal_double_process_entry() {
        let arguments: Vec<_> = std::env::args().collect();
        if !arguments.windows(2).any(|pair| {
            pair[0] == "--exact"
                && pair[1] == "routed::smt::z3::tests::rust_signal_double_process_entry"
        }) {
            return;
        }
        let process_group = rustix::process::Pid::from_raw(std::process::id() as i32)
            .expect("the test process id fits rustix Pid");
        rustix::process::kill_process_group(process_group, rustix::process::Signal::KILL)
            .expect("the test child can signal its isolated process group");
        std::thread::sleep(Duration::from_secs(30));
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

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_pre_spawn_errors_are_absent_without_a_process_row() {
        for phase in [ProcessFailurePhase::Selection, ProcessFailurePhase::Spawn] {
            let selection = super::Z3SolverSelection {
                executable: "/test/z3".into(),
                arguments: Vec::new(),
            };
            let result = super::run_z3_cross_check_with(
                &encoded(),
                Some(&selection),
                ProcessLimits {
                    input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                    wall_clock: Duration::from_secs(1),
                    output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                    memory_bytes: None,
                },
                &filament_exact::Cancel::new(),
                move |_request| {
                    Err(ProcessError::Io {
                        phase,
                        source: std::io::Error::other("test pre-spawn failure"),
                    })
                },
            );
            assert_eq!(
                result.run,
                CrossCheckRun::Absent {
                    tool: "z3".to_owned()
                }
            );
            assert!(result.queries.is_empty());
        }
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_wait_error_is_inconclusive_without_a_process_record() {
        let selection = super::Z3SolverSelection {
            executable: "/test/z3".into(),
            arguments: Vec::new(),
        };
        let result = super::run_z3_cross_check_with(
            &encoded(),
            Some(&selection),
            ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                memory_bytes: None,
            },
            &filament_exact::Cancel::new(),
            |_request| {
                Err(ProcessError::Io {
                    phase: ProcessFailurePhase::Wait,
                    source: std::io::Error::other("test wait failure"),
                })
            },
        );
        assert_eq!(verdict(&result), Some(CrossCheckVerdict::Inconclusive));
        assert_eq!(result.queries.len(), 2);
        assert!(result.queries.iter().all(|query| {
            query.status == SolverStatus::ProcessFailed && query.process.is_none()
        }));
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_missing_tool_record_is_retained_but_aggregate_is_absent() {
        let process = ProcessRun {
            executable: "/missing/z3".into(),
            arguments: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                memory_bytes: None,
            },
            started: false,
            stdout: None,
            stderr: None,
            memory_enforcement_error: None,
            outcome: ProcessOutcome::MissingTool,
        };
        let (status, termination_signal) = status_for_process(&process);
        let mut process = Some(process);
        let result = run_encoded_queries(encoded(), |_| {
            Some(Z3Invocation {
                status,
                termination_signal,
                process: process.take(),
                version: None,
                error: None,
            })
        });
        assert_eq!(
            result.run,
            CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
        assert_eq!(result.queries.len(), 1);
        assert_eq!(result.queries[0].status, SolverStatus::MissingTool);
        assert!(matches!(
            result.queries[0].process.as_ref().map(|run| &run.outcome),
            Some(ProcessOutcome::MissingTool)
        ));
    }

    #[trace("FR-290-AC-21")]
    #[test]
    fn z3_memory_enforcement_unavailable_is_retained_in_the_process_record() {
        let process = ProcessRun {
            executable: "/test/z3".into(),
            arguments: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
                wall_clock: Duration::from_secs(1),
                output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
                memory_bytes: Some(NonZeroU64::new(1024).expect("positive memory limit")),
            },
            started: false,
            stdout: None,
            stderr: None,
            memory_enforcement_error: None,
            outcome: ProcessOutcome::MemoryEnforcementUnavailable {
                detail: "no hard process-group memory scope".into(),
            },
        };
        let (status, termination_signal) = status_for_process(&process);
        assert_eq!(status, SolverStatus::MemoryEnforcementUnavailable);
        let mut process = Some(process);
        let result = run_encoded_queries(encoded(), |_| {
            Some(Z3Invocation {
                status,
                termination_signal,
                process: process.take(),
                version: None,
                error: None,
            })
        });

        assert_eq!(result.queries.len(), 2);
        assert_eq!(
            result.queries[0].status,
            SolverStatus::MemoryEnforcementUnavailable
        );
        assert!(matches!(
            result.queries[0].process.as_ref().map(|run| &run.outcome),
            Some(ProcessOutcome::MemoryEnforcementUnavailable { detail })
                if detail == "no hard process-group memory scope"
        ));
    }
}
