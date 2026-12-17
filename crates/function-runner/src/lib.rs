// SPDX-License-Identifier: AGPL-3.0-or-later
#![forbid(unsafe_code)]
#![deny(missing_docs)]

//! Replays one linked Rust function in a confined package copied from a sealed user snapshot.
//!
//! This crate owns process construction and the bounded result envelope. The generated item's
//! existing Rust link and type spellings are the only mapping inputs; this crate does not map FSL
//! types to Rust types and does not depend on Kani generation or execution.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as FmtWrite,
    fs,
    io::{self, Read},
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
    time::Duration,
};

use filament_codegen_rule_function::{ResolvedFunction, ResolvedParameter};
use filament_codegen_user_source::{
    create_confined_launcher, SnapshotError, UserProofBoundaryError, UserSourceSnapshot,
};
use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

/// Maximum source generated for one concrete call target.
pub const MAX_TARGET_SOURCE_BYTES: usize = 512 * 1024;
/// Maximum result envelope read from the generated target.
pub const MAX_RESULT_BYTES: u64 = 64 * 1024;

/// A named concrete value already selected by the generated item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NamedInput {
    /// The declaration name from the generated item.
    pub name: String,
    /// Concrete scalar input.
    pub value: InputValue,
}

/// Concrete input scalar supported by the current generated Rust ABI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InputValue {
    /// Boolean input.
    Boolean(bool),
    /// Signed integer input, checked against the linked Rust width before launch.
    Integer(i128),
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

/// A concrete observed scalar returned from the linked user function.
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
}

/// One named, Rust-typed input or observed value.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NamedConcreteValue {
    /// The declaration name supplied by the generated item.
    pub name: String,
    /// Rust type spelling supplied by the generated item.
    pub rust_type: String,
    /// Concrete scalar value.
    pub value: ConcreteValue,
}

/// Complete concrete values from one completed user-function invocation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConcreteObservation {
    /// Fully-qualified linked receiver type.
    pub receiver_type: String,
    /// Fully-qualified linked function.
    pub function: String,
    /// Receiver fields before the call.
    pub pre_state: Vec<NamedConcreteValue>,
    /// Named arguments in Rust declaration order.
    pub arguments: Vec<NamedConcreteValue>,
    /// Return value, including unit.
    pub result: NamedConcreteValue,
    /// Receiver fields after the call.
    pub post_state: Vec<NamedConcreteValue>,
}

/// Result of one bounded user-function invocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FunctionRunOutcome {
    /// The function returned and the complete typed output was read.
    Completed(ConcreteObservation),
    /// The function panicked; a matching proof prediction remains inconclusive, not refuted.
    Panicked {
        /// Whether the proof predicted this panic for the same concrete inputs.
        predicted: bool,
    },
    /// The generated process did not finish before its wall-clock ceiling.
    TimedOut,
    /// The generated process exceeded its memory ceiling.
    MemoryLimitExceeded,
    /// The process output stream exceeded its configured bound.
    OutputOverLimit,
    /// The process ended without a trusted result envelope.
    DidNotReturn {
        /// Child exit code, when the process supplied one.
        exit_code: Option<i32>,
        /// Terminating signal, when the process supplied one.
        signal: Option<i32>,
    },
    /// The caller cancelled the run.
    Cancelled,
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
    /// The generated result envelope was missing, oversized, malformed or inconsistent.
    #[error("generated function-run result was not a complete typed envelope")]
    InvalidResult,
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
    },
}

