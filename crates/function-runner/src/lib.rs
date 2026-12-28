// SPDX-License-Identifier: AGPL-3.0-or-later
#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Replays one linked Rust function in a confined package copied from a sealed user snapshot.
//!
//! This crate owns process construction and the bounded result envelope. The generated item's
//! Rust link and checked value views provide the layout for constructing and observing values.

mod value_adapter;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fmt::Write as FmtWrite,
    fs,
    io::{self, Read},
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use filament_codegen_rule_function::{AggregatePassing, ResolvedFunction, ResolvedParameter};
use filament_codegen_user_source::{
    create_confined_launcher, SnapshotError, UserProofBoundaryError, UserSourceSnapshot,
};
use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use value_adapter::{write_named, write_scalar, ValueAdapter};

/// Maximum source generated for one concrete call target.
pub const MAX_TARGET_SOURCE_BYTES: usize = 512 * 1024;
/// Maximum result envelope read from the generated target.
pub const MAX_RESULT_BYTES: u64 = 64 * 1024;

static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A named concrete value already selected by the generated item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NamedInput {
    /// The declaration name from the generated item.
    pub name: String,
    /// Concrete input selected by its model name.
    pub value: InputValue,
}

/// A concrete model value supported by the linked Rust ABI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InputValue {
    /// Boolean input.
    Boolean(bool),
    /// Signed integer input, checked against the linked Rust width before launch.
    Integer(i128),
    /// Record fields keyed by model name.
    Record(BTreeMap<String, InputValue>),
    /// A nominal model union value.
    Union {
        /// Model union tag.
        tag: String,
        /// Payload values in model declaration order.
        payload: Vec<InputValue>,
    },
}

/// Resource ceilings for building and executing the isolated run target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunLimits {
    /// Maximum child-process wall time.
    pub wall_clock: Duration,
    /// Required whole-process memory ceiling.
    pub memory_bytes: NonZeroU64,
    /// Maximum retained bytes from each process stream.
    pub output_bytes: NonZeroUsize,
}

/// Inputs for a concrete replay of the already-resolved linked function.
pub struct FunctionRunRequest<'a> {
    /// Sealed read-only user library snapshot used to build the Kani proof.
    pub user_source: &'a UserSourceSnapshot,
    /// The exact resolved function and Rust field/type spellings from the generated item.
    pub function: &'a ResolvedFunction,
    /// Error payload type for a linked Rust Result. The resolved return type describes Ok.
    pub result_error_type: Option<&'a str>,
    /// Named values decoded from the proof's complete playback transcript.
    pub inputs: &'a [NamedInput],
    /// Absolute Cargo executable selected by the caller.
    pub cargo: &'a Path,
    /// Whether the proof predicted a panic on these inputs.
    pub proof_predicted_panic: bool,
    /// Same process ceilings used by the proof route.
    pub limits: RunLimits,
    /// Caller-owned cancellation handle.
    pub cancel: &'a Cancel,
}

/// A concrete value observed in a linked user-function invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ConcreteValue {
    /// Boolean value.
    Boolean(bool),
    /// Exact decimal representation of a Rust signed integer.
    Integer(String),
    /// Unit return.
    Unit,
    /// A successful Result return and its scalar payload.
    ResultOk(Box<ConcreteValue>),
    /// An error Result return and its scalar payload.
    ResultErr(Box<ConcreteValue>),
    /// Fields ordered by model name.
    Record(Vec<NamedConcreteValue>),
    /// A nominal union observed through its checked model tag.
    Union {
        /// Model union tag.
        tag: String,
        /// Observed payload in model declaration order.
        payload: Vec<ConcreteValue>,
    },
}

/// One named, Rust-typed input or observed value.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NamedConcreteValue {
    /// The declaration name supplied by the generated item.
    pub name: String,
    /// Rust type spelling supplied by the generated item.
    pub rust_type: String,
    /// Observed value.
    pub value: ConcreteValue,
}

/// Complete concrete values from one completed user-function invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConcreteObservation {
    /// Parent-chosen identity for this run's single result record.
    pub run_value: String,
    /// Trust assumption attached to every concrete observation.
    pub trust_assumption: ReplayTrustAssumption,
    /// Fully-qualified linked receiver type.
    pub receiver_type: String,
    /// Fully-qualified linked function.
    pub function: String,
    /// Receiver fields before the call.
    pub pre_state: Vec<NamedConcreteValue>,
    /// Named arguments in Rust declaration order.
    pub arguments: Vec<NamedConcreteValue>,
    /// Return value, including unit and either normal Result outcome.
    pub result: NamedConcreteValue,
    /// Receiver fields after the call.
    pub post_state: Vec<NamedConcreteValue>,
}

/// Named assumption under which linked user code is executed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayTrustAssumption {
    /// The user's linked code is the subject and is run as written; the boundary protects the
    /// machine and against mistakes, not code deliberately written to deceive the tool.
    UserCodeRunsAsWritten,
}

impl std::fmt::Display for ReplayTrustAssumption {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::UserCodeRunsAsWritten => {
                "user code runs as written; runtime controls protect the machine and against mistakes, not deliberate deception"
            }
        })
    }
}

/// Result of one bounded user-function invocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FunctionRunOutcome {
    /// The function returned and the complete typed output was read.
    Completed(ConcreteObservation),
    /// A process phase reached its wall-clock ceiling; only `Run` means the user's function
    /// did not finish.
    TimedOut {
        /// Phase that reached the ceiling.
        phase: FunctionRunPhase,
    },
    /// A process phase exceeded its memory ceiling; only `Run` means the user's function
    /// did not finish.
    MemoryLimitExceeded {
        /// Phase that exceeded the ceiling.
        phase: FunctionRunPhase,
    },
    /// A process phase exceeded its captured output bound; only `Run` means the user's function
    /// did not finish.
    OutputOverLimit {
        /// Phase whose output exceeded the bound.
        phase: FunctionRunPhase,
    },
    /// The process ended without a complete result record.
    DidNotReturn {
        /// Child exit code, when the process supplied one.
        exit_code: Option<i32>,
        /// Terminating signal, when the process supplied one.
        signal: Option<i32>,
    },
    /// The process exited successfully without the one result record for this run.
    ExitedWithoutRecord,
    /// The result path contained a partial, malformed, or additional record.
    InvalidRecord,
    /// The result record belonged to an earlier run value.
    StaleRecord,
    /// The linked function panicked and no normal-return observation was written.
    Panicked {
        /// Whether the proof predicted a panic for the same concrete inputs.
        predicted: bool,
    },
    /// The linked function aborted rather than returning normally.
    Aborted {
        /// Terminating signal, when the operating system supplied one.
        signal: Option<i32>,
    },
    /// Caller cancellation stopped a process phase; only `Run` means the function may have
    /// started and did not finish.
    Cancelled {
        /// Phase stopped by cancellation.
        phase: FunctionRunPhase,
    },
}

/// Phase in which a bounded function-run request stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FunctionRunPhase {
    /// Package staging or lockfile preparation.
    Prepare,
    /// Generated target compilation.
    Build,
    /// Execution of the linked user's function.
    Run,
}

