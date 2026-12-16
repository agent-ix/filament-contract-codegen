//! Bounded execution and fail-closed interpretation of Verus results.

use std::{
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest,
};

/// Verus release accepted by this runner.
pub const SUPPORTED_VERUS_VERSION: &str = "0.2026.11.02.8bf68ee";

/// Finite resource ceilings applied to both the version probe and verification run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunLimits {
    pub wall_clock: Duration,
    pub memory_bytes: NonZeroU64,
    pub output_bytes: NonZeroUsize,
}

/// A Verus invocation over one generated crate directory.
#[derive(Debug)]
pub struct VerusRunRequest {
    pub executable: PathBuf,
    pub crate_dir: PathBuf,
    pub limits: RunLimits,
    pub cancel: Cancel,
}

/// The exact command and tool identity are retained with every result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunRecord {
    pub version: String,
    pub executable: PathBuf,
    pub arguments: Vec<OsString>,
}

/// Terminal result. Only `Proved` represents successful proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusRunOutcome {
    Proved,
    ObligationFailed {
        obligation: String,
    },
    TimedOut,
    /// Execution stopped for cancellation or a bounded-resource cause.
    Stopped {
        cause: VerusStopCause,
    },
    Refused {
        reason: String,
    },
    MissingTool,
}

/// Typed process stop causes that cannot establish proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusStopCause {
    Cancelled { source: filament_exact::CancelCause },
    OutputOverLimit,
    MemoryLimitExceeded,
    MemoryObservationFailed { detail: String },
    OutputUnread { detail: String },
    InputOverLimit,
    InputUnread { detail: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunResult {
    pub record: Option<VerusRunRecord>,
    pub outcome: VerusRunOutcome,
}

/// Probe the selected executable, then verify `src/lib.rs` under the same process boundary.
pub fn run_verus(request: VerusRunRequest) -> VerusRunResult {
    let deadline = Instant::now() + request.limits.wall_clock;
    if !request.crate_dir.is_absolute() || !request.crate_dir.join("Cargo.toml").is_file() {
        return refused("crate directory must be absolute and contain Cargo.toml");
    }
    let probe = execute(
        &request.executable,
        vec![OsString::from("--version")],
        with_remaining(request.limits, deadline),
        request.cancel.clone(),
    );
    let (probe_code, probe_out, probe_err) = match probe {
        Ok(v) => v,
        Err(outcome) => {
            return VerusRunResult {
                record: None,
                outcome,
            }
        }
    };
    if probe_code != Some(0) {
        return refused("Verus version probe did not exit successfully");
    }
    let version_lines = std::str::from_utf8(&probe_out)
        .ok()
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("Version:"))
        .map(str::trim)
        .collect::<Vec<_>>();
    let version = match version_lines.as_slice() {
        [version] if !version.is_empty() && !version.chars().any(char::is_whitespace) => {
            (*version).to_owned()
        }
        _ => {
            return refused(format!(
                "unrecognized Verus version response: stdout={:?}, stderr={:?}",
                String::from_utf8_lossy(&probe_out),
                String::from_utf8_lossy(&probe_err)
            ));
        }
    };
    if version != SUPPORTED_VERUS_VERSION {
        return refused(format!("unsupported Verus version {version}"));
    }

    let arguments = vec![
        OsString::from("--crate-type"),
        OsString::from("lib"),
        request.crate_dir.join("src/lib.rs").into_os_string(),
    ];
    let record = VerusRunRecord {
        version,
        executable: request.executable.clone(),
        arguments: arguments.clone(),
    };
    let run = execute(
        &request.executable,
        arguments,
        with_remaining(request.limits, deadline),
        request.cancel,
    );
    let outcome = match run {
        Ok((Some(0), stdout, stderr)) if recognized_success(&stdout, &stderr) => {
            VerusRunOutcome::Proved
        }
        Ok((Some(_), stdout, stderr)) => match failed_obligation(&stdout, &stderr) {
            Some(obligation) => VerusRunOutcome::ObligationFailed { obligation },
            None => VerusRunOutcome::Refused {
                reason: "Verus exited unsuccessfully without a recognized obligation failure"
                    .into(),
            },
        },
        Ok(_) => VerusRunOutcome::Refused {
            reason: "Verus completed without a recognized exit status".into(),
        },
        Err(outcome) => outcome,
    };
    VerusRunResult {
        record: Some(record),
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn success_summary_requires_positive_coherent_verification() {
        assert!(recognized_success(
            b"verification results:: 1 verified, 0 errors",
            b""
        ));
        assert!(!recognized_success(
            b"verification results:: 0 verified, 0 errors",
            b""
        ));
        assert!(!recognized_success(
            b"verification results:: 1 verified, 0 errors\nverification results:: 1 verified, 2 errors",
            b""
        ));
        assert!(!recognized_success(
            b"verification results:: 1 verified",
            b""
        ));
        assert!(!recognized_success(
            b"unattributed: verification results:: 1 verified, 0 errors",
            b""
        ));
    }

    #[test]
    fn caller_deadline_is_shared_across_processes() {
        let deadline = Instant::now() + Duration::from_millis(50);
        std::thread::sleep(Duration::from_millis(20));
        let remaining = with_remaining(
            RunLimits {
                wall_clock: Duration::from_secs(10),
                memory_bytes: NonZeroU64::new(1).unwrap(),
                output_bytes: NonZeroUsize::new(1).unwrap(),
            },
            deadline,
        )
        .wall_clock;
        assert!(remaining < Duration::from_millis(40));
        assert!(remaining > Duration::ZERO);
    }

    fn fixture(source: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "verus-run-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(
            path.join("Cargo.toml"),
            "[package]\nname='proof-fixture'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        fs::write(path.join("src/lib.rs"), source).unwrap();
        path
    }

    fn executable() -> PathBuf {
        std::env::var_os("VERUS_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(
                    "/home/peter/.local/opt/verus/0.2026.11.02.8bf68ee/verus-x86-linux/verus",
                )
            })
    }

    fn request(crate_dir: PathBuf, wall_clock: Duration) -> VerusRunRequest {
        VerusRunRequest {
            executable: executable(),
            crate_dir,
            limits: RunLimits {
                wall_clock,
                memory_bytes: NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
                output_bytes: NonZeroUsize::new(1024 * 1024).unwrap(),
            },
            cancel: Cancel::new(),
        }
    }

    #[test]
    fn real_verus_proves_small_function() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn identity() { assert(1 + 1 == 2); } }\n",
        );
        let result = run_verus(request(path.clone(), Duration::from_secs(30)));
        assert_eq!(result.outcome, VerusRunOutcome::Proved, "{result:?}");
        assert!(result
            .record
            .unwrap()
            .arguments
            .iter()
            .any(|arg| arg == path.join("src/lib.rs").as_os_str()));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_reports_failed_obligation() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn false_claim() { assert(false); } }\n",
        );
        let result = run_verus(request(path.clone(), Duration::from_secs(30)));
        assert!(
            matches!(result.outcome, VerusRunOutcome::ObligationFailed { .. }),
            "{result:?}"
        );
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn real_verus_run_times_out() {
        let path = fixture(
            "use vstd::prelude::*;\nverus! { proof fn timeout() { assert(forall |x: int| x * x >= 0); } }\n",
        );
        let result = run_verus(request(path.clone(), Duration::from_millis(1)));
        assert_eq!(result.outcome, VerusRunOutcome::TimedOut, "{result:?}");
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn missing_verus_is_not_a_pass() {
        let path = fixture("use vstd::prelude::*;\nverus! { proof fn identity() {} }\n");
        let mut run = request(path.clone(), Duration::from_secs(1));
        run.executable = path.join("missing-verus");
        assert_eq!(run_verus(run).outcome, VerusRunOutcome::MissingTool);
        fs::remove_dir_all(path).unwrap();
    }
}

