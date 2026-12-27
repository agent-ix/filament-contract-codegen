//! CG-owned solver execution evidence for FSL-authored SMT queries (FR-045).
//!
//! This module classifies only the producer's two associated solver records.
//! FSL owns the query encoder, inductive method outcome and terminal record.

use std::{
    ffi::OsString,
    fmt,
    num::NonZeroU64,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use filament_exact::Cancel;
use ix_trace_rs::implements;

use filament_process_runner::process::{ProcessError, ProcessOutcome, ProcessRequest, ProcessRun};
use filament_process_runner::version::{ToolVersionSet, VersionCheckError};
use fsl_replay_base::limits::SmtRunLimits;

pub use crate::replay::SolverStatus;
pub use execution::SolverProbeError;
pub use filament_process_runner::process::ProcessLimits;
pub use provider::linked_smt_engine;

mod execution;
mod induction;
mod provider;
pub mod scalar;
pub mod temporal;
pub mod z3;

/// The exact FSL-owned selection and query bytes requested by the caller.
///
/// The caller supplies authoritative identity types for product, item,
/// instance and query kind. CG retains them without deriving or hashing an
/// identity. The selected depth is nonzero and the exact bytes are retained.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuerySelection<Product, Item, Instance, Kind> {
    /// The selected HP-2 product identity.
    pub product: Product,
    /// The selected safety item identity.
    pub item: Item,
    /// The selected object-parameter instance identity.
    pub instance: Instance,
    /// Induction depth in joint steps.
    pub depth: std::num::NonZeroU64,
    /// FSL's base or step query kind.
    pub kind: Kind,
    /// The exact FSL-authored query bytes sent to the solver.
    pub query_bytes: Vec<u8>,
}

/// A FSL selection paired with CG's distinct process-attempt identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryAssociation<Product, Item, Instance, Kind> {
    /// The FSL-owned selection sent to the solver.
    pub selection: QuerySelection<Product, Item, Instance, Kind>,
    attempt: NonZeroU64,
}

impl<Product, Item, Instance, Kind> QueryAssociation<Product, Item, Instance, Kind> {
    /// Return the CG-assigned identity of this invocation.
    #[must_use]
    pub fn attempt(&self) -> NonZeroU64 {
        self.attempt
    }
}

/// One solver response paired with its FSL-supplied query association.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryRun<Product, Item, Instance, Kind> {
    /// Exact selection and CG-assigned attempt for this invocation.
    pub association: QueryAssociation<Product, Item, Instance, Kind>,
    /// The solver response or typed non-success.
    pub status: SolverStatus,
}

/// The selected child invocation and its associated, interpreted response.
///
/// The process record keeps the actual executable, arguments, limits, completion
/// and bounded raw streams. The association keeps the exact FSL query bytes.
#[derive(Debug)]
pub struct SolverExecution<Product, Item, Instance, Kind> {
    /// The typed query identity and non-proof or response status.
    query: QueryRun<Product, Item, Instance, Kind>,
    /// The exact owned child invocation record.
    process: ProcessRun,
    version: Option<ToolVersionSet>,
}

impl<Product, Item, Instance, Kind> SolverExecution<Product, Item, Instance, Kind> {
    /// Return the CG-authenticated query identity and solver status.
    #[must_use]
    pub fn query(&self) -> &QueryRun<Product, Item, Instance, Kind> {
        &self.query
    }

    /// Return the selected invocation and actual bounded process result.
    #[must_use]
    pub fn process(&self) -> &ProcessRun {
        &self.process
    }

    /// Return the checked solver identity associated with the invocation.
    #[must_use]
    pub fn checked_version(&self) -> Option<&ToolVersionSet> {
        self.version.as_ref()
    }
}