/// Why a concrete function replay could not start or return trusted values.
#[derive(Debug, thiserror::Error)]
pub enum FunctionRunError {
    /// The sealed snapshot failed integrity verification.
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    /// The host could not establish the required proof filesystem/network boundary.
    #[error(transparent)]
    Boundary(#[from] UserProofBoundaryError),
    /// A private proof package could not be prepared.
    #[error("could not prepare isolated function-run package: {0}")]
    Stage(#[from] io::Error),
    /// A selected input, path, or type could not be represented safely.
    #[error("function replay refused for {name}: {reason}")]
    Refused {
        /// Linked declaration or target component that could not be represented.
        name: String,
        /// Safe reason the declaration was refused.
        reason: &'static str,
    },
    /// A bounded process operation could not be supervised.
    #[error(transparent)]
    Process(#[from] filament_process_runner::process::ProcessError),
    /// Cargo could not build the generated function-run target.
    #[error("isolated function-run target build failed: {detail}")]
    Build {
        /// Bounded build diagnostic from the isolated package.
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResultRecordIssue {
    Missing,
    Invalid,
    Stale,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum WireReport {
    Completed {
        format: String,
        observation: ConcreteObservation,
    },
    Panicked {
        format: String,
        run_value: String,
        trust_assumption: ReplayTrustAssumption,
    },
}

#[derive(Debug, Eq, PartialEq)]
enum ParsedResult {
    Completed(Box<ConcreteObservation>),
    Panicked,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EndRecord {
    format: String,
    run_value: String,
    end: RunEnd,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum RunEnd {
    Returned,
    Panicked,
    ExitCode { code: i32 },
    Signal { signal: i32 },
}

/// Build and run one generated target against the exact sealed source snapshot.
///
/// The target uses the resolved Rust type metadata to construct the receiver and arguments.
/// Printed text is captured only as bounded diagnostic output and is never parsed as a result.
#[implements(
    "FR-017-AC-74",
    "FR-017-AC-75",
    "FR-017-AC-76",
    "FR-485-AC-10",
    "FR-485-AC-13"
)]
pub fn run_function(
    request: &FunctionRunRequest<'_>,
) -> Result<FunctionRunOutcome, FunctionRunError> {
    let run_value = next_run_value();
    let result_relative = format!("target/.function-run-result-{run_value}.json");
    let (source, expected) = render_target(
        request.function,
        request.result_error_type,
        request.inputs,
        &run_value,
        &result_relative,
    )?;
    if !request.cargo.is_absolute() {
        return Err(refusal("cargo", "selected executable must be absolute"));
    }
    request.user_source.verify()?;
    let proof = request.user_source.create_proof_tree()?;
    let target = proof.path().join("target");
    fs::create_dir_all(&target)?;
    prepare_package(proof.path(), request.user_source, &source)?;
    let launcher = create_confined_launcher(proof.path(), &target, request.cargo)?;
    // Keep the user's lockfile as Cargo's resolution seed. The proof package adds only a local
    // runner root, so offline build may add that root while preserving the pinned dependency set.
    let build = bounded_process(&launcher, build_arguments(proof.path(), &target), request)?;
    if let Some(outcome) = phase_stop_outcome(&build.outcome, FunctionRunPhase::Build) {
        return Ok(outcome);
    }
    match build.outcome {
        ProcessOutcome::Completed { success: true, .. } => {}
        _ => {
            return Err(FunctionRunError::Build {
                detail: process_detail(&build),
            });
        }
    }
    request.user_source.verify()?;
    let result_path = proof.path().join(&result_relative);
    let end_path = proof.path().join(end_record_path(&result_relative));
    remove_previous_record(&result_path)?;
    remove_previous_record(&end_path)?;
    let executable = target.join("debug/filament-function-runner");
    let run_launcher = create_confined_launcher(proof.path(), &target, &executable)?;
    let run = bounded_process(&run_launcher, Vec::new(), request)?;
    request.user_source.verify()?;
    Ok(final_run_outcome(
        &run.outcome,
        &end_path,
        &result_path,
        &expected,
        request.proof_predicted_panic,
    ))
}

fn final_run_outcome(
    parent: &ProcessOutcome,
    end_path: &Path,
    result_path: &Path,
    expected: &Expected,
    proof_predicted_panic: bool,
) -> FunctionRunOutcome {
    match classify_process_outcome(parent) {
        Some(outcome) => outcome,
        None => record_outcome(end_path, result_path, expected, proof_predicted_panic),
    }
}

fn end_record_path(result_path: &str) -> String {
    format!("{result_path}.end.json")
}

fn record_outcome(
    end_path: &Path,
    result_path: &Path,
    expected: &Expected,
    proof_predicted_panic: bool,
) -> FunctionRunOutcome {
    match parse_end(end_path, expected) {
        Ok(RunEnd::ExitCode { code: 0 }) => FunctionRunOutcome::ExitedWithoutRecord,
        Ok(RunEnd::ExitCode { code }) => FunctionRunOutcome::DidNotReturn {
            exit_code: Some(code),
            signal: None,
        },
        Ok(RunEnd::Signal { signal: 6 }) => FunctionRunOutcome::Aborted { signal: Some(6) },
        Ok(RunEnd::Signal { signal }) => FunctionRunOutcome::DidNotReturn {
            exit_code: None,
            signal: Some(signal),
        },
        Ok(end @ (RunEnd::Returned | RunEnd::Panicked)) => {
            match (end, parse_result(result_path, expected)) {
                (RunEnd::Returned, Ok(ParsedResult::Completed(observation))) => {
                    FunctionRunOutcome::Completed(*observation)
                }
                (RunEnd::Panicked, Ok(ParsedResult::Panicked)) => FunctionRunOutcome::Panicked {
                    predicted: proof_predicted_panic,
                },
                (_, Err(ResultRecordIssue::Stale)) => FunctionRunOutcome::StaleRecord,
                _ => FunctionRunOutcome::InvalidRecord,
            }
        }
        Err(ResultRecordIssue::Missing) => FunctionRunOutcome::DidNotReturn {
            exit_code: None,
            signal: None,
        },
        Err(ResultRecordIssue::Invalid) => FunctionRunOutcome::InvalidRecord,
        Err(ResultRecordIssue::Stale) => FunctionRunOutcome::StaleRecord,
    }
}

fn next_run_value() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("{}-{timestamp}-{sequence}", std::process::id())
}

fn remove_previous_record(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[implements("FR-017-AC-76")]
fn classify_process_outcome(outcome: &ProcessOutcome) -> Option<FunctionRunOutcome> {
    match outcome {
        // A successful wrapper's status does not preserve the linked child's wait status; use
        // its end record. A failed wrapper cannot authorize even a valid-looking child record.
        ProcessOutcome::Completed { success: true, .. } => None,
        ProcessOutcome::Completed {
            success: false,
            exit_code,
            signal,
        } => Some(FunctionRunOutcome::DidNotReturn {
            exit_code: *exit_code,
            signal: *signal,
        }),
        ProcessOutcome::MissingTool
        | ProcessOutcome::InputOverLimit
        | ProcessOutcome::MemoryEnforcementUnavailable { .. }
        | ProcessOutcome::MemoryObservationFailed { .. }
        | ProcessOutcome::OutputUnread { .. }
        | ProcessOutcome::InputUnread { .. } => Some(FunctionRunOutcome::DidNotReturn {
            exit_code: None,
            signal: None,
        }),
        ProcessOutcome::TimedOut
        | ProcessOutcome::MemoryLimitExceeded
        | ProcessOutcome::OutputOverLimit { .. }
        | ProcessOutcome::Cancelled { .. } => phase_stop_outcome(outcome, FunctionRunPhase::Run),
    }
}

#[implements("FR-017-AC-76")]
fn phase_stop_outcome(
    outcome: &ProcessOutcome,
    phase: FunctionRunPhase,
) -> Option<FunctionRunOutcome> {
    match outcome {
        ProcessOutcome::TimedOut => Some(FunctionRunOutcome::TimedOut { phase }),
        ProcessOutcome::MemoryLimitExceeded => {
            Some(FunctionRunOutcome::MemoryLimitExceeded { phase })
        }
        ProcessOutcome::OutputOverLimit { .. } => {
            Some(FunctionRunOutcome::OutputOverLimit { phase })
        }
        ProcessOutcome::Cancelled { .. } => Some(FunctionRunOutcome::Cancelled { phase }),
        _ => None,
    }
}

fn bounded_process(
    launcher: &Path,
    arguments: Vec<std::ffi::OsString>,
    request: &FunctionRunRequest<'_>,
) -> Result<ProcessRun, FunctionRunError> {
    Ok(run_bounded_process(ProcessRequest {
        executable: launcher.to_owned(),
        arguments,
        stdin: Vec::new(),
        limits: process_limits(request.limits),
        cancel: request.cancel.clone(),
    })?)
}

fn process_limits(limits: RunLimits) -> ProcessLimits {
    ProcessLimits {
        input_bytes: NonZeroUsize::MIN,
        wall_clock: limits.wall_clock,
        output_bytes: limits.output_bytes,
        memory_bytes: Some(limits.memory_bytes),
    }
}

fn prepare_package(proof: &Path, user: &UserSourceSnapshot, source: &str) -> io::Result<()> {
    let peer = user
        .directory()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "snapshot path is not UTF-8"))?;
    let user_path = toml_string(&format!("../{peer}"));
    let package_name = toml_string(user.package_name());
    let manifest = format!(
        "[package]\nname = 'filament-function-runner'\nversion = '0.0.0'\nedition = {}\npublish = false\n[workspace]\n[dependencies]\nreplay_user_crate = {{ package = {package_name}, path = {user_path} }}\n",
        toml_string(user.edition())
    );
    fs::write(proof.join("Cargo.toml"), manifest)?;
    if let Some(lockfile) = user.lockfile() {
        fs::write(proof.join("Cargo.lock"), lockfile)?;
    }
    fs::create_dir(proof.join("src"))?;
    fs::write(proof.join("src/main.rs"), source)
}

fn build_arguments(proof: &Path, target: &Path) -> Vec<OsString> {
    vec![
        "build".into(),
        "--offline".into(),
        "--jobs".into(),
        "4".into(),
        "--manifest-path".into(),
        proof.join("Cargo.toml").into_os_string(),
        "--target-dir".into(),
        target.to_path_buf().into_os_string(),
        "--bin".into(),
        "filament-function-runner".into(),
    ]
}

fn toml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Expected {
    run_value: String,
    receiver_type: String,
    function: String,
    pre_state: Vec<(String, String)>,
    arguments: Vec<(String, String)>,
    argument_adapters: BTreeMap<String, ValueAdapter>,
    result: ResultAbi,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ResultAbi {
    success: String,
    error: Option<String>,
    adapter: Option<ValueAdapter>,
}

impl ResultAbi {
    #[cfg(test)]
    #[implements("FR-017-AC-76")]
    fn new(success: Option<&str>, error: Option<&str>) -> Result<Self, FunctionRunError> {
        Self::resolved(success, error, None)
    }

    fn resolved(
        success: Option<&str>,
        error: Option<&str>,
        adapter: Option<ValueAdapter>,
    ) -> Result<Self, FunctionRunError> {
        let success = success.unwrap_or("()");
        if adapter.is_none() && success != "()" && !scalar_type(success) {
            return Err(refusal(
                if error.is_some() { success } else { "result" },
                "linked return type is not a supported scalar",
            ));
        }
        if let Some(error) = error {
            if error != "()" && !scalar_type(error) {
                return Err(refusal(
                    error,
                    "linked Result error type is not a supported scalar",
                ));
            }
        }
        Ok(Self {
            success: success.to_owned(),
            error: error.map(str::to_owned),
            adapter,
        })
    }

    fn rust_type(&self) -> String {
        self.error.as_ref().map_or_else(
            || self.success.clone(),
            |error| format!("Result<{}, {error}>", self.success),
        )
    }

    #[implements("FR-017-AC-76")]
    fn matches(&self, result: &NamedConcreteValue) -> bool {
        if result.name != "result" || result.rust_type != self.rust_type() {
            return false;
        }
        let value = match (&result.value, self.error.as_deref()) {
            (ConcreteValue::ResultOk(value), Some(_)) => value.as_ref(),
            (ConcreteValue::ResultErr(value), Some(error)) => return scalar_matches(value, error),
            (value, None) => value,
            _ => return false,
        };
        self.adapter.as_ref().map_or_else(
            || scalar_matches(value, &self.success),
            |adapter| adapter.observes(value),
        )
    }
}

#[implements("FR-017-AC-76", "FR-485-AC-10", "FR-485-AC-13")]
fn render_target(
    function: &ResolvedFunction,
    result_error_type: Option<&str>,
    inputs: &[NamedInput],
    run_value: &str,
    result_relative: &str,
) -> Result<(String, Expected), FunctionRunError> {
    let result_adapter = ValueAdapter::prepare(
        "result",
        function.value_views.result.as_ref(),
        function.return_aggregate.as_ref(),
        function.return_union.as_ref(),
    )?;
    let result = ResultAbi::resolved(
        function.return_type.as_deref(),
        result_error_type,
        result_adapter,
    )?;
    for (name, view) in &function.value_views.fields {
        if !view.members.is_empty() {
            return Err(refusal(
                name.as_str(),
                "receiver field needs a prepared Rust value adapter",
            ));
        }
    }
    if function.fields.len() != function.receiver_field_count {
        return Err(refusal(
            function.receiver.last().map_or("receiver", String::as_str),
            "generated item does not map every receiver field",
        ));
    }
    let receiver = rust_path(&function.receiver)
        .ok_or_else(|| refusal("receiver", "resolved receiver path is invalid"))?;
    let function_path = rust_path(&function.function)
        .ok_or_else(|| refusal("function", "resolved function path is invalid"))?;
    if function.function.len() != function.receiver.len() + 1
        || function.function[..function.receiver.len()] != function.receiver
        || !function.mutable_receiver
    {
        return Err(refusal("function", "resolved method and receiver disagree"));
    }
    if function
        .fields
        .len()
        .saturating_add(function.parameters.len())
        > 256
    {
        return Err(refusal(
            "inputs",
            "linked input count exceeds the runner bound",
        ));
    }
    let mut values = BTreeMap::new();
    for input in inputs {
        if values.insert(input.name.as_str(), &input.value).is_some() {
            return Err(refusal(&input.name, "input name is repeated"));
        }
    }
    let mut expected_names = BTreeSet::new();
    for (name, _) in function
        .fields
        .iter()
        .map(|item| (&item.model_name, &item.rust_type))
        .chain(
            function
                .parameters
                .iter()
                .map(|item| (&item.model_name, &item.rust_type)),
        )
    {
        if !expected_names.insert(name.as_str()) {
            return Err(refusal(name, "linked declaration name is repeated"));
        }
        if !values.contains_key(name.as_str()) {
            return Err(refusal(name, "proof input is missing"));
        }
    }
    if let Some(name) = values.keys().find(|name| !expected_names.contains(**name)) {
        return Err(refusal(
            name,
            "proof input does not name a linked declaration",
        ));
    }

    let mut source = String::from(
        "use std::{env, ffi::OsStr, fs::{File, OpenOptions}, io::{self, Read, Write}, process::{Command, ExitStatus}};\n",
    );
    writeln!(
        source,
        "const RESULT_PATH: &str = {};\nconst END_PATH: &str = {};\nconst RUN_VALUE: &str = {};",
        json_string(result_relative),
        json_string(&end_record_path(result_relative)),
        json_string(run_value),
    )
    .ok();
    source.push_str(
        r##"
const CHILD_ARGUMENT: &str = "--filament-function-run-child";

fn main() -> io::Result<()> {
    if env::args_os().nth(1).as_deref() == Some(OsStr::new(CHILD_ARGUMENT)) {
        run_linked_function();
    } else {
        // Spawn inside the existing sandbox and memory scope. This wait status is the child's.
        let status = Command::new(env::current_exe()?).arg(CHILD_ARGUMENT).status()?;
        let end = child_end(status)?;
        let mut record = String::from("{\"format\":\"filament.function-run-end/v1\",\"run_value\":");
        push_json_string(&mut record, RUN_VALUE);
        record.push_str(",\"end\":");
        record.push_str(&end);
        record.push('}');
        write_result(END_PATH, &record);
    }
    Ok(())
}

fn child_end(status: ExitStatus) -> io::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Ok(format!(r#"{{"status":"signal","signal":{signal}}}"#));
        }
    }
    match status.code() {
        Some(0) => Ok(end_after_success().to_owned()),
        Some(code) => Ok(format!(r#"{{"status":"exit_code","code":{code}}}"#)),
        None => Err(io::Error::other("missing linked child exit status")),
    }
}

fn end_after_success() -> &'static str {
    const PANIC_PREFIX: &[u8] = b"{\"status\":\"panicked\"";
    let mut prefix = [0; PANIC_PREFIX.len()];
    // This prefix selects the end kind. The outer reader validates the entire result record.
    match File::open(RESULT_PATH).and_then(|mut file| file.read_exact(&mut prefix)) {
        Ok(()) if prefix.as_slice() == PANIC_PREFIX => r#"{"status":"panicked"}"#,
        Err(error) if error.kind() == io::ErrorKind::NotFound => r#"{"status":"exit_code","code":0}"#,
        _ => r#"{"status":"returned"}"#,
    }
}

fn run_linked_function() {
"##,
    );
    let mut expected = Expected {
        run_value: run_value.to_owned(),
        receiver_type: receiver.clone(),
        function: function_path.clone(),
        pre_state: Vec::new(),
        arguments: Vec::new(),
        argument_adapters: BTreeMap::new(),
        result,
    };
    for (index, field) in function.fields.iter().enumerate() {
        let ident = format!("field_{index}");
        let value = values[field.model_name.as_str()];
        let expression = rust_literal(&field.rust_type, value, &field.model_name)?;
        writeln!(source, "let {ident}: {} = {expression};", field.rust_type).ok();
        expected
            .pre_state
            .push((field.model_name.clone(), field.rust_type.clone()));
    }
    let initializer = function
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let name = rust_ident(&field.rust_name)
                .ok_or_else(|| refusal(&field.model_name, "resolved field name is invalid"))?;
            Ok(format!("{name}: field_{index}"))
        })
        .collect::<Result<Vec<_>, FunctionRunError>>()?
        .join(", ");
    writeln!(
        source,
        "let mut receiver: ::replay_user_crate::{receiver} = ::replay_user_crate::{receiver} {{ {initializer} }};"
    )
    .ok();
    let mut parameters: Vec<&ResolvedParameter> = function.parameters.iter().collect();
    parameters.sort_by_key(|parameter| parameter.rust_position);
    let mut arguments = Vec::with_capacity(parameters.len());
    for (index, parameter) in parameters.iter().enumerate() {
        if parameter.rust_position != index {
            return Err(refusal(
                &parameter.model_name,
                "argument positions are not dense",
            ));
        }
        let ident = format!("parameter_{index}");
        let value = values[parameter.model_name.as_str()];
        let view = function
            .value_views
            .parameters
            .iter()
            .find(|(name, _)| name.as_str() == parameter.model_name)
            .map(|(_, view)| view);
        let adapter = ValueAdapter::prepare(
            &parameter.model_name,
            view,
            parameter.aggregate.as_ref(),
            parameter.union.as_ref(),
        )?;
        if let Some(adapter) = adapter {
            let passing = parameter
                .aggregate
                .as_ref()
                .map_or(AggregatePassing::Value, |item| item.passing);
            if passing == AggregatePassing::Mutable {
                return Err(refusal(
                    &parameter.model_name,
                    "mutable argument needs a checked post-state observation",
                ));
            }
            if parameter.rust_type.starts_with("Option<") {
                return Err(refusal(
                    &parameter.model_name,
                    "optional aggregate needs a checked option adapter",
                ));
            }
            let expression = adapter.construct(&parameter.model_name, value)?;
            let record = format!("observed_parameter_{index}");
            let body = adapter.write_value(&record, &ident);
            let observation =
                write_named(&record, &parameter.model_name, &parameter.rust_type, &body);
            writeln!(source, "let {ident}: {} = {expression};", adapter.rust_path).ok();
            writeln!(source, "let mut {record} = String::new(); {observation}").ok();
            expected
                .argument_adapters
                .insert(parameter.model_name.clone(), adapter);
            if passing == AggregatePassing::Shared {
                arguments.push(format!("&{ident}"));
            } else {
                arguments.push(ident);
            }
        } else {
            let expression = rust_literal(&parameter.rust_type, value, &parameter.model_name)?;
            writeln!(
                source,
                "let {ident}: {} = {expression};",
                parameter.rust_type
            )
            .ok();
            arguments.push(ident);
        }
        expected
            .arguments
            .push((parameter.model_name.clone(), parameter.rust_type.clone()));
    }
    let arguments = arguments.join(", ");
    let comma = if arguments.is_empty() { "" } else { ", " };
    let call = format!("::replay_user_crate::{function_path}(&mut receiver{comma}{arguments})");
    let result_annotation = if let Some(error) = &expected.result.error {
        format!(
            ": ::std::result::Result<{}, {error}>",
            expected
                .result
                .adapter
                .as_ref()
                .map_or(expected.result.success.as_str(), |adapter| adapter
                    .rust_path
                    .as_str())
        )
    } else {
        String::new()
    };
    writeln!(
        source,
        "let result{result_annotation} = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {call})) {{ Ok(result) => result, Err(_) => {{ let mut record = String::from({}); push_json_string(&mut record, RUN_VALUE); record.push_str(\",\\\"trust_assumption\\\":\\\"user_code_runs_as_written\\\"}}\"); write_result(RESULT_PATH, &record); return; }} }};",
        json_string("{\"status\":\"panicked\",\"format\":\"filament.function-run/v1\",\"run_value\":"),
    )
    .ok();
    writeln!(
        source,
        "let mut record = String::from({});",
        json_string("{\"status\":\"completed\",\"format\":\"filament.function-run/v1\",\"observation\":{\"run_value\":")
    )
    .ok();
    source.push_str("push_json_string(&mut record, RUN_VALUE);\n");
    source.push_str("record.push_str(\",\\\"trust_assumption\\\":\\\"user_code_runs_as_written\\\",\\\"receiver_type\\\":\");\n");
    writeln!(
        source,
        "push_json_string(&mut record, {});",
        json_string(&receiver)
    )
    .ok();
    source.push_str("record.push_str(\",\\\"function\\\":\");\n");
    writeln!(
        source,
        "push_json_string(&mut record, {});",
        json_string(&function_path)
    )
    .ok();
    source.push_str("record.push_str(\",\\\"pre_state\\\":[\");\n");
    for (index, field) in function.fields.iter().enumerate() {
        if index > 0 {
            source.push_str("record.push(',');\n");
        }
        writeln!(
            source,
            "{}",
            json_value_expression(
                &field.model_name,
                &field.rust_type,
                &format!("field_{index}"),
            )
        )
        .ok();
    }
    source.push_str("record.push_str(\"],\\\"arguments\\\":[\");\n");
    for (index, parameter) in parameters.iter().enumerate() {
        if index > 0 {
            source.push_str("record.push(',');\n");
        }
        if expected
            .argument_adapters
            .contains_key(&parameter.model_name)
        {
            writeln!(source, "record.push_str(&observed_parameter_{index});").ok();
        } else {
            writeln!(
                source,
                "{}",
                json_value_expression(
                    &parameter.model_name,
                    &parameter.rust_type,
                    &format!("parameter_{index}"),
                )
            )
            .ok();
        }
    }
    source.push_str("record.push_str(\"],\\\"result\\\":\");\n");
    source.push_str(&json_result_expression(&expected.result));
    source.push_str("record.push_str(\",\\\"post_state\\\":[\");\n");
    for (index, field) in function.fields.iter().enumerate() {
        if index > 0 {
            source.push_str("record.push(',');\n");
        }
        let rust_field = rust_ident(&field.rust_name)
            .ok_or_else(|| refusal(&field.model_name, "resolved field name is invalid"))?;
        writeln!(
            source,
            "{}",
            json_value_expression(
                &field.model_name,
                &field.rust_type,
                &format!("receiver.{rust_field}"),
            )
        )
        .ok();
    }
    source.push_str("record.push_str(\"]}}\");\n");
    source.push_str("write_result(RESULT_PATH, &record);\n}\n");
    source.push_str(
        r#"
fn push_json_string(output: &mut String, value: &str) {
    output.push('"');
    for ch in value.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            ch if ch < ' ' => output.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => output.push(ch),
        }
    }
    output.push('"');
}
fn write_result(path: &str, record: &str) {
    if record.len() > 65536 { panic!("function result record exceeds bound"); }
    let mut output = OpenOptions::new().write(true).create_new(true).open(path).expect("single new result record");
    output.write_all(record.as_bytes()).expect("single result write");
}
fn push_named(output: &mut String, name: &str, rust_type: &str, kind: &str, value: &str) {
    output.push_str("{\"name\":"); push_json_string(output, name);
    output.push_str(",\"rust_type\":"); push_json_string(output, rust_type);
    output.push_str(",\"value\":");
    push_value(output, kind, value);
    output.push('}');
}
fn push_value(output: &mut String, kind: &str, value: &str) {
    output.push_str("{\"kind\":"); push_json_string(output, kind);
    if kind != "unit" { output.push_str(",\"value\":");
        if kind == "integer" { push_json_string(output, value); }
        else { output.push_str(value); }
    }
    output.push('}');
}
fn write_record_bool(output: &mut String, name: &str, rust_type: &str, value: bool) {
    push_named(output, name, rust_type, "boolean", if value { "true" } else { "false" });
}
fn write_record_integer<T: ToString>(output: &mut String, name: &str, rust_type: &str, value: T) {
    let value = value.to_string(); push_named(output, name, rust_type, "integer", &value);
}
fn write_record_unit(output: &mut String, name: &str, rust_type: &str, _value: ()) {
    push_named(output, name, rust_type, "unit", "");
}
"#,
    );
    if source.len() > MAX_TARGET_SOURCE_BYTES {
        return Err(refusal("target", "generated source exceeds its bound"));
    }
    Ok((source, expected))
}

fn json_value_expression(name: &str, rust_type: &str, expression: &str) -> String {
    let name = json_string(name);
    let rust_type_literal = json_string(rust_type);
    let writer = match rust_type {
        "bool" => "write_record_bool",
        "()" => "write_record_unit",
        ty if signed_width(ty).is_some() => "write_record_integer",
        _ => "unreachable!()",
    };
    format!("{writer}(&mut record, {name}, {rust_type_literal}, {expression});")
}

fn json_result_expression(abi: &ResultAbi) -> String {
    let success = |value: &str| {
        abi.adapter.as_ref().map_or_else(
            || write_scalar("record", value, &abi.success),
            |adapter| adapter.write_value("record", value),
        )
    };
    let Some(error) = &abi.error else {
        return write_named("record", "result", &abi.success, &success("result"));
    };
    let branch = |tag: &str, payload: &str| {
        let start = format!(r#"{{"kind":"{tag}","value":"#);
        format!(
            "{{ record.push_str({}); {payload} record.push('}}'); }}",
            json_string(&start)
        )
    };
    let body = format!(
        "match result {{ Ok(_payload) => {}, Err(_payload) => {} }}",
        branch("result_ok", &success("_payload")),
        branch("result_err", &write_scalar("record", "_payload", error)),
    );
    write_named("record", "result", &abi.rust_type(), &body)
}

fn read_record<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, ResultRecordIssue> {
    let file = fs::File::open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            ResultRecordIssue::Missing
        } else {
            ResultRecordIssue::Invalid
        }
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_RESULT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ResultRecordIssue::Invalid)?;
    if bytes.len() as u64 > MAX_RESULT_BYTES {
        return Err(ResultRecordIssue::Invalid);
    }
    serde_json::from_slice(&bytes).map_err(|_| ResultRecordIssue::Invalid)
}

fn parse_end(path: &Path, expected: &Expected) -> Result<RunEnd, ResultRecordIssue> {
    let record: EndRecord = read_record(path)?;
    if record.format != "filament.function-run-end/v1" {
        return Err(ResultRecordIssue::Invalid);
    }
    if record.run_value != expected.run_value {
        return Err(ResultRecordIssue::Stale);
    }
    Ok(record.end)
}

#[implements("FR-017-AC-76")]
fn parse_result(path: &Path, expected: &Expected) -> Result<ParsedResult, ResultRecordIssue> {
    match read_record::<WireReport>(path)? {
        WireReport::Completed {
            format,
            observation,
        } => {
            if format != "filament.function-run/v1" {
                return Err(ResultRecordIssue::Invalid);
            }
            if observation.run_value != expected.run_value {
                return Err(ResultRecordIssue::Stale);
            }
            if matches_expected(&observation, expected) {
                Ok(ParsedResult::Completed(Box::new(observation)))
            } else {
                Err(ResultRecordIssue::Invalid)
            }
        }
        WireReport::Panicked {
            format,
            run_value,
            trust_assumption,
        } => {
            if format != "filament.function-run/v1"
                || trust_assumption != ReplayTrustAssumption::UserCodeRunsAsWritten
            {
                return Err(ResultRecordIssue::Invalid);
            }
            if run_value != expected.run_value {
                return Err(ResultRecordIssue::Stale);
            }
            Ok(ParsedResult::Panicked)
        }
    }
}

fn matches_expected(observation: &ConcreteObservation, expected: &Expected) -> bool {
    observation.run_value == expected.run_value
        && observation.trust_assumption == ReplayTrustAssumption::UserCodeRunsAsWritten
        && observation.receiver_type == expected.receiver_type
        && observation.function == expected.function
        && named_match(&observation.pre_state, &expected.pre_state, None)
        && named_match(
            &observation.arguments,
            &expected.arguments,
            Some(&expected.argument_adapters),
        )
        && expected.result.matches(&observation.result)
        && named_match(&observation.post_state, &expected.pre_state, None)
}

fn named_match(
    values: &[NamedConcreteValue],
    expected: &[(String, String)],
    adapters: Option<&BTreeMap<String, ValueAdapter>>,
) -> bool {
    values.len() == expected.len()
        && values
            .iter()
            .zip(expected)
            .all(|(value, (name, rust_type))| {
                value.name == *name
                    && value.rust_type == *rust_type
                    && adapters
                        .and_then(|adapters| adapters.get(name))
                        .map_or_else(
                            || scalar_matches(&value.value, rust_type),
                            |adapter| adapter.observes(&value.value),
                        )
            })
}

fn scalar_matches(value: &ConcreteValue, rust_type: &str) -> bool {
    match (value, rust_type) {
        (ConcreteValue::Boolean(_), "bool") | (ConcreteValue::Unit, "()") => true,
        (ConcreteValue::Integer(text), ty) => signed_width(ty).is_some_and(|width| {
            text.parse::<i128>()
                .is_ok_and(|value| fits_signed_width(value, width) && value.to_string() == *text)
        }),
        _ => false,
    }
}

fn rust_literal(
    rust_type: &str,
    value: &InputValue,
    name: &str,
) -> Result<String, FunctionRunError> {
    match (rust_type, value) {
        ("bool", InputValue::Boolean(value)) => Ok(value.to_string()),
        (ty, InputValue::Integer(value)) if signed_width(ty).is_some() => {
            let width = signed_width(ty).unwrap_or(128);
            if fits_signed_width(*value, width) {
                Ok(format!("{value}{ty}"))
            } else {
                Err(refusal(
                    name,
                    "input is outside the linked Rust integer width",
                ))
            }
        }
        ("bool", _) => Err(refusal(name, "input is not a Boolean")),
        (ty, _) if !scalar_type(ty) => {
            Err(refusal(name, "runner cannot build this linked Rust type"))
        }
        _ => Err(refusal(
            name,
            "input kind does not match the linked Rust type",
        )),
    }
}

fn fits_signed_width(value: i128, width: u32) -> bool {
    width == 128 || (-(1_i128 << (width - 1))..=(1_i128 << (width - 1)) - 1).contains(&value)
}

fn scalar_type(rust_type: &str) -> bool {
    rust_type == "bool" || signed_width(rust_type).is_some()
}

fn signed_width(rust_type: &str) -> Option<u32> {
    match rust_type {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        "i128" => Some(128),
        _ => None,
    }
}

fn rust_path(parts: &[String]) -> Option<String> {
    if parts.is_empty() {
        return None;
    }
    parts
        .iter()
        .map(|part| rust_ident(part))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("::"))
}