/// Build and run one generated target against the exact sealed source snapshot.
///
/// The target uses the resolved Rust type metadata to construct the receiver and arguments.
/// Printed text is captured only as bounded diagnostic output and is never parsed as a result.
#[implements("FR-017-AC-74", "FR-017-AC-75", "FR-485-AC-10", "FR-485-AC-13")]
pub fn run_function(
    request: &FunctionRunRequest<'_>,
) -> Result<FunctionRunOutcome, FunctionRunError> {
    let (source, expected) = render_target(request.function, request.inputs)?;
    if !request.cargo.is_absolute() {
        return Err(refusal("cargo", "selected executable must be absolute"));
    }
    request.user_source.verify()?;
    let proof = request.user_source.create_proof_tree()?;
    let target = proof.path().join("target");
    fs::create_dir_all(&target)?;
    prepare_package(proof.path(), request.user_source, &source)?;
    let launcher = create_confined_launcher(proof.path(), &target, request.cargo)?;
    let lock = bounded_process(
        &launcher,
        vec!["generate-lockfile".into(), "--offline".into()],
        request,
    )?;
    match lock.outcome {
        ProcessOutcome::Completed { success: true, .. } => {}
        ProcessOutcome::MemoryLimitExceeded => return Ok(FunctionRunOutcome::MemoryLimitExceeded),
        ProcessOutcome::TimedOut => return Ok(FunctionRunOutcome::TimedOut),
        ProcessOutcome::OutputOverLimit { .. } => return Ok(FunctionRunOutcome::OutputOverLimit),
        ProcessOutcome::Cancelled { .. } => return Ok(FunctionRunOutcome::Cancelled),
        _ => {
            return Err(FunctionRunError::Build {
                detail: process_detail(&lock),
            });
        }
    }
    let build = bounded_process(
        &launcher,
        vec![
            "build".into(),
            "--offline".into(),
            "--locked".into(),
            "--jobs".into(),
            "4".into(),
            "--manifest-path".into(),
            proof.path().join("Cargo.toml").into_os_string(),
            "--target-dir".into(),
            target.clone().into_os_string(),
            "--bin".into(),
            "filament-function-runner".into(),
        ],
        request,
    )?;
    match build.outcome {
        ProcessOutcome::Completed { success: true, .. } => {}
        ProcessOutcome::MemoryLimitExceeded => return Ok(FunctionRunOutcome::MemoryLimitExceeded),
        ProcessOutcome::TimedOut => return Ok(FunctionRunOutcome::TimedOut),
        ProcessOutcome::OutputOverLimit { .. } => return Ok(FunctionRunOutcome::OutputOverLimit),
        ProcessOutcome::Cancelled { .. } => return Ok(FunctionRunOutcome::Cancelled),
        _ => {
            return Err(FunctionRunError::Build {
                detail: process_detail(&build),
            });
        }
    }
    request.user_source.verify()?;
    let result_path = target.join(".function-run-result.json");
    let executable = target.join("debug/filament-function-runner");
    let run = bounded_process(
        &launcher,
        vec![
            executable.into_os_string(),
            result_path.clone().into_os_string(),
        ],
        request,
    )?;
    request.user_source.verify()?;
    if let Some(outcome) = classify_process_outcome(&run.outcome) {
        return Ok(outcome);
    }
    parse_result(&result_path, &expected, request.proof_predicted_panic)
}