fn execute(
    executable: &Path,
    arguments: Vec<OsString>,
    limits: RunLimits,
    cancel: Cancel,
) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome> {
    let request = ProcessRequest {
        executable: executable.to_owned(),
        arguments,
        stdin: Vec::new(),
        limits: ProcessLimits {
            input_bytes: NonZeroUsize::new(1).expect("one is nonzero"),
            wall_clock: limits.wall_clock,
            output_bytes: limits.output_bytes,
            memory_bytes: Some(limits.memory_bytes),
        },
        cancel,
    };
    let run = run_bounded_process(request).map_err(|error| VerusRunOutcome::Refused {
        reason: format!("bounded process failed: {error}"),
    })?;
    match run.outcome {
        ProcessOutcome::MissingTool => Err(VerusRunOutcome::MissingTool),
        ProcessOutcome::TimedOut => Err(VerusRunOutcome::TimedOut),
        ProcessOutcome::Cancelled { source } => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::Cancelled { source },
        }),
        ProcessOutcome::OutputOverLimit { .. } => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::OutputOverLimit,
        }),
        ProcessOutcome::MemoryLimitExceeded => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::MemoryLimitExceeded,
        }),
        ProcessOutcome::MemoryObservationFailed { detail } => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::MemoryObservationFailed { detail },
        }),
        ProcessOutcome::OutputUnread { detail, .. } => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::OutputUnread { detail },
        }),
        ProcessOutcome::InputOverLimit => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::InputOverLimit,
        }),
        ProcessOutcome::InputUnread { detail } => Err(VerusRunOutcome::Stopped {
            cause: VerusStopCause::InputUnread { detail },
        }),
        ProcessOutcome::Completed { exit_code, .. } => match (run.stdout, run.stderr) {
            (Some(stdout), Some(stderr)) => Ok((exit_code, stdout, stderr)),
            _ => Err(VerusRunOutcome::Refused {
                reason: "Verus output was unread".into(),
            }),
        },
    }
}