/// Why CG could not produce an authenticated solver execution record.
#[derive(Debug)]
pub enum SolverRunError {
    /// The process-wide attempt counter cannot issue another distinct identity.
    AttemptExhausted,
    /// A bounded selection or final probe could not admit the selected solver.
    Version(Box<VersionCheckError<SolverProbeError>>),
    /// Query execution did not supply a trustworthy process record after admission.
    Query {
        /// Interpreted cause of this failed or stopped invocation.
        status: SolverStatus,
        /// Version checked before the attempted query.
        version: Option<ToolVersionSet>,
        /// Underlying mechanism failure, when available.
        cause: Option<Box<SolverRunError>>,
    },
    /// The bounded child mechanism failed before a trustworthy process result.
    Process(ProcessError),
}

impl fmt::Display for SolverRunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AttemptExhausted => write!(formatter, "solver attempt identities exhausted"),
            Self::Version(error) => write!(formatter, "solver version admission: {error:?}"),
            Self::Query { status, .. } => write!(formatter, "solver query: {status:?}"),
            Self::Process(error) => write!(formatter, "solver process: {error}"),
        }
    }
}

impl std::error::Error for SolverRunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Query { cause, .. } => cause.as_deref().map(|cause| cause as _),
            Self::AttemptExhausted | Self::Version(_) => None,
            Self::Process(error) => Some(error),
        }
    }
}

impl From<ProcessError> for SolverRunError {
    fn from(error: ProcessError) -> Self {
        Self::Process(error)
    }
}

impl SolverRunError {
    fn query_status(&self) -> SolverStatus {
        match self {
            Self::Version(failure) => match failure.as_ref() {
                VersionCheckError::Probe {
                    source: SolverProbeError::OutputLimit,
                    ..
                } => SolverStatus::MissingTool,
                VersionCheckError::Probe {
                    source: SolverProbeError::Response(run),
                    ..
                } => match run.outcome {
                    ProcessOutcome::Cancelled { .. }
                    | ProcessOutcome::TimedOut
                    | ProcessOutcome::MemoryEnforcementUnavailable { .. } => {
                        solver_process_status(run)
                    }
                    _ => SolverStatus::MissingTool,
                },
                _ => SolverStatus::MissingTool,
            },
            Self::AttemptExhausted | Self::Process(_) => SolverStatus::ProcessFailed,
            Self::Query { status, .. } => *status,
        }
    }
}

// Only uniqueness is published. No process result is synchronized through this counter.
static NEXT_ATTEMPT: AtomicU64 = AtomicU64::new(1);

fn next_attempt() -> Result<NonZeroU64, SolverRunError> {
    let value = NEXT_ATTEMPT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_add(1)
        })
        .map_err(|_| SolverRunError::AttemptExhausted)?;
    NonZeroU64::new(value).ok_or(SolverRunError::AttemptExhausted)
}

/// Invoke the selected cvc5 executable for exactly one FSL-authored query.
///
/// This records a solver response; it never constructs a FSL outcome.
#[implements("FR-045-AC-3")]
pub fn run_solver_query<Product, Item, Instance, Kind>(
    selection: QuerySelection<Product, Item, Instance, Kind>,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
) -> Result<SolverExecution<Product, Item, Instance, Kind>, SolverRunError> {
    let mut solver = execution::CheckedSolver::new(execution::SolverTool::Cvc5, &executable);
    run_solver_query_until(
        selection,
        &mut solver,
        arguments,
        &mut execution::ItemBudget::new(execution::SolverRunLimits {
            process: limits,
            deadline: None,
            query: SmtRunLimits::default(),
        }),
        cancel,
    )
}