fn rust_ident(name: &str) -> Option<String> {
    syn::parse_str::<syn::Ident>(name)
        .ok()
        .map(|ident| ident.to_string())
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn refusal(name: &str, reason: &'static str) -> FunctionRunError {
    FunctionRunError::Refused {
        name: name.to_owned(),
        reason,
    }
}

fn process_detail(run: &ProcessRun) -> String {
    let stderr = run
        .stderr
        .as_deref()
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    format!("{:?}; bounded stderr: {stderr}", run.outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_codegen_rule_function::{ResolvedField, ResolvedParameter};
    use fsl_semantics::check::{RustMemberName, ValueView, ValueViewMember};
    use ix_trace_rs::trace;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static RESULT_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

    fn node_key(package: &str) -> filament_exact::NodeKey {
        let bounds = filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 4096,
                decimal_digits: 4096,
                scale_expansion: 4096,
                text_input_bytes: 1 << 20,
                text_scalars: 1 << 20,
                normalized_scalars: 1 << 20,
                unit_edges: 1 << 20,
                value_occurrences: 1 << 20,
            },
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        filament_exact::NodeKey::construct(
            package.to_owned(),
            vec![filament_exact::PathSegment::Text("object".to_owned())],
            0,
            &bounds,
            &storage,
        )
        .expect("fixture node key")
    }

    fn identifier(value: &str) -> filament_exact::Identifier {
        let bounds = filament_exact::Bounds::new(
            filament_exact::ValueLimits {
                integer_bits: 4096,
                decimal_digits: 4096,
                scale_expansion: 4096,
                text_input_bytes: 1 << 20,
                text_scalars: 1 << 20,
                normalized_scalars: 1 << 20,
                unit_edges: 1 << 20,
                value_occurrences: 1 << 20,
            },
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        filament_exact::Identifier::construct(value.to_owned(), &bounds, &storage)
            .expect("fixture identifier")
    }

    fn function() -> ResolvedFunction {
        ResolvedFunction {
            model_operation: "mutate".to_owned(),
            declaring_object: node_key("test"),
            receiver_object: node_key("test"),
            function: vec!["sample".to_owned(), "Counter".to_owned(), "step".to_owned()],
            receiver: vec!["sample".to_owned(), "Counter".to_owned()],
            fields: vec![ResolvedField {
                model_name: "count".to_owned(),
                rust_name: "value".to_owned(),
                rust_type: "i64".to_owned(),
                rust_width: Some(64),
                model_range: None,
            }],
            parameters: vec![ResolvedParameter {
                model_name: "delta".to_owned(),
                rust_name: "delta".to_owned(),
                rust_type: "i64".to_owned(),
                rust_width: Some(64),
                rust_position: 0,
                model_range: None,
                aggregate: None,
                union: None,
            }],
            value_views: Default::default(),
            return_type: Some("bool".to_owned()),
            return_aggregate: None,
            return_union: None,
            assumed_ranges: Vec::new(),
            source: String::new(),
            receiver_span: 0..0,
            implementation_span: 0..0,
            body_span: 0..0,
            return_type_span: None,
            mutable_receiver: true,
            single_field_receiver: true,
            receiver_field_count: 1,
        }
    }

    fn inputs() -> Vec<NamedInput> {
        vec![
            NamedInput {
                name: "count".to_owned(),
                value: InputValue::Integer(5),
            },
            NamedInput {
                name: "delta".to_owned(),
                value: InputValue::Integer(2),
            },
        ]
    }

    #[cfg(target_os = "linux")]
    fn linked_method(method: &str) -> ResolvedFunction {
        let mut linked = function();
        *linked.function.last_mut().expect("method path") = method.to_owned();
        linked
    }

    #[cfg(target_os = "linux")]
    fn invoke_fixture(
        user_source: &UserSourceSnapshot,
        function: &ResolvedFunction,
        cargo: &Path,
        limits: RunLimits,
        proof_predicted_panic: bool,
    ) -> Result<FunctionRunOutcome, FunctionRunError> {
        run_function(&FunctionRunRequest {
            user_source,
            function,
            result_error_type: None,
            inputs: &inputs(),
            cargo,
            proof_predicted_panic,
            limits,
            cancel: &Cancel::new(),
        })
    }

    fn expected(run_value: &str) -> Expected {
        Expected {
            run_value: run_value.to_owned(),
            receiver_type: "sample::Counter".to_owned(),
            function: "sample::Counter::step".to_owned(),
            pre_state: vec![("count".to_owned(), "i64".to_owned())],
            arguments: vec![("delta".to_owned(), "i64".to_owned())],
            argument_adapters: BTreeMap::new(),
            result: ResultAbi::new(Some("bool"), None).unwrap(),
        }
    }

    fn observation(run_value: &str, result: bool) -> ConcreteObservation {
        ConcreteObservation {
            run_value: run_value.to_owned(),
            trust_assumption: ReplayTrustAssumption::UserCodeRunsAsWritten,
            receiver_type: "sample::Counter".to_owned(),
            function: "sample::Counter::step".to_owned(),
            pre_state: vec![NamedConcreteValue {
                name: "count".to_owned(),
                rust_type: "i64".to_owned(),
                value: ConcreteValue::Integer("5".to_owned()),
            }],
            arguments: vec![NamedConcreteValue {
                name: "delta".to_owned(),
                rust_type: "i64".to_owned(),
                value: ConcreteValue::Integer("2".to_owned()),
            }],
            result: NamedConcreteValue {
                name: "result".to_owned(),
                rust_type: "bool".to_owned(),
                value: ConcreteValue::Boolean(result),
            },
            post_state: vec![NamedConcreteValue {
                name: "count".to_owned(),
                rust_type: "i64".to_owned(),
                value: ConcreteValue::Integer("7".to_owned()),
            }],
        }
    }

    fn result_path(label: &str) -> std::path::PathBuf {
        let sequence = RESULT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "filament-function-runner-{}-{sequence}-{label}.json",
            std::process::id()
        ))
    }

    fn write_observation(path: &Path, observation: &ConcreteObservation) {
        let report = serde_json::json!({
            "status": "completed",
            "format": "filament.function-run/v1",
            "observation": observation,
        });
        fs::write(path, serde_json::to_vec(&report).unwrap()).unwrap();
    }

    fn fixture_snapshot() -> UserSourceSnapshot {
        UserSourceSnapshot::capture(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/user-crate/Cargo.toml"),
        )
        .unwrap()
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn generated_target_calls_linked_method_and_writes_typed_result_out_of_band() {
        let (source, expected) = render_target(
            &function(),
            None,
            &inputs(),
            "run-123",
            "target/.function-run-result-run-123.json",
        )
        .expect("valid generated link");
        syn::parse_file(&source).expect("valid generated program");
        assert!(source
            .contains("::replay_user_crate::sample::Counter::step(&mut receiver, parameter_0)"));
        assert!(source.contains("catch_unwind"));
        assert!(source.contains("::replay_user_crate::sample::Counter::step"));
        assert!(!source.contains("serde_json"));
        assert!(source.contains("user_code_runs_as_written"));
        assert!(source.contains("run-123"));
        assert!(source.contains("Command::new(env::current_exe()?).arg(CHILD_ARGUMENT).status()"));
        assert!(source.contains("status.signal()"));
        assert!(!source.contains("env::var"));
        assert!(source.contains("OpenOptions::new().write(true).create_new(true)"));
        assert!(source.contains("\\\"status\\\":\\\"panicked\\\""));
        assert!(source.contains("\\\"status\\\":\\\"completed\\\""));
        assert!(!source.contains("exit(86)"));
        assert!(!source.contains("std::io::stdout"));
        assert_eq!(
            expected.pre_state,
            vec![("count".to_owned(), "i64".to_owned())]
        );
        assert_eq!(
            expected.arguments,
            vec![("delta".to_owned(), "i64".to_owned())]
        );
        assert_eq!(expected.run_value, "run-123");
    }

    #[trace("FSpec-FR-451-AC-1")]
    #[test]
    fn binding_refuses_nested_receiver_field_without_an_adapter() {
        let mut linked = function();
        let type_node = linked.declaring_object.clone();
        linked.value_views.fields.insert(
            identifier("count"),
            ValueView {
                type_node: type_node.clone(),
                members: BTreeMap::from([(
                    "component".to_owned(),
                    ValueViewMember {
                        rust_name: RustMemberName::Identifier(
                            fsl_semantics::check::RustIdentifier::new("component"),
                        ),
                        view: Box::new(ValueView {
                            type_node,
                            members: BTreeMap::new(),
                        }),
                    },
                )]),
            },
        );
        let error = render_target(&linked, None, &inputs(), "run-1", "target/result.json")
            .expect_err("the scalar runner must not silently drop a recursive checked view");
        assert!(error.to_string().contains("prepared Rust value adapter"));
    }

    fn alias_view(model: &str, rust: &str) -> ValueView {
        ValueView {
            type_node: node_key("aggregate"),
            members: BTreeMap::from([(
                model.to_owned(),
                ValueViewMember {
                    rust_name: RustMemberName::Identifier(
                        fsl_semantics::check::RustIdentifier::new(rust),
                    ),
                    view: Box::new(ValueView {
                        type_node: node_key("primitive"),
                        members: BTreeMap::new(),
                    }),
                },
            )]),
        }
    }

    #[trace("FSpec-FR-451-AC-1")]
    #[test]
    fn binding_record_constructs_and_observes_model_named_fields() {
        let mut linked = function();
        let record = filament_codegen_rule_function::ResolvedAggregate {
            path: vec!["sample".to_owned(), "Change".to_owned()],
            passing: AggregatePassing::Value,
            fields: vec![ResolvedField {
                model_name: "rust_delta".to_owned(),
                rust_name: "rust_delta".to_owned(),
                rust_type: "i8".to_owned(),
                rust_width: Some(8),
                model_range: None,
            }],
        };
        linked.parameters[0].rust_type = "Change".to_owned();
        linked.parameters[0].aggregate = Some(record.clone());
        linked.return_type = Some("Change".to_owned());
        linked.return_aggregate = Some(record);
        let view = alias_view("amount", "rust_delta");
        linked
            .value_views
            .parameters
            .insert(identifier("delta"), view.clone());
        linked.value_views.result = Some(view);
        let mut values = inputs();
        values[1].value = InputValue::Record(BTreeMap::from([(
            "amount".to_owned(),
            InputValue::Integer(2),
        )]));
        let (source, expected) =
            render_target(&linked, None, &values, "record-run", "target/result.json").unwrap();
        syn::parse_file(&source).expect("the observer and constructor form one valid Rust program");
        assert!(source.contains("::replay_user_crate::sample::Change { rust_delta: 2i8 }"));
        assert!(source.contains("result.rust_delta"));
        assert!(source.contains("parameter_0.rust_delta"));
        assert!(
            source.find("parameter_0.rust_delta").unwrap() < source.find("catch_unwind").unwrap()
        );

        let mut observed = observation("record-run", false);
        let record = ConcreteValue::Record(vec![NamedConcreteValue {
            name: "amount".to_owned(),
            rust_type: "i8".to_owned(),
            value: ConcreteValue::Integer("2".to_owned()),
        }]);
        observed.arguments[0].rust_type = "Change".to_owned();
        observed.arguments[0].value = record.clone();
        observed.result.rust_type = "Change".to_owned();
        observed.result.value = record;
        assert!(matches_expected(&observed, &expected));
        let ConcreteValue::Record(fields) = &mut observed.result.value else {
            panic!("record result");
        };
        fields[0].name = "rust_delta".to_owned();
        assert!(!matches_expected(&observed, &expected));

        linked.value_views.result = Some(alias_view("amount", "foreign"));
        let error =
            render_target(&linked, None, &values, "record-run", "target/result.json").unwrap_err();
        assert!(matches!(error, FunctionRunError::Refused { name, .. } if name == "result.amount"));
    }

    #[trace("FSpec-FR-450-AC-14", "FSpec-FR-451-AC-13")]
    #[test]
    fn binding_union_constructs_and_observes_model_tags_and_payloads() {
        let mut linked = function();
        let union = filament_codegen_rule_function::ResolvedUnion {
            path: vec!["sample".to_owned(), "Change".to_owned()],
            variants: BTreeMap::from([
                ("Changed".to_owned(), vec!["i8".to_owned()]),
                ("Unchanged".to_owned(), Vec::new()),
            ]),
            outcomes: None,
        };
        linked.parameters[0].rust_type = "Change".to_owned();
        linked.parameters[0].union = Some(union.clone());
        linked.return_type = Some("Change".to_owned());
        linked.return_union = Some(union);
        let mut view = alias_view("success", "Changed");
        view.members.insert(
            "short".to_owned(),
            ValueViewMember {
                rust_name: RustMemberName::Identifier(fsl_semantics::check::RustIdentifier::new(
                    "Unchanged",
                )),
                view: Box::new(ValueView {
                    type_node: view.type_node.clone(),
                    members: BTreeMap::new(),
                }),
            },
        );
        linked
            .value_views
            .parameters
            .insert(identifier("delta"), view.clone());
        linked.value_views.result = Some(view);
        let mut values = inputs();
        values[1].value = InputValue::Union {
            tag: "success".to_owned(),
            payload: vec![InputValue::Integer(2)],
        };
        let (source, expected) =
            render_target(&linked, None, &values, "union-run", "target/result.json").unwrap();
        syn::parse_file(&source).expect("the observer and constructor form one valid Rust program");
        assert!(source.contains("::replay_user_crate::sample::Change::Changed(2i8)"));
        assert!(source.contains("::replay_user_crate::sample::Change::Changed(payload_0)"));
        assert!(source.contains("::replay_user_crate::sample::Change::Unchanged =>"));

        let mut observed = observation("union-run", false);
        let observed_value = ConcreteValue::Union {
            tag: "success".to_owned(),
            payload: vec![ConcreteValue::Integer("2".to_owned())],
        };
        observed.arguments[0].rust_type = "Change".to_owned();
        observed.arguments[0].value = observed_value.clone();
        observed.result.rust_type = "Change".to_owned();
        observed.result.value = observed_value;
        assert!(matches_expected(&observed, &expected));
        let ConcreteValue::Union { payload, .. } = &mut observed.result.value else {
            panic!("union result");
        };
        payload.clear();
        assert!(!matches_expected(&observed, &expected));

        values[1].value = InputValue::Union {
            tag: "short".to_owned(),
            payload: Vec::new(),
        };
        let (source, _) =
            render_target(&linked, None, &values, "union-run", "target/result.json").unwrap();
        syn::parse_file(&source).expect("the nullary constructor and match arm are Rust");
        assert!(source.contains("= ::replay_user_crate::sample::Change::Unchanged;"));
        observed.result.value = ConcreteValue::Union {
            tag: "short".to_owned(),
            payload: Vec::new(),
        };
        assert!(matches_expected(&observed, &expected));
        let ConcreteValue::Union { payload, .. } = &mut observed.result.value else {
            panic!("union result");
        };
        payload.push(ConcreteValue::Integer("2".to_owned()));
        assert!(!matches_expected(&observed, &expected));

        values[1].value = InputValue::Union {
            tag: "Changed".to_owned(),
            payload: vec![InputValue::Integer(2)],
        };
        let error =
            render_target(&linked, None, &values, "union-run", "target/result.json").unwrap_err();
        assert!(matches!(error, FunctionRunError::Refused { name, .. } if name == "delta.Changed"));

        linked
            .return_union
            .as_mut()
            .unwrap()
            .variants
            .get_mut("Unchanged")
            .unwrap()
            .push("i8".to_owned());
        let error =
            render_target(&linked, None, &values, "union-run", "target/result.json").unwrap_err();
        assert!(matches!(error, FunctionRunError::Refused { name, .. } if name == "result.short"));
    }

    #[trace("FR-017-AC-74", "FR-017-AC-76")]
    #[test]
    fn isolated_runner_uses_the_copied_user_lock_for_offline_resolution() {
        let user_source = fixture_snapshot();
        let proof = std::env::temp_dir().join(format!(
            "function-runner-manifest-{}-{}",
            std::process::id(),
            RESULT_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&proof).unwrap();
        prepare_package(&proof, &user_source, "fn main() {}\n").unwrap();
        let manifest = fs::read_to_string(proof.join("Cargo.toml")).unwrap();
        assert!(manifest.contains("replay_user_crate"));
        assert!(!manifest.contains("serde_json"));
        assert_eq!(manifest.matches("[dependencies]").count(), 1);
        let staged_lock = fs::read(proof.join("Cargo.lock")).unwrap();
        assert_eq!(Some(staged_lock.as_slice()), user_source.lockfile());
        assert!(String::from_utf8(staged_lock).unwrap().contains("1.0.229"));
        let arguments = build_arguments(&proof, &proof.join("target"));
        assert!(arguments.iter().any(|argument| argument == "--offline"));
        assert!(!arguments.iter().any(|argument| argument == "--locked"));
        assert!(!arguments
            .iter()
            .any(|argument| argument == "generate-lockfile"));
        fs::remove_dir_all(proof).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn unsupported_input_refuses_by_declaration_name_before_rendering() {
        let mut linked = function();
        linked.fields[0].rust_type = "Option<i64>".to_owned();
        let user_source = fixture_snapshot();
        let cancel = Cancel::new();
        assert!(matches!(
            run_function(&FunctionRunRequest {
                user_source: &user_source,
                function: &linked,
                result_error_type: None,
                inputs: &inputs(),
                cargo: Path::new("/not/launched/cargo"),
                proof_predicted_panic: false,
                limits: RunLimits {
                    wall_clock: Duration::from_secs(1),
                    memory_bytes: NonZeroU64::new(1024 * 1024).unwrap(),
                    output_bytes: NonZeroUsize::new(1024).unwrap(),
                },
                cancel: &cancel,
            }),
            Err(FunctionRunError::Refused { name, .. }) if name == "count"
        ));
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn integer_width_mismatch_refuses_before_run() {
        let mut linked = function();
        linked.fields[0].rust_type = "i8".to_owned();
        linked.fields[0].rust_width = Some(8);
        let mut values = inputs();
        values[0].value = InputValue::Integer(128);
        assert!(matches!(
            render_target(&linked, None, &values, "run-1", "target/result.json"),
            Err(FunctionRunError::Refused { name, .. }) if name == "count"
        ));
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn result_reader_ignores_stdout_and_requires_private_result_file() {
        let path = result_path("missing");
        assert!(matches!(
            parse_result(&path, &expected("run-missing")),
            Err(ResultRecordIssue::Missing)
        ));
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn completed_observation_retains_concrete_mismatch_for_driver_settlement() {
        let path = result_path("mismatch");
        write_observation(&path, &observation("run-mismatch", false));

        let result = parse_result(&path, &expected("run-mismatch")).unwrap();
        assert_eq!(
            result,
            ParsedResult::Completed(Box::new(observation("run-mismatch", false))),
            "the Codegen runner returns observed values; the later Driver join compares them"
        );
        let ParsedResult::Completed(observed) = &result else {
            panic!("completed record must parse as an observation")
        };
        let public = serde_json::to_value(observed).unwrap();
        assert_eq!(public["trust_assumption"], "user_code_runs_as_written");
        assert!(ReplayTrustAssumption::UserCodeRunsAsWritten
            .to_string()
            .contains("not deliberate deception"));
        assert!(public.get("verdict").is_none());
        fs::remove_file(path).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn only_a_current_run_caught_panic_report_is_classified_as_panicked() {
        let path = result_path("caught-panic");
        let report = serde_json::json!({
            "status": "panicked",
            "format": "filament.function-run/v1",
            "run_value": "caught-run",
            "trust_assumption": "user_code_runs_as_written",
        });
        fs::write(&path, serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(
            parse_result(&path, &expected("caught-run")),
            Ok(ParsedResult::Panicked)
        );
        fs::remove_file(path).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn stale_partial_and_additional_records_are_not_observations() {
        let stale_path = result_path("stale");
        write_observation(&stale_path, &observation("older-run", false));
        assert_eq!(
            parse_result(&stale_path, &expected("current-run")),
            Err(ResultRecordIssue::Stale)
        );
        fs::remove_file(stale_path).unwrap();

        let partial_path = result_path("partial");
        let partial = serde_json::to_vec(&serde_json::json!({
            "status": "completed",
            "format": "filament.function-run/v1",
            "observation": observation("partial-run", false),
        }))
        .unwrap();
        fs::write(&partial_path, &partial[..10]).unwrap();
        assert_eq!(
            parse_result(&partial_path, &expected("partial-run")),
            Err(ResultRecordIssue::Invalid)
        );
        fs::remove_file(partial_path).unwrap();

        let multiple_path = result_path("multiple");
        let mut bytes = serde_json::to_vec(&serde_json::json!({
            "status": "completed",
            "format": "filament.function-run/v1",
            "observation": observation("multiple-run", false),
        }))
        .unwrap();
        bytes.extend_from_slice(
            &serde_json::to_vec(&serde_json::json!({
                "status": "completed",
                "format": "filament.function-run/v1",
                "observation": observation("multiple-run", false),
            }))
            .unwrap(),
        );
        fs::write(&multiple_path, bytes).unwrap();
        assert_eq!(
            parse_result(&multiple_path, &expected("multiple-run")),
            Err(ResultRecordIssue::Invalid)
        );
        fs::remove_file(multiple_path).unwrap();

        let unknown_path = result_path("unknown-field");
        let unknown = serde_json::json!({
            "status": "completed",
            "format": "filament.function-run/v1",
            "observation": observation("unknown-run", false),
            "extra": true,
        });
        fs::write(&unknown_path, serde_json::to_vec(&unknown).unwrap()).unwrap();
        assert_eq!(
            parse_result(&unknown_path, &expected("unknown-run")),
            Err(ResultRecordIssue::Invalid)
        );
        fs::remove_file(unknown_path).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn oversized_private_result_is_rejected() {
        let path = result_path("oversized");
        fs::write(&path, vec![b'x'; MAX_RESULT_BYTES as usize + 1]).unwrap();
        assert!(matches!(
            parse_result(&path, &expected("too-large")),
            Err(ResultRecordIssue::Invalid)
        ));
        fs::remove_file(path).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn prepare_timeout_is_phase_specific_and_does_not_imply_function_execution() {
        assert_eq!(
            phase_stop_outcome(&ProcessOutcome::TimedOut, FunctionRunPhase::Prepare),
            Some(FunctionRunOutcome::TimedOut {
                phase: FunctionRunPhase::Prepare,
            })
        );
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn build_timeout_is_phase_specific_and_does_not_imply_function_execution() {
        assert_eq!(
            phase_stop_outcome(&ProcessOutcome::TimedOut, FunctionRunPhase::Build),
            Some(FunctionRunOutcome::TimedOut {
                phase: FunctionRunPhase::Build,
            })
        );
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn run_timeout_names_function_execution_as_the_incomplete_phase() {
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::TimedOut),
            Some(FunctionRunOutcome::TimedOut {
                phase: FunctionRunPhase::Run,
            })
        );
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn memory_output_and_cancellation_stops_retain_their_phase() {
        for phase in [
            FunctionRunPhase::Prepare,
            FunctionRunPhase::Build,
            FunctionRunPhase::Run,
        ] {
            assert_eq!(
                phase_stop_outcome(&ProcessOutcome::MemoryLimitExceeded, phase),
                Some(FunctionRunOutcome::MemoryLimitExceeded { phase })
            );
            assert_eq!(
                phase_stop_outcome(
                    &ProcessOutcome::OutputOverLimit {
                        stream: filament_process_runner::launch::CaptureStream::Stdout,
                    },
                    phase,
                ),
                Some(FunctionRunOutcome::OutputOverLimit { phase })
            );
            assert_eq!(
                phase_stop_outcome(
                    &ProcessOutcome::Cancelled {
                        source: filament_exact::CancelCause::Requested,
                    },
                    phase,
                ),
                Some(FunctionRunOutcome::Cancelled { phase })
            );
        }
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn only_the_current_parent_end_record_can_authorize_an_observation() {
        let result_path = result_path("current-observation");
        let end_path = result_path.with_extension("end.json");
        let observed = observation("run-expected", true);
        let expected = expected("run-expected");
        write_observation(&result_path, &observed);
        let outcome = || record_outcome(&end_path, &result_path, &expected, false);
        assert_eq!(
            outcome(),
            FunctionRunOutcome::DidNotReturn {
                exit_code: None,
                signal: None
            }
        );

        let write_end = |run_value, end| {
            let record = serde_json::json!({
                "format": "filament.function-run-end/v1",
                "run_value": run_value,
                "end": end,
            });
            fs::write(&end_path, serde_json::to_vec(&record).unwrap()).unwrap();
        };
        write_end("earlier-run", serde_json::json!({"status": "returned"}));
        assert_eq!(outcome(), FunctionRunOutcome::StaleRecord);
        write_end("run-expected", serde_json::json!({"status": "panicked"}));
        assert_eq!(outcome(), FunctionRunOutcome::InvalidRecord);
        for code in [86, 101, 134] {
            write_end(
                "run-expected",
                serde_json::json!({"status": "exit_code", "code": code}),
            );
            assert_eq!(
                outcome(),
                FunctionRunOutcome::DidNotReturn {
                    exit_code: Some(code),
                    signal: None
                }
            );
        }
        write_end(
            "run-expected",
            serde_json::json!({"status": "signal", "signal": 6}),
        );
        assert_eq!(outcome(), FunctionRunOutcome::Aborted { signal: Some(6) });
        write_end(
            "run-expected",
            serde_json::json!({"status": "signal", "signal": 11}),
        );
        assert_eq!(
            outcome(),
            FunctionRunOutcome::DidNotReturn {
                exit_code: None,
                signal: Some(11)
            }
        );
        write_end("run-expected", serde_json::json!({"status": "returned"}));
        assert_eq!(outcome(), FunctionRunOutcome::Completed(observed.clone()));
        assert_eq!(
            final_run_outcome(
                &ProcessOutcome::Completed {
                    success: false,
                    exit_code: Some(134),
                    signal: None,
                },
                &end_path,
                &result_path,
                &expected,
                false,
            ),
            FunctionRunOutcome::DidNotReturn {
                exit_code: Some(134),
                signal: None,
            },
            "failed parent status must win even when both records are valid"
        );
        assert_eq!(
            final_run_outcome(
                &ProcessOutcome::Completed {
                    success: true,
                    exit_code: Some(0),
                    signal: None,
                },
                &end_path,
                &result_path,
                &expected,
                false,
            ),
            FunctionRunOutcome::Completed(observed),
            "successful parent status delegates end classification to the child record"
        );
        fs::remove_file(result_path).unwrap();
        fs::remove_file(end_path).unwrap();
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn failed_wrapper_reports_that_the_linked_child_did_not_return() {
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::Completed {
                success: false,
                exit_code: Some(134),
                signal: None,
            }),
            Some(FunctionRunOutcome::DidNotReturn {
                exit_code: Some(134),
                signal: None,
            }),
        );
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::Completed {
                success: false,
                exit_code: None,
                signal: Some(6),
            }),
            Some(FunctionRunOutcome::DidNotReturn {
                exit_code: None,
                signal: Some(6),
            }),
        );
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            }),
            None
        );
    }

    #[test]
    fn process_run_receives_the_proof_time_memory_and_output_ceilings() {
        let requested = RunLimits {
            wall_clock: Duration::from_secs(17),
            memory_bytes: NonZeroU64::new(128 * 1024 * 1024).unwrap(),
            output_bytes: NonZeroUsize::new(4096).unwrap(),
        };
        let limits = process_limits(requested);
        assert_eq!(limits.wall_clock, requested.wall_clock);
        assert_eq!(limits.memory_bytes, Some(requested.memory_bytes));
        assert_eq!(limits.output_bytes, requested.output_bytes);
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn parent_removes_a_previous_record_and_create_new_rejects_a_second_write() {
        let path = result_path("single-write");
        fs::write(&path, b"old record").unwrap();
        remove_previous_record(&path).unwrap();
        assert!(!path.exists());
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        assert!(fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .is_err());
        fs::remove_file(path).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[trace("FR-017-AC-75", "FR-017-AC-76")]
    #[test]
    fn confined_runner_preserves_result_payload_and_changed_state() {
        let user_source = fixture_snapshot();
        let cargo = std::env::var_os("CARGO").expect("Cargo supplies its executable path");
        let mut linked = linked_method("step_result");
        linked.return_type = Some("i64".to_owned());
        let limits = RunLimits {
            wall_clock: Duration::from_secs(90),
            memory_bytes: NonZeroU64::new(1024 * 1024 * 1024).unwrap(),
            output_bytes: NonZeroUsize::new(4096).unwrap(),
        };
        for (delta, value, post_state) in [
            (
                2,
                ConcreteValue::ResultErr(Box::new(ConcreteValue::Integer("1".to_owned()))),
                "7",
            ),
            (
                -2,
                ConcreteValue::ResultOk(Box::new(ConcreteValue::Integer("3".to_owned()))),
                "3",
            ),
        ] {
            let mut inputs = inputs();
            inputs[1].value = InputValue::Integer(delta);
            let observed = run_function(&FunctionRunRequest {
                user_source: &user_source,
                function: &linked,
                result_error_type: Some("i8"),
                inputs: &inputs,
                cargo: Path::new(&cargo),
                proof_predicted_panic: false,
                limits,
                cancel: &Cancel::new(),
            })
            .expect("sandboxed linked call");
            let FunctionRunOutcome::Completed(observed) = observed else {
                panic!("Result must be a normal completed return: {observed:?}");
            };
            assert_eq!(observed.result.rust_type, "Result<i64, i8>");
            assert_eq!(observed.result.value, value);
            assert_eq!(
                observed.pre_state[0].value,
                ConcreteValue::Integer("5".to_owned())
            );
            assert_eq!(
                observed.post_state[0].value,
                ConcreteValue::Integer(post_state.to_owned())
            );
        }
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn result_payload_type_is_validated_before_launch() {
        let user_source = fixture_snapshot();
        let refuse = run_function(&FunctionRunRequest {
            user_source: &user_source,
            function: &function(),
            result_error_type: Some("u8"),
            inputs: &inputs(),
            cargo: Path::new("/not/launched/cargo"),
            proof_predicted_panic: false,
            limits: RunLimits {
                wall_clock: Duration::from_secs(1),
                memory_bytes: NonZeroU64::new(1024 * 1024).unwrap(),
                output_bytes: NonZeroUsize::new(1024).unwrap(),
            },
            cancel: &Cancel::new(),
        });
        assert!(matches!(refuse, Err(FunctionRunError::Refused { name, .. }) if name == "u8"));
    }

    #[trace("FR-017-AC-76")]
    #[test]
    fn result_record_refuses_a_wrong_payload_kind_or_width() {
        let path = result_path("result-wrong-payload");
        let mut expected = expected("run-result");
        expected.result = ResultAbi::new(Some("bool"), Some("i8")).unwrap();
        let mut observed = observation("run-result", false);
        observed.result.rust_type = expected.result.rust_type();
        for invalid in [
            ConcreteValue::Boolean(false),
            ConcreteValue::ResultErr(Box::new(ConcreteValue::Boolean(false))),
            ConcreteValue::ResultErr(Box::new(ConcreteValue::Integer("128".to_owned()))),
            ConcreteValue::ResultOk(Box::new(ConcreteValue::Integer("1".to_owned()))),
        ] {
            observed.result.value = invalid;
            write_observation(&path, &observed);
            assert!(matches!(
                parse_result(&path, &expected),
                Err(ResultRecordIssue::Invalid)
            ));
        }
        fs::remove_file(path).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[trace("FR-017-AC-75", "FR-017-AC-76")]
    #[test]
    fn confined_runner_observes_real_linked_function_not_printed_json() {
        let user_source = fixture_snapshot();
        let cargo = std::env::var_os("CARGO").expect("Cargo supplies its executable path");
        let cargo = Path::new(&cargo);
        assert!(cargo.is_absolute(), "Cargo executable must be absolute");
        let limits = RunLimits {
            wall_clock: Duration::from_secs(90),
            memory_bytes: NonZeroU64::new(1024 * 1024 * 1024).unwrap(),
            output_bytes: NonZeroUsize::new(4096).unwrap(),
        };
        let result = invoke_fixture(&user_source, &function(), cargo, limits, false)
            .expect("sandboxed linked call should produce a typed result");
        let FunctionRunOutcome::Completed(observed) = result else {
            panic!("normal method return must be the only completed observation: {result:?}");
        };
        assert_eq!(observed.receiver_type, "sample::Counter");
        assert_eq!(observed.function, "sample::Counter::step");
        assert_eq!(
            observed.pre_state[0].value,
            ConcreteValue::Integer("5".to_owned())
        );
        assert_eq!(
            observed.arguments[0].value,
            ConcreteValue::Integer("2".to_owned())
        );
        assert_eq!(observed.result.value, ConcreteValue::Boolean(false));
        assert_eq!(
            observed.post_state[0].value,
            ConcreteValue::Integer("7".to_owned())
        );
        assert_eq!(
            observed.trust_assumption,
            ReplayTrustAssumption::UserCodeRunsAsWritten
        );

        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("exit_without_record"),
                cargo,
                limits,
                false
            )
            .expect("early successful process exit is a typed no-record stop"),
            FunctionRunOutcome::ExitedWithoutRecord
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("panic_without_record"),
                cargo,
                limits,
                true
            )
            .expect("panic is distinct from normal return"),
            FunctionRunOutcome::Panicked { predicted: true }
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("exit_86_without_record"),
                cargo,
                limits,
                false,
            )
            .expect("process::exit(86) bypasses catch_unwind and has no panic report"),
            FunctionRunOutcome::DidNotReturn {
                exit_code: Some(86),
                signal: None,
            }
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("exit_101_without_record"),
                cargo,
                limits,
                false,
            )
            .expect("ordinary exit code 101 must not be classified as panic"),
            FunctionRunOutcome::DidNotReturn {
                exit_code: Some(101),
                signal: None,
            }
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("abort_without_record"),
                cargo,
                limits,
                false
            )
            .expect("abort is distinct from normal return"),
            FunctionRunOutcome::Aborted { signal: Some(6) }
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("exit_134_without_record"),
                cargo,
                limits,
                false,
            )
            .expect("ordinary exit code 134 is distinct from SIGABRT"),
            FunctionRunOutcome::DidNotReturn {
                exit_code: Some(134),
                signal: None,
            }
        );
        assert_eq!(
            invoke_fixture(
                &user_source,
                &linked_method("overflow_stack"),
                cargo,
                limits,
                false,
            )
            .expect("Rust's Linux stack overflow handler terminates with SIGABRT"),
            FunctionRunOutcome::Aborted { signal: Some(6) }
        );
    }
}