fn recognized_success(stdout: &[u8], stderr: &[u8]) -> bool {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let mut summaries = Vec::new();
    for line in text
        .lines()
        .filter(|line| line.trim_start().starts_with("verification results::"))
    {
        let Some(summary) = parse_summary(line) else {
            return false;
        };
        summaries.push(summary);
    }
    summaries.len() == 1 && summaries[0].0 > 0 && summaries[0].1 == 0
}

fn parse_summary(line: &str) -> Option<(u64, u64)> {
    let rest = line.trim().strip_prefix("verification results::")?.trim();
    let (verified, rest) = rest.split_once(" verified, ")?;
    let (errors, tail) = rest.split_once(" errors")?;
    if !tail.trim().is_empty() || verified.is_empty() || errors.is_empty() {
        return None;
    }
    Some((verified.parse().ok()?, errors.parse().ok()?))
}

fn with_remaining(limits: RunLimits, deadline: Instant) -> RunLimits {
    RunLimits {
        wall_clock: deadline.saturating_duration_since(Instant::now()),
        ..limits
    }
}

fn failed_obligation(stdout: &[u8], stderr: &[u8]) -> Option<String> {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    text.lines()
        .map(str::trim)
        .find(|line| {
            line.starts_with("error:")
                && [
                    "assertion failed",
                    "precondition not satisfied",
                    "postcondition not satisfied",
                    "loop invariant",
                    "invariant not maintained",
                    "cannot prove",
                ]
                .iter()
                .any(|diagnostic| line.contains(diagnostic))
        })
        .map(str::to_owned)
}

fn refused(reason: impl Into<String>) -> VerusRunResult {
    VerusRunResult {
        record: None,
        outcome: VerusRunOutcome::Refused {
            reason: reason.into(),
        },
    }
}