#[implements("FR-045-AC-3", "FR-045-AC-8")]
fn run_solver_query_until<Product, Item, Instance, Kind>(
    selection: QuerySelection<Product, Item, Instance, Kind>,
    solver: &mut execution::CheckedSolver<'_>,
    arguments: Vec<OsString>,
    budget: &mut execution::ItemBudget,
    cancel: Cancel,
) -> Result<SolverExecution<Product, Item, Instance, Kind>, SolverRunError> {
    let association = QueryAssociation {
        selection,
        attempt: next_attempt()?,
    };
    let run = solver.run_query(
        arguments,
        &association.selection.query_bytes,
        budget,
        cancel,
    )?;
    let Some(process) = run.process else {
        return Err(run.unrecorded_query_error());
    };
    Ok(SolverExecution {
        query: QueryRun {
            association,
            status: run.status,
        },
        process,
        version: run.version,
    })
}

#[cfg(test)]
fn run_unchecked_solver_query_for_test<Product, Item, Instance, Kind>(
    selection: QuerySelection<Product, Item, Instance, Kind>,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
) -> Result<SolverExecution<Product, Item, Instance, Kind>, SolverRunError> {
    run_solver_query_with(
        selection,
        executable,
        arguments,
        limits,
        cancel,
        filament_process_runner::process::run_bounded_process,
    )
}

#[cfg(test)]
#[implements("FR-045-AC-3")]
fn run_solver_query_with<Product, Item, Instance, Kind>(
    selection: QuerySelection<Product, Item, Instance, Kind>,
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
    run_process: impl FnMut(ProcessRequest) -> Result<ProcessRun, ProcessError>,
) -> Result<SolverExecution<Product, Item, Instance, Kind>, SolverRunError> {
    let association = QueryAssociation {
        selection,
        attempt: next_attempt()?,
    };
    let (status, process) = run_query_bytes_with(
        &association.selection.query_bytes,
        executable,
        arguments,
        limits,
        cancel,
        run_process,
    )?;
    Ok(SolverExecution {
        query: QueryRun {
            association,
            status,
        },
        process,
        version: None,
    })
}

// Scalar, temporal and refinement selections share this invocation path.
#[implements("FR-045-AC-3", "FR-058-AC-3", "FR-058-AC-5")]
fn run_query_bytes_with(
    query_bytes: &[u8],
    executable: PathBuf,
    arguments: Vec<OsString>,
    limits: ProcessLimits,
    cancel: Cancel,
    mut run_process: impl FnMut(ProcessRequest) -> Result<ProcessRun, ProcessError>,
) -> Result<(SolverStatus, ProcessRun), SolverRunError> {
    let process = if query_bytes.len() > limits.input_bytes.get() {
        ProcessRun {
            executable,
            arguments,
            limits,
            started: false,
            stdout: None,
            stderr: None,
            memory_enforcement_error: None,
            outcome: ProcessOutcome::InputOverLimit,
        }
    } else {
        run_process(ProcessRequest {
            executable,
            arguments,
            stdin: query_bytes.to_vec(),
            limits,
            cancel,
        })?
    };
    let status = solver_process_status(&process);
    Ok((status, process))
}

#[implements("FR-045-AC-3", "FR-058-AC-5")]
fn solver_process_status(process: &ProcessRun) -> SolverStatus {
    match &process.outcome {
        ProcessOutcome::MissingTool => SolverStatus::MissingTool,
        ProcessOutcome::InputOverLimit => SolverStatus::StoppedAtInputLimit,
        ProcessOutcome::TimedOut => SolverStatus::StoppedAtWallClockLimit,
        ProcessOutcome::OutputOverLimit { .. } => SolverStatus::StoppedAtOutputLimit,
        ProcessOutcome::MemoryLimitExceeded => SolverStatus::StoppedAtMemoryLimit,
        ProcessOutcome::MemoryEnforcementUnavailable { .. } => {
            SolverStatus::MemoryEnforcementUnavailable
        }
        ProcessOutcome::MemoryObservationFailed { .. } => SolverStatus::ProcessFailed,
        ProcessOutcome::Cancelled { .. } => SolverStatus::Cancelled,
        ProcessOutcome::Completed { success: true, .. }
            if process.started && process.memory_enforcement_error.is_none() =>
        {
            process
                .stdout
                .as_deref()
                .map_or(SolverStatus::MalformedResponse, parse_solver_status)
        }
        ProcessOutcome::Completed { .. }
        | ProcessOutcome::OutputUnread { .. }
        | ProcessOutcome::InputUnread { .. } => SolverStatus::ProcessFailed,
    }
}