fn classify_process_outcome(outcome: &ProcessOutcome) -> Option<FunctionRunOutcome> {
    match outcome {
        ProcessOutcome::Completed { success: true, .. } => None,
        ProcessOutcome::TimedOut => Some(FunctionRunOutcome::TimedOut),
        ProcessOutcome::MemoryLimitExceeded => Some(FunctionRunOutcome::MemoryLimitExceeded),
        ProcessOutcome::OutputOverLimit { .. } => Some(FunctionRunOutcome::OutputOverLimit),
        ProcessOutcome::Cancelled { .. } => Some(FunctionRunOutcome::Cancelled),
        ProcessOutcome::Completed {
            exit_code, signal, ..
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
        "[package]\nname = 'filament-function-runner'\nversion = '0.0.0'\nedition = {}\npublish = false\n[workspace]\n[dependencies]\nreplay_user_crate = {{ package = {package_name}, path = {user_path} }}\nserde_json = '=1.0.151'\n",
        toml_string(user.edition())
    );
    fs::write(proof.join("Cargo.toml"), manifest)?;
    if let Some(lockfile) = user.lockfile() {
        fs::write(proof.join("Cargo.lock"), lockfile)?;
    }
    fs::create_dir(proof.join("src"))?;
    fs::write(proof.join("src/main.rs"), source)
}

fn toml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Expected {
    receiver_type: String,
    function: String,
    pre_state: Vec<(String, String)>,
    arguments: Vec<(String, String)>,
    result: (String, String),
}

#[implements("FR-485-AC-10", "FR-485-AC-13")]
fn render_target(
    function: &ResolvedFunction,
    inputs: &[NamedInput],
) -> Result<(String, Expected), FunctionRunError> {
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
        "use std::{fs::OpenOptions, io::Write, panic::{catch_unwind, AssertUnwindSafe}};\n\
         fn main() {\nlet result_path = std::env::args_os().nth(1).expect(\"result path\");\n",
    );
    let mut expected = Expected {
        receiver_type: receiver.clone(),
        function: function_path.clone(),
        pre_state: Vec::new(),
        arguments: Vec::new(),
        result: (
            "result".to_owned(),
            function
                .return_type
                .clone()
                .unwrap_or_else(|| "()".to_owned()),
        ),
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
    for (index, field) in function.fields.iter().enumerate() {
        writeln!(
            source,
            "let before_{index} = {};",
            value_expression(
                &field.model_name,
                &field.rust_type,
                &format!("field_{index}")
            )
        )
        .ok();
    }
    let mut parameters: Vec<&ResolvedParameter> = function.parameters.iter().collect();
    parameters.sort_by_key(|parameter| parameter.rust_position);
    for (index, parameter) in parameters.iter().enumerate() {
        if parameter.rust_position != index {
            return Err(refusal(
                &parameter.model_name,
                "argument positions are not dense",
            ));
        }
        let ident = format!("parameter_{index}");
        let value = values[parameter.model_name.as_str()];
        let expression = rust_literal(&parameter.rust_type, value, &parameter.model_name)?;
        writeln!(
            source,
            "let {ident}: {} = {expression};",
            parameter.rust_type
        )
        .ok();
        expected
            .arguments
            .push((parameter.model_name.clone(), parameter.rust_type.clone()));
    }
    let arguments = (0..parameters.len())
        .map(|index| format!("parameter_{index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let args_json = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            value_expression(
                &parameter.model_name,
                &parameter.rust_type,
                &format!("parameter_{index}"),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let before_json = (0..function.fields.len())
        .map(|index| format!("before_{index}"))
        .collect::<Vec<_>>()
        .join(",");
    writeln!(
        source,
        "let before = serde_json::json!({{\"pre_state\":[{before_json}],\"arguments\":[{args_json}]}});"
    )
    .ok();
    let comma = if arguments.is_empty() { "" } else { ", " };
    let call = format!("::replay_user_crate::{function_path}(&mut receiver{comma}{arguments})");
    let post_json = function
        .fields
        .iter()
        .map(|field| {
            let rust_field = rust_ident(&field.rust_name).unwrap_or_default();
            value_expression(
                &field.model_name,
                &field.rust_type,
                &format!("receiver.{rust_field}"),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let result_json = result_expression(function.return_type.as_deref());
    writeln!(
        source,
        "let outcome = catch_unwind(AssertUnwindSafe(|| {call}));\nlet report = match outcome {{\nErr(_) => serde_json::json!({{\"format\":\"filament.function-run/v1\",\"status\":\"panicked\"}}),\nOk(result) => {{ let post_state = serde_json::json!([{post_json}]); let result = {result_json}; serde_json::json!({{\"format\":\"filament.function-run/v1\",\"status\":\"completed\",\"observation\":{{\"receiver_type\":{},\"function\":{},\"pre_state\":before[\"pre_state\"].clone(),\"arguments\":before[\"arguments\"].clone(),\"result\":result,\"post_state\":post_state}}}}) }}\n}};\nlet mut output = OpenOptions::new().write(true).create_new(true).open(result_path).expect(\"new result file\");\nlet bytes = serde_json::to_vec(&report).expect(\"serializable result\");\noutput.write_all(&bytes).expect(\"result write\");\n}}",
        json_string(&receiver),
        json_string(&function_path)
    )
    .ok();
    source.push_str(
        "\n#[derive(serde::Serialize)] #[serde(tag=\"kind\",content=\"value\",rename_all=\"snake_case\")] enum ConcreteValue { Boolean(bool), Integer(String), Unit }\n#[derive(serde::Serialize)] struct NamedValue { name: &'static str, rust_type: &'static str, value: ConcreteValue }\nfn boolean(name: &'static str, rust_type: &'static str, value: bool) -> NamedValue { NamedValue { name, rust_type, value: ConcreteValue::Boolean(value) } }\nfn integer<T: ToString>(name: &'static str, rust_type: &'static str, value: T) -> NamedValue { NamedValue { name, rust_type, value: ConcreteValue::Integer(value.to_string()) } }\n",
    );
    if source.len() > MAX_TARGET_SOURCE_BYTES {
        return Err(refusal("target", "generated source exceeds its bound"));
    }
    let result_type = function
        .return_type
        .clone()
        .unwrap_or_else(|| "()".to_owned());
    if result_type == "()" {
        expected.result = ("result".to_owned(), result_type);
    } else if !scalar_type(&result_type) {
        return Err(refusal(
            "result",
            "linked return type is not a supported scalar",
        ));
    }
    Ok((source, expected))
}

fn result_expression(return_type: Option<&str>) -> String {
    match return_type {
        None => "NamedValue { name: \"result\", rust_type: \"()\", value: ConcreteValue::Unit }".to_owned(),
        Some("bool") => "boolean(\"result\", \"bool\", result)".to_owned(),
        Some(ty) if signed_width(ty).is_some() => {
            format!("integer(\"result\", {}, result)", json_string(ty))
        }
        Some(_) => "NamedValue { name: \"result\", rust_type: \"unsupported\", value: ConcreteValue::Unit }".to_owned(),
    }
}

fn value_expression(name: &str, rust_type: &str, expression: &str) -> String {
    let constructor = if rust_type == "bool" {
        "boolean"
    } else {
        "integer"
    };
    format!(
        "{constructor}({}, {}, {expression})",
        json_string(name),
        json_string(rust_type)
    )
}

fn parse_result(
    path: &Path,
    expected: &Expected,
    predicted_panic: bool,
) -> Result<FunctionRunOutcome, FunctionRunError> {
    let file = fs::File::open(path).map_err(|_| FunctionRunError::InvalidResult)?;
    let mut bytes = Vec::new();
    file.take(MAX_RESULT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FunctionRunError::InvalidResult)?;
    if bytes.len() as u64 > MAX_RESULT_BYTES {
        return Err(FunctionRunError::InvalidResult);
    }
    let report: WireReport =
        serde_json::from_slice(&bytes).map_err(|_| FunctionRunError::InvalidResult)?;
    match report {
        WireReport::Panicked { format } if format == "filament.function-run/v1" => {
            Ok(FunctionRunOutcome::Panicked {
                predicted: predicted_panic,
            })
        }
        WireReport::Completed {
            format,
            observation,
        } if format == "filament.function-run/v1" && matches_expected(&observation, expected) => {
            Ok(FunctionRunOutcome::Completed(observation))
        }
        _ => Err(FunctionRunError::InvalidResult),
    }
}

fn matches_expected(observation: &ConcreteObservation, expected: &Expected) -> bool {
    observation.receiver_type == expected.receiver_type
        && observation.function == expected.function
        && named_match(&observation.pre_state, &expected.pre_state)
        && named_match(&observation.arguments, &expected.arguments)
        && observation.result.name == expected.result.0
        && observation.result.rust_type == expected.result.1
        && named_match(&observation.post_state, &expected.pre_state)
}

fn named_match(values: &[NamedConcreteValue], expected: &[(String, String)]) -> bool {
    values.len() == expected.len()
        && values
            .iter()
            .zip(expected)
            .all(|(value, (name, rust_type))| value.name == *name && value.rust_type == *rust_type)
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
            let fits = width == 128
                || (-(1_i128 << (width - 1))..=(1_i128 << (width - 1)) - 1).contains(value);
            if fits {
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    static RESULT_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

    fn function() -> ResolvedFunction {
        ResolvedFunction {
            model_operation: "mutate".to_owned(),
            declaring_object: filament_exact::NodeKey::new(
                "test",
                vec![filament_exact::PathSegment::Text("object".to_owned())],
                0,
            )
            .expect("fixture node"),
            receiver_object: filament_exact::NodeKey::new(
                "test",
                vec![filament_exact::PathSegment::Text("object".to_owned())],
                0,
            )
            .expect("fixture node"),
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
            }],
            return_type: Some("bool".to_owned()),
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

    fn expected() -> Expected {
        Expected {
            receiver_type: "sample::Counter".to_owned(),
            function: "sample::Counter::step".to_owned(),
            pre_state: vec![("count".to_owned(), "i64".to_owned())],
            arguments: vec![("delta".to_owned(), "i64".to_owned())],
            result: ("result".to_owned(), "bool".to_owned()),
        }
    }

    fn observation(result: bool) -> ConcreteObservation {
        ConcreteObservation {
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

    fn write_report(path: &Path, report: serde_json::Value) {
        fs::write(path, serde_json::to_vec(&report).unwrap()).unwrap();
    }

    fn fixture_snapshot() -> UserSourceSnapshot {
        UserSourceSnapshot::capture(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/user-crate/Cargo.toml"),
        )
        .unwrap()
    }

    #[test]
    fn generated_target_calls_linked_method_and_writes_typed_result_out_of_band() {
        let (source, expected) =
            render_target(&function(), &inputs()).expect("valid generated link");
        assert!(source
            .contains("::replay_user_crate::sample::Counter::step(&mut receiver, parameter_0)"));
        assert!(source.contains("OpenOptions::new().write(true).create_new(true)"));
        assert!(!source.contains("std::io::stdout"));
        assert_eq!(
            expected.pre_state,
            vec![("count".to_owned(), "i64".to_owned())]
        );
        assert_eq!(
            expected.arguments,
            vec![("delta".to_owned(), "i64".to_owned())]
        );
    }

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

    #[test]
    fn integer_width_mismatch_refuses_before_run() {
        let mut linked = function();
        linked.fields[0].rust_type = "i8".to_owned();
        linked.fields[0].rust_width = Some(8);
        let mut values = inputs();
        values[0].value = InputValue::Integer(128);
        assert!(matches!(
            render_target(&linked, &values),
            Err(FunctionRunError::Refused { name, .. }) if name == "count"
        ));
    }

    #[test]
    fn result_reader_ignores_stdout_and_requires_private_result_file() {
        let path = result_path("missing");
        assert!(matches!(
            parse_result(&path, &expected(), false),
            Err(FunctionRunError::InvalidResult)
        ));
    }

    #[test]
    fn completed_observation_retains_concrete_mismatch_for_driver_settlement() {
        let path = result_path("mismatch");
        write_report(
            &path,
            serde_json::json!({
                "status": "completed",
                "format": "filament.function-run/v1",
                "observation": observation(false),
            }),
        );

        let result = parse_result(&path, &expected(), false).unwrap();
        assert_eq!(
            result,
            FunctionRunOutcome::Completed(observation(false)),
            "the Codegen runner returns observed values; the later Driver join compares them"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn proof_predicted_and_unpredicted_panics_remain_distinct() {
        let path = result_path("panic");
        write_report(
            &path,
            serde_json::json!({
                "status": "panicked",
                "format": "filament.function-run/v1",
            }),
        );

        assert_eq!(
            parse_result(&path, &expected(), true).unwrap(),
            FunctionRunOutcome::Panicked { predicted: true }
        );
        assert_eq!(
            parse_result(&path, &expected(), false).unwrap(),
            FunctionRunOutcome::Panicked { predicted: false }
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn oversized_private_result_is_rejected() {
        let path = result_path("oversized");
        fs::write(&path, vec![b'x'; MAX_RESULT_BYTES as usize + 1]).unwrap();
        assert!(matches!(
            parse_result(&path, &expected(), false),
            Err(FunctionRunError::InvalidResult)
        ));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn deadline_memory_and_stream_limits_remain_noncompletion_outcomes() {
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::TimedOut),
            Some(FunctionRunOutcome::TimedOut)
        );
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::MemoryLimitExceeded),
            Some(FunctionRunOutcome::MemoryLimitExceeded)
        );
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::OutputOverLimit {
                stream: filament_process_runner::launch::CaptureStream::Stdout,
            }),
            Some(FunctionRunOutcome::OutputOverLimit)
        );
        assert_eq!(
            classify_process_outcome(&ProcessOutcome::Completed {
                success: false,
                exit_code: Some(101),
                signal: None,
            }),
            Some(FunctionRunOutcome::DidNotReturn {
                exit_code: Some(101),
                signal: None,
            })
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

    #[cfg(target_os = "linux")]
    #[implements("FR-017-AC-75")]
    #[test]
    fn confined_runner_observes_real_linked_function_not_printed_json() {
        let user_source = fixture_snapshot();
        let cargo = std::env::var_os("CARGO").expect("Cargo supplies its executable path");
        let cargo = Path::new(&cargo);
        assert!(cargo.is_absolute(), "Cargo executable must be absolute");
        let cancel = Cancel::new();
        let result = run_function(&FunctionRunRequest {
            user_source: &user_source,
            function: &function(),
            inputs: &inputs(),
            cargo,
            proof_predicted_panic: false,
            limits: RunLimits {
                wall_clock: Duration::from_secs(90),
                memory_bytes: NonZeroU64::new(1024 * 1024 * 1024).unwrap(),
                output_bytes: NonZeroUsize::new(4096).unwrap(),
            },
            cancel: &cancel,
        })
        .expect("sandboxed linked call should produce a typed result");
        assert_eq!(result, FunctionRunOutcome::Completed(observation(false)));
    }
}