fn parse_solver_status(stdout: &[u8]) -> SolverStatus {
    let Some((status, tail)) = status_and_tail(stdout) else {
        return SolverStatus::MalformedResponse;
    };
    if valid_solver_tail(tail) {
        status
    } else {
        SolverStatus::MalformedResponse
    }
}

fn status_and_tail(stdout: &[u8]) -> Option<(SolverStatus, &[u8])> {
    let mut offset = 0;
    for line in stdout.split_inclusive(|byte| *byte == b'\n') {
        offset += line.len();
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(b";") || line == b"success" {
            continue;
        }
        let status = match line {
            b"sat" => SolverStatus::Sat,
            b"unsat" => SolverStatus::Unsat,
            b"unknown" => SolverStatus::Unknown,
            _ => return None,
        };
        return Some((status, &stdout[offset..]));
    }
    None
}

#[implements("FR-058-AC-3", "FR-058-AC-4")]
fn cvc5_proof_dump_selected(arguments: &[OsString]) -> bool {
    arguments.iter().any(|argument| argument == "--dump-proofs")
        && arguments
            .iter()
            .any(|argument| argument == "--proof-format-mode=alethe")
}

// cvc5 dumps one outer list after the result. Remove only its delimiters;
// the bytes of its Alethe commands stay unchanged for FSL's checker.
pub(super) fn captured_alethe_proof(stdout: &[u8]) -> Result<Option<&[u8]>, SolverStatus> {
    let Some((status, tail)) = status_and_tail(stdout) else {
        return Err(SolverStatus::MalformedResponse);
    };
    if status != SolverStatus::Unsat {
        return Ok(None);
    }
    let mut index = 0;
    while tail.get(index).is_some_and(u8::is_ascii_whitespace) {
        index += 1;
    }
    if index == tail.len() {
        return Ok(None);
    }
    if tail[index] != b'(' {
        return Err(SolverStatus::MalformedResponse);
    }
    let end = sexpr_end(tail, index).ok_or(SolverStatus::MalformedResponse)?;
    if !tail[end..].trim_ascii().is_empty() {
        return Err(SolverStatus::MalformedResponse);
    }
    let proof = &tail[index + 1..end - 1];
    if !valid_proof_commands(proof) {
        return Err(SolverStatus::MalformedResponse);
    }
    Ok(Some(proof))
}

// The exact model invocation does not request a proof. Preserve a proof
// container if one was actually present in a completed UNSAT response.
pub(super) fn captured_exact_alethe_proof(stdout: &[u8]) -> Result<Option<&[u8]>, SolverStatus> {
    fn skip_framing(mut bytes: &[u8]) -> &[u8] {
        loop {
            bytes = bytes.trim_ascii_start();
            if bytes.starts_with(b";") {
                bytes = bytes
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(&[], |end| &bytes[end + 1..]);
            } else if let Some(rest) = bytes.strip_prefix(b"success") {
                if rest.first().is_none_or(u8::is_ascii_whitespace) {
                    bytes = rest;
                } else {
                    return bytes;
                }
            } else {
                return bytes;
            }
        }
    }

    let Some((SolverStatus::Unsat, tail)) = status_and_tail(stdout) else {
        return Err(SolverStatus::MalformedResponse);
    };
    let tail = skip_framing(tail);
    if tail.is_empty() {
        return Ok(None);
    }
    if !tail.starts_with(b"(") {
        return Err(SolverStatus::MalformedResponse);
    }
    let end = sexpr_end(tail, 0).ok_or(SolverStatus::MalformedResponse)?;
    let proof = &tail[1..end - 1];
    if !skip_framing(&tail[end..]).is_empty() || !valid_proof_commands(proof) {
        return Err(SolverStatus::MalformedResponse);
    }
    Ok(Some(proof))
}

fn valid_proof_commands(proof: &[u8]) -> bool {
    let mut index = 0;
    while index < proof.len() {
        match proof[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b';' => {
                while index < proof.len() && proof[index] != b'\n' {
                    index += 1;
                }
            }
            b'(' => {
                if solver_error_head(&proof[index..]) {
                    return false;
                }
                let Some(end) = sexpr_end(proof, index) else {
                    return false;
                };
                index = end;
            }
            _ => return false,
        }
    }
    true
}

// Model and proof output is retained raw. Only its outer SMT-LIB response
// framing is checked: comments, success notices and balanced S-expressions.
fn valid_solver_tail(bytes: &[u8]) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b';' => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b's' if bytes[index..].starts_with(b"success")
                && bytes.get(index + 7).is_none_or(u8::is_ascii_whitespace) =>
            {
                index += 7;
            }
            b'(' => {
                if solver_error_head(&bytes[index..]) {
                    return false;
                }
                let Some(end) = sexpr_end(bytes, index) else {
                    return false;
                };
                index = end;
            }
            _ => return false,
        }
    }
    true
}

fn solver_error_head(bytes: &[u8]) -> bool {
    let after_open = bytes[1..].trim_ascii_start();
    after_open.starts_with(b"error")
        && after_open
            .get(5)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b')')
}

fn sexpr_end(bytes: &[u8], start: usize) -> Option<usize> {
    enum Quote {
        Plain,
        String,
        Symbol,
        Comment,
    }
    let mut depth = 0usize;
    let mut quote = Quote::Plain;
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Quote::Plain => match byte {
                b'(' => depth = depth.checked_add(1)?,
                b')' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index + 1);
                    }
                }
                b'"' => quote = Quote::String,
                b'|' => quote = Quote::Symbol,
                b';' => quote = Quote::Comment,
                _ => {}
            },
            Quote::String if byte == b'"' => {
                if bytes.get(index + 1) == Some(&b'"') {
                    index += 1;
                } else {
                    quote = Quote::Plain;
                }
            }
            Quote::Symbol if byte == b'\\' => index += 1,
            Quote::Symbol if byte == b'|' => quote = Quote::Plain,
            Quote::Comment if byte == b'\n' => quote = Quote::Plain,
            _ => {}
        }
        index += 1;
    }
    None
}

/// CG's assessment of a base/step pair as run evidence only.
///
/// This is not a FSL method outcome or terminal settlement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PairEvidence {
    /// Both correctly associated solver responses were `unsat`.
    InductionEligible,
    /// A base `sat` can only be a candidate for FSL reconstruction and replay.
    BaseSatCandidate,
    /// A `sat` step does not close induction after an `unsat` base.
    StepSatNotClosed,
    /// A response came from another query, item, product, instance or depth.
    AssociationMismatch,
    /// A required response is absent.
    MissingResponse,
    /// The pair has the retained non-proof solver disposition.
    NonProof(SolverStatus),
}

/// Classify one base/step pair without manufacturing FSL-owned outcomes.
///
/// The expected associations include the exact bytes and query kind. The
/// FSL-facing caller supplies each identity type. A response from another
/// run cannot complete this pair, even if its solver status is `unsat`.
#[must_use]
pub fn classify_pair<Product: Eq, Item: Eq, Instance: Eq, Kind: Eq>(
    expected_base: &QueryAssociation<Product, Item, Instance, Kind>,
    expected_step: &QueryAssociation<Product, Item, Instance, Kind>,
    base: Option<&SolverExecution<Product, Item, Instance, Kind>>,
    step: Option<&SolverExecution<Product, Item, Instance, Kind>>,
) -> PairEvidence {
    let (Some(base), Some(step)) = (base, step) else {
        return PairEvidence::MissingResponse;
    };
    if expected_base.attempt == expected_step.attempt
        || expected_base.selection.kind == expected_step.selection.kind
        || &base.query.association != expected_base
        || &step.query.association != expected_step
    {
        return PairEvidence::AssociationMismatch;
    }
    for execution in [base, step] {
        if matches!(
            execution.query.status,
            SolverStatus::Sat | SolverStatus::Unsat | SolverStatus::Unknown
        ) && (!execution.process.started
            || !matches!(
                execution.process.outcome,
                ProcessOutcome::Completed { success: true, .. }
            ))
        {
            return PairEvidence::NonProof(SolverStatus::ProcessFailed);
        }
    }
    for status in [base.query.status, step.query.status] {
        if matches!(
            status,
            SolverStatus::Unknown
                | SolverStatus::MissingTool
                | SolverStatus::StoppedAtInputLimit
                | SolverStatus::StoppedAtWallClockLimit
                | SolverStatus::StoppedAtOutputLimit
                | SolverStatus::StoppedAtMemoryLimit
                | SolverStatus::MalformedResponse
                | SolverStatus::ProcessFailed
                | SolverStatus::Cancelled
        ) {
            return PairEvidence::NonProof(status);
        }
    }
    match (base.query.status, step.query.status) {
        (SolverStatus::Unsat, SolverStatus::Unsat) => PairEvidence::InductionEligible,
        (SolverStatus::Sat, _) => PairEvidence::BaseSatCandidate,
        (SolverStatus::Unsat, SolverStatus::Sat) => PairEvidence::StepSatNotClosed,
        (other, _) if other != SolverStatus::Unsat => PairEvidence::NonProof(other),
        (_, other) => PairEvidence::NonProof(other),
    }
}

#[cfg(test)]
mod pair_tests;

#[cfg(test)]
mod proof_tests {
    use ix_trace_rs::trace;

    use super::{
        captured_alethe_proof, captured_exact_alethe_proof, parse_solver_status, SolverStatus,
    };

    #[trace("TC-059", "FR-045-AC-7")]
    #[test]
    fn exact_model_unsat_preserves_absent_empty_and_supplied_proof() {
        let parse = captured_exact_alethe_proof;
        assert_eq!(parse(b"unsat\n; no proof\nsuccess\n"), Ok(None));
        assert_eq!(parse(b"unsat\n()\n"), Ok(Some(b"".as_slice())));
        assert_eq!(
            parse(b"unsat\n; proof\n((assume a0 true))\nsuccess\n"),
            Ok(Some(b"(assume a0 true)".as_slice()))
        );
        for bad in [
            b"unsat\n((assume a0 true)".as_slice(),
            b"unsat\n()()",
            b"unsat\n(error \"failed\")",
        ] {
            assert_eq!(parse(bad), Err(SolverStatus::MalformedResponse));
        }
    }

    #[trace("TC-059")]
    #[test]
    fn completed_unsat_stdout_unwraps_one_proof_list_without_changing_commands() {
        let response = b"success\nunsat\n(\n(assume a0 true)\n(step s0 (cl) :rule resolution)\n)\n";
        assert_eq!(parse_solver_status(response), SolverStatus::Unsat);
        assert_eq!(
            captured_alethe_proof(response),
            Ok(Some(
                b"\n(assume a0 true)\n(step s0 (cl) :rule resolution)\n".as_slice()
            ))
        );
        assert_eq!(
            captured_alethe_proof(b"unsat\n()"),
            Ok(Some(b"".as_slice()))
        );
    }

    #[trace("TC-059", "FR-045-AC-7")]
    #[test]
    fn absent_or_ambiguous_proof_tail_is_not_proof_evidence() {
        assert_eq!(captured_alethe_proof(b"unsat\n"), Ok(None));
        assert_eq!(captured_alethe_proof(b"unknown\n"), Ok(None));
        for response in [
            b"unsat\nsat\n".as_slice(),
            b"unsat\n(error \"failure\")\n",
            b"unsat\n((step s0 (cl) :rule resolution)",
            b"unsat\n((step s0 (cl) :rule resolution)) trailing",
            b"unsat\nsuccess\n",
            b"unsat\n(step s0 (cl) :rule resolution)",
            b"unsat\n((step s0 (cl) :rule resolution))((step s1 (cl) :rule resolution))",
        ] {
            assert_eq!(
                captured_alethe_proof(response),
                Err(SolverStatus::MalformedResponse)
            );
        }
        for response in [
            b"unsat\nsat\n".as_slice(),
            b"unsat\n(error \"failure\")\n",
            b"unsat\n(step s0 (cl) :rule resolution",
            b"unsat\n(step s0 (cl) :rule resolution) trailing",
        ] {
            assert_eq!(
                parse_solver_status(response),
                SolverStatus::MalformedResponse
            );
        }
        assert_eq!(
            parse_solver_status(b"unsat\nsuccess\n"),
            SolverStatus::Unsat
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        num::{NonZeroU64, NonZeroUsize},
        path::PathBuf,
        time::Duration,
    };

    use filament_exact::Cancel;
    use filament_process_runner::process::{ProcessOutcome, ProcessRun};
    use ix_trace_rs::trace;

    use super::{run_solver_query_with, QuerySelection, SolverStatus};
    use crate::routed::smt::ProcessLimits;

    #[trace("FR-045-AC-3", "TC-059")]
    #[test]
    fn selected_ordinary_solver_preserves_unavailable_hard_cap_refusal() {
        let limits = ProcessLimits {
            input_bytes: NonZeroUsize::new(1024).expect("positive input limit"),
            wall_clock: Duration::from_secs(5),
            output_bytes: NonZeroUsize::new(1024).expect("positive output limit"),
            memory_bytes: Some(NonZeroU64::new(64 << 20).expect("positive memory cap")),
        };
        let query_bytes = b"(assert true)\n".to_vec();
        let executable = PathBuf::from("/selected/cvc5");
        let arguments = vec![OsString::from("--lang=smt2")];
        let execution = run_solver_query_with(
            QuerySelection {
                product: "product-a",
                item: "item-a",
                instance: "instance-a",
                depth: NonZeroU64::new(1).expect("positive depth"),
                kind: "base",
                query_bytes: query_bytes.clone(),
            },
            executable.clone(),
            arguments.clone(),
            limits,
            Cancel::new(),
            |request| {
                assert_eq!(request.executable, executable);
                assert_eq!(request.arguments, arguments);
                assert_eq!(request.stdin, query_bytes);
                assert_eq!(request.limits, limits);
                Ok(ProcessRun {
                    executable: request.executable,
                    arguments: request.arguments,
                    limits: request.limits,
                    started: false,
                    stdout: None,
                    stderr: None,
                    memory_enforcement_error: None,
                    outcome: ProcessOutcome::MemoryEnforcementUnavailable {
                        detail: "no hard process-group memory scope".into(),
                    },
                })
            },
        )
        .expect("host refusal remains a query execution record");

        assert_eq!(
            execution.query().status,
            SolverStatus::MemoryEnforcementUnavailable
        );
        assert_eq!(
            execution.query().association.selection.query_bytes,
            query_bytes
        );
        assert!(!execution.process().started);
        assert_eq!(execution.process().stdout, None);
        assert_eq!(execution.process().stderr, None);
        assert!(matches!(
            &execution.process().outcome,
            ProcessOutcome::MemoryEnforcementUnavailable { detail }
                if detail == "no hard process-group memory scope"
        ));
    }
}

pub mod refinement;
/// Production preparation and execution of FSL-owned refinement queries.
pub mod refinement_driver;
