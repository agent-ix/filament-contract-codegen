//! Shared bounded child execution. Backend-specific interpretation stays with the caller.

use std::{
    ffi::{OsStr, OsString},
    fmt, io,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::launch::{
    failure_phase, run_bounded_process_internal, CaptureLimit, CaptureStream, LaunchFailurePhase,
    LaunchOutcome, MemoryStop,
};
use filament_exact::{Cancel, CancelCause};
use ix_trace_rs::implements;

/// Finite limits for one direct child invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessLimits {
    /// Maximum query bytes supplied on stdin.
    pub input_bytes: NonZeroUsize,
    /// Maximum elapsed execution time.
    pub wall_clock: Duration,
    /// Maximum bytes retained per stream, or across both streams in shared mode.
    pub output_bytes: NonZeroUsize,
    /// Optional resident-memory ceiling for this direct process-group invocation.
    /// `None` means the runner imposes no memory ceiling.
    pub memory_bytes: Option<NonZeroU64>,
}

/// A direct child invocation, with no shell or command-string interpretation.
#[derive(Debug)]
pub struct ProcessRequest {
    /// Absolute selected executable path.
    pub executable: PathBuf,
    /// Arguments passed unchanged to the executable.
    pub arguments: Vec<OsString>,
    /// Exact input bytes passed on stdin.
    pub stdin: Vec<u8>,
    /// Caller-selected per-invocation limits.
    pub limits: ProcessLimits,
    /// Caller-owned cancellation handle, shared with the invocation.
    pub cancel: Cancel,
}

/// Why a bounded child finished or refused; output is never truncated into a success.
#[derive(Debug)]
pub enum ProcessOutcome {
    /// The selected executable was absent before spawn.
    MissingTool,
    /// Input exceeded the caller's limit before spawn.
    InputOverLimit,
    /// Child exited after consuming the complete supplied input.
    Completed {
        /// Whether the child reported a successful exit.
        success: bool,
        /// Numeric exit status when the operating system supplies one.
        exit_code: Option<i32>,
        /// Terminating signal when the child was killed by one.
        signal: Option<i32>,
    },
    /// The deadline was reached.
    TimedOut,
    /// One output stream exceeded its limit.
    OutputOverLimit {
        /// The stream that exceeded its limit.
        stream: CaptureStream,
    },
    /// The owned process group exceeded its caller-selected memory ceiling.
    MemoryLimitExceeded,
    /// The host cannot provide the required hard process-group memory ceiling.
    MemoryEnforcementUnavailable {
        /// Why the host could not enforce the requested ceiling.
        detail: String,
    },
    /// Memory use could not be sampled while enforcing the caller's ceiling.
    MemoryObservationFailed {
        /// Why memory use could not be sampled.
        detail: String,
    },
    /// One output stream could not be read whole.
    OutputUnread {
        /// The unread stream.
        stream: CaptureStream,
        /// Why the stream could not be read whole.
        detail: String,
    },
    /// Exact stdin bytes could not be written whole.
    InputUnread {
        /// Why stdin could not be written whole.
        detail: String,
    },
    /// A caller-owned cancellation stopped the child.
    Cancelled {
        /// The caller's retained first cancellation cause.
        source: CancelCause,
    },
}

/// Selected invocation and actual outcome, including whether a child started.
#[derive(Debug)]
pub struct ProcessRun {
    /// Selected executable path.
    pub executable: PathBuf,
    /// Selected argument vector.
    pub arguments: Vec<OsString>,
    /// Limits actually applied to this invocation.
    pub limits: ProcessLimits,
    /// Whether a child was spawned before the outcome.
    pub started: bool,
    /// Bounded raw stdout, including a prefix on a stopped or over-limit run; absent if unread.
    pub stdout: Option<Vec<u8>>,
    /// Bounded raw stderr, including a prefix on a stopped or over-limit run; absent if unread.
    pub stderr: Option<Vec<u8>>,
    /// Host-scope cleanup failure retained without replacing a caller cancellation/deadline.
    pub memory_enforcement_error: Option<String>,
    /// Typed completion or refusal.
    pub outcome: ProcessOutcome,
}

/// The operation that failed before a trustworthy child outcome was available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessFailurePhase {
    /// The caller selected an invalid executable path.
    Selection,
    /// Direct child spawn failed.
    Spawn,
    /// Captured pipes could not be acquired.
    CaptureSetup,
    /// Child completion or reaping could not be confirmed.
    Wait,
    /// A process operation failed outside a named phase.
    Other,
}

/// A launch mechanism failure that prevents a trustworthy child outcome.
#[derive(Debug)]
pub enum ProcessError {
    /// Another process operation failed before a trustworthy outcome was available.
    Io {
        /// The operation that failed.
        phase: ProcessFailurePhase,
        /// The original operating-system error.
        source: io::Error,
    },
}

impl fmt::Display for ProcessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { phase, source } => {
                write!(formatter, "bounded process {phase:?} failed: {source}")
            }
        }
    }
}

impl std::error::Error for ProcessError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
        }
    }
}

/// Execute one bounded child with exact stdin and separate output streams.
#[implements("FR-045-AC-3")]
pub fn run_bounded_process(request: ProcessRequest) -> Result<ProcessRun, ProcessError> {
    run_bounded_process_with_env_removed(request, &[])
}

/// Execute with the supplied absolute deadline in place of the relative wall clock,
/// and one output allowance across both streams.
#[implements("FR-058-AC-10")]
pub fn run_bounded_process_until(
    request: ProcessRequest,
    deadline: Instant,
) -> Result<ProcessRun, ProcessError> {
    run_bounded_process_with_owners_and_env_removed(
        request,
        crate::owners::LaunchOwners::real(),
        &[],
        Some(deadline),
    )
}

/// Execute a bounded process after removing selected inherited environment variables.
///
/// This is for tool-owned environment controls such as Rustup's compiler selection. It avoids
/// changing the parent process environment and applies to the complete child process tree.
#[implements("FR-045-AC-3")]
pub fn run_bounded_process_with_env_removed(
    request: ProcessRequest,
    variables: &[&OsStr],
) -> Result<ProcessRun, ProcessError> {
    run_bounded_process_with_owners_and_env_removed(
        request,
        crate::owners::LaunchOwners::real(),
        variables,
        None,
    )
}

#[cfg(test)]
fn run_bounded_process_with_owners(
    request: ProcessRequest,
    owners: std::sync::Arc<crate::owners::LaunchOwners>,
) -> Result<ProcessRun, ProcessError> {
    run_bounded_process_with_owners_and_env_removed(request, owners, &[], None)
}

fn run_bounded_process_with_owners_and_env_removed(
    request: ProcessRequest,
    owners: std::sync::Arc<crate::owners::LaunchOwners>,
    env_remove: &[&OsStr],
    absolute_deadline: Option<Instant>,
) -> Result<ProcessRun, ProcessError> {
    let ProcessRequest {
        executable,
        arguments,
        stdin,
        limits,
        cancel,
    } = request;
    let finish = |started, outcome, stdout, stderr| ProcessRun {
        executable: executable.clone(),
        arguments: arguments.clone(),
        limits,
        started,
        stdout,
        stderr,
        outcome,
        memory_enforcement_error: None,
    };
    if let Some(deadline) = absolute_deadline {
        if let Some(source) = cancel.cause() {
            return Ok(finish(
                false,
                ProcessOutcome::Cancelled { source },
                None,
                None,
            ));
        }
        if Instant::now() >= deadline {
            return Ok(finish(false, ProcessOutcome::TimedOut, None, None));
        }
    }
    if stdin.len() > limits.input_bytes.get() {
        return Ok(finish(false, ProcessOutcome::InputOverLimit, None, None));
    }
    if !executable.is_absolute() {
        return Err(ProcessError::Io {
            phase: ProcessFailurePhase::Selection,
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "selected executable must have an absolute path",
            ),
        });
    }
    match std::fs::metadata(&executable) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(ProcessError::Io {
                phase: ProcessFailurePhase::Selection,
                source: io::Error::other("selected executable is not a file"),
            });
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(finish(false, ProcessOutcome::MissingTool, None, None));
        }
        Err(error) => {
            return Err(ProcessError::Io {
                phase: ProcessFailurePhase::Selection,
                source: error,
            });
        }
    }
    let deadline = absolute_deadline
        .or_else(|| Instant::now().checked_add(limits.wall_clock))
        .ok_or_else(|| ProcessError::Io {
            phase: ProcessFailurePhase::Selection,
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "wall-clock limit cannot be represented",
            ),
        })?;
    let output_limit = if absolute_deadline.is_some() {
        CaptureLimit::Shared(limits.output_bytes.get())
    } else {
        CaptureLimit::Separate(limits.output_bytes.get())
    };
    let run = run_bounded_process_internal(
        &executable,
        &arguments,
        stdin,
        limits.wall_clock,
        output_limit,
        deadline,
        &cancel,
        limits.memory_bytes.map(NonZeroU64::get),
        &owners,
        env_remove,
    )
    .map_err(|error| ProcessError::Io {
        phase: match failure_phase(&error) {
            Some(LaunchFailurePhase::Spawn) => ProcessFailurePhase::Spawn,
            Some(LaunchFailurePhase::CaptureSetup) => ProcessFailurePhase::CaptureSetup,
            Some(LaunchFailurePhase::Wait) => ProcessFailurePhase::Wait,
            None => ProcessFailurePhase::Other,
        },
        source: error,
    })?;
    let (outcome, completed_streams) = match run.memory_stop {
        Some(MemoryStop::Exceeded { .. }) => (ProcessOutcome::MemoryLimitExceeded, None),
        Some(MemoryStop::ExceededTeardownUnconfirmed { detail, .. }) => {
            (ProcessOutcome::MemoryObservationFailed { detail }, None)
        }
        Some(MemoryStop::ObservationFailed { detail }) => {
            (ProcessOutcome::MemoryObservationFailed { detail }, None)
        }
        None => match (run.outcome, run.input_failure) {
            (
                LaunchOutcome::Completed {
                    exited_successfully,
                    exit_code,
                    terminating_signal,
                    streams,
                },
                input_failure,
            ) => (
                match input_failure {
                    Some(detail) => ProcessOutcome::InputUnread { detail },
                    None => ProcessOutcome::Completed {
                        success: exited_successfully,
                        exit_code,
                        signal: terminating_signal,
                    },
                },
                Some(streams),
            ),
            (LaunchOutcome::OutputOverLimit { stream, .. }, _) => {
                (ProcessOutcome::OutputOverLimit { stream }, None)
            }
            (LaunchOutcome::OutputUnread { stream, detail }, _) => {
                (ProcessOutcome::OutputUnread { stream, detail }, None)
            }
            (LaunchOutcome::Cancelled { source }, _) => {
                (ProcessOutcome::Cancelled { source }, None)
            }
            (LaunchOutcome::TimedOut, Some(detail)) => {
                (ProcessOutcome::InputUnread { detail }, None)
            }
            (LaunchOutcome::TimedOut, None) => (ProcessOutcome::TimedOut, None),
            (LaunchOutcome::MemoryLimitExceeded, _) => (ProcessOutcome::MemoryLimitExceeded, None),
            (LaunchOutcome::MemoryEnforcementUnavailable { detail }, _) => (
                ProcessOutcome::MemoryEnforcementUnavailable { detail },
                None,
            ),
            (LaunchOutcome::MemoryObservationFailed { detail, .. }, _) => {
                (ProcessOutcome::MemoryObservationFailed { detail }, None)
            }
        },
    };
    let (stdout, stderr) = match completed_streams {
        Some(streams) => (Some(streams.stdout), Some(streams.stderr)),
        None => (run.partial_stdout, run.partial_stderr),
    };
    let mut result = finish(run.started, outcome, stdout, stderr);
    result.memory_enforcement_error = run.memory_enforcement_error;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    };

    use super::*;
    use crate::{memory::ProcessGroupMemorySource, owners::LaunchOwners};
    use ix_trace_rs::trace;

    #[derive(Debug)]
    struct UnavailableMemoryScope;

    impl crate::memory::MemoryScopeControl for UnavailableMemoryScope {
        fn require_support(
            &self,
            _cancel: &Cancel,
            _deadline: Option<Instant>,
        ) -> Result<(), crate::memory::PreflightError> {
            Err(crate::memory::PreflightError::Host(io::Error::new(
                io::ErrorKind::Unsupported,
                "host has no hard process-group memory scope",
            )))
        }

        fn wrap(
            &self,
            _command: std::process::Command,
            _memory_limit_bytes: u64,
        ) -> io::Result<crate::memory::ScopedCommand> {
            unreachable!("an unavailable host must be refused before wrapping")
        }

        fn confirm(
            &self,
            _unit: &str,
            _limit: u64,
            _waiter: u32,
            _cancel: &Cancel,
            _deadline: Option<Instant>,
        ) -> Result<crate::memory::MemoryScope, crate::memory::PreflightError> {
            unreachable!("an unavailable host must be refused before launch")
        }

        fn settle(
            &self,
            _scope: &crate::memory::MemoryScope,
            _sample_during_teardown: &mut dyn FnMut(),
        ) -> crate::memory::MemoryScopeSettlement {
            unreachable!("an unavailable host has no scoped child")
        }

        fn cleanup_scope(&self, _scope: &crate::memory::MemoryScope) -> io::Result<()> {
            unreachable!("an unavailable host has no scoped child")
        }

        fn cleanup_unconfirmed(&self, _unit: &str) -> io::Result<()> {
            unreachable!("an unavailable host has no systemd unit")
        }
    }

    fn limits(input_bytes: usize, output_bytes: usize) -> ProcessLimits {
        ProcessLimits {
            input_bytes: NonZeroUsize::new(input_bytes).unwrap(),
            wall_clock: Duration::from_secs(5),
            output_bytes: NonZeroUsize::new(output_bytes).unwrap(),
            memory_bytes: None,
        }
    }

    #[derive(Debug)]
    struct OverMemoryLimit {
        samples: AtomicUsize,
        resident_bytes: u64,
        process_group: Mutex<Option<u32>>,
    }

    impl ProcessGroupMemorySource for OverMemoryLimit {
        fn resident_bytes(&self, process_group: u32, _scope: &std::path::Path) -> io::Result<u64> {
            self.samples.fetch_add(1, Ordering::Relaxed);
            *self.process_group.lock().expect("group lock") = Some(process_group);
            Ok(self.resident_bytes)
        }
    }

    #[trace("FR-045-AC-3", "TC-059")]
    #[test]
    fn sampled_rss_does_not_enforce_the_hard_scope_limit() {
        let sampler = Arc::new(OverMemoryLimit {
            samples: AtomicUsize::new(0),
            resident_bytes: 1025,
            process_group: Mutex::new(None),
        });
        let owners = LaunchOwners::real().with_process_group_memory(sampler.clone());
        let mut bounds = limits(1, 64);
        bounds.wall_clock = Duration::from_secs(5);
        bounds.memory_bytes =
            Some(NonZeroU64::new(1024 * 1024 * 1024).expect("memory cap is positive"));
        let run = run_bounded_process_with_owners(
            ProcessRequest {
                executable: "/bin/sleep".into(),
                arguments: vec!["0.1".into()],
                stdin: vec![],
                limits: bounds,
                cancel: Cancel::new(),
            },
            owners,
        )
        .unwrap();

        assert!(run.started);
        assert!(sampler.samples.load(Ordering::Relaxed) > 0);
        assert!(matches!(run.outcome, ProcessOutcome::Completed { .. }));
        let group = sampler
            .process_group
            .lock()
            .expect("group lock")
            .expect("the owned group was sampled");
        assert!(rustix::process::test_kill_process_group(
            rustix::process::Pid::from_raw(group as i32).expect("valid process-group id")
        )
        .is_err());
    }

    #[trace("FR-045-AC-3", "TC-059")]
    #[test]
    fn absent_memory_limit_does_not_sample_or_impose_a_runner_ceiling() {
        let sampler = Arc::new(OverMemoryLimit {
            samples: AtomicUsize::new(0),
            resident_bytes: u64::MAX,
            process_group: Mutex::new(None),
        });
        let owners = LaunchOwners::real().with_process_group_memory(sampler.clone());
        let run = run_bounded_process_with_owners(
            ProcessRequest {
                executable: "/usr/bin/true".into(),
                arguments: Vec::new(),
                stdin: Vec::new(),
                limits: limits(1, 64),
                cancel: Cancel::new(),
            },
            owners,
        )
        .unwrap();

        assert!(run.started);
        assert_eq!(sampler.samples.load(Ordering::Relaxed), 0);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::Completed { success: true, .. }
        ));
    }

    #[trace("FR-045-AC-3", "TC-059")]
    #[test]
    fn unavailable_process_group_memory_enforcement_is_a_typed_pre_spawn_outcome() {
        let owners =
            LaunchOwners::real().with_memory_scope_control(Arc::new(UnavailableMemoryScope));
        let mut bounded = limits(1, 64);
        bounded.memory_bytes =
            Some(NonZeroU64::new(1024 * 1024 * 1024).expect("memory cap is positive"));
        let run = run_bounded_process_with_owners(
            ProcessRequest {
                executable: std::env::current_exe().expect("test executable path"),
                arguments: Vec::new(),
                stdin: Vec::new(),
                limits: bounded,
                cancel: Cancel::new(),
            },
            owners,
        )
        .unwrap();

        assert!(!run.started);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::MemoryEnforcementUnavailable { ref detail }
                if detail.contains("hard process-group memory scope")
        ));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn exact_input_reaches_one_direct_child_and_returns_whole_output() {
        let bytes = b"(check-sat)\n(with spaces)\0\n".repeat(8_000);
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/cat".into(),
            arguments: vec!["-".into()],
            stdin: bytes.clone(),
            limits: limits(256 * 1024, 256 * 1024),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(run.started);
        assert_eq!(run.executable, PathBuf::from("/usr/bin/cat"));
        assert_eq!(run.arguments, vec![OsString::from("-")]);
        assert_eq!(run.limits, limits(256 * 1024, 256 * 1024));
        assert_eq!(run.stdout.as_deref(), Some(bytes.as_slice()));
        assert_eq!(run.stderr.as_deref(), Some(b"".as_slice()));
        match run.outcome {
            ProcessOutcome::Completed {
                success, exit_code, ..
            } => {
                assert!(success);
                assert_eq!(exit_code, Some(0));
            }
            other => panic!("expected complete exact input, got {other:?}"),
        }
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn input_excess_refuses_before_selected_program_can_start() {
        let marker = std::env::temp_dir().join(format!("cg-ir974-input-{}", std::process::id()));
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/touch".into(),
            arguments: vec![marker.as_os_str().to_owned()],
            stdin: vec![b'x'; 5],
            limits: limits(4, 1024),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(!run.started);
        assert!(matches!(run.outcome, ProcessOutcome::InputOverLimit));
        assert!(!marker.exists());
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn missing_selected_executable_refuses_without_starting_child() {
        let run = run_bounded_process(ProcessRequest {
            executable: "/nonexistent/cg-ir974-solver".into(),
            arguments: vec![],
            stdin: b"(check-sat)".to_vec(),
            limits: limits(1024, 1024),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(!run.started);
        assert!(matches!(run.outcome, ProcessOutcome::MissingTool));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn relative_executable_is_a_typed_selection_error() {
        let error = run_bounded_process(ProcessRequest {
            executable: "solver".into(),
            arguments: vec![],
            stdin: vec![],
            limits: limits(1, 64),
            cancel: Cancel::new(),
        })
        .unwrap_err();
        assert!(
            matches!(error, ProcessError::Io { phase: ProcessFailurePhase::Selection, source }
            if source.kind() == io::ErrorKind::InvalidInput)
        );
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn output_excess_stops_with_only_a_bounded_raw_prefix() {
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/yes".into(),
            arguments: vec![],
            stdin: vec![],
            limits: limits(1, 64),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(run.started);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::OutputOverLimit {
                stream: CaptureStream::Stdout
            }
        ));
        assert_eq!(run.stdout.as_ref().map(Vec::len), Some(64));
        assert!(run
            .stdout
            .as_ref()
            .is_some_and(|bytes| bytes.starts_with(b"y\n")));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn caller_cancellation_refuses_before_selected_program_starts() {
        let cancel = Cancel::new();
        cancel.cancel(CancelCause::Requested);
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/touch".into(),
            arguments: vec![],
            stdin: vec![],
            limits: limits(1, 64),
            cancel,
        })
        .unwrap();
        assert!(!run.started);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::Cancelled {
                source: CancelCause::Requested
            }
        ));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn nonzero_exit_keeps_status_and_whole_captured_streams() {
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/false".into(),
            arguments: vec![],
            stdin: vec![],
            limits: limits(1, 64),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(run.started);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::Completed {
                success: false,
                exit_code: Some(1),
                ..
            }
        ));
    }

    #[trace("FR-058-AC-10")]
    #[test]
    fn shared_output_cap_refuses_combined_overflow() {
        let request = || ProcessRequest {
            executable: "/bin/sh".into(),
            arguments: vec!["-c".into(), "printf 123456; printf 789abc >&2".into()],
            stdin: vec![],
            limits: limits(1, 10),
            cancel: Cancel::new(),
        };
        let separate = run_bounded_process(request()).unwrap();
        assert!(matches!(
            separate.outcome,
            ProcessOutcome::Completed { success: true, .. }
        ));
        let shared =
            run_bounded_process_until(request(), Instant::now() + Duration::from_secs(10)).unwrap();
        assert!(matches!(
            shared.outcome,
            ProcessOutcome::OutputOverLimit { .. }
        ));
        assert_eq!(
            shared.stdout.unwrap().len() + shared.stderr.unwrap().len(),
            10
        );
    }

    #[trace("FR-058-AC-10")]
    #[test]
    fn expired_absolute_deadline_never_starts_the_selected_program() {
        let run = run_bounded_process_until(
            ProcessRequest {
                executable: "/usr/bin/true".into(),
                arguments: vec![],
                stdin: vec![],
                limits: limits(1, 64),
                cancel: Cancel::new(),
            },
            Instant::now(),
        )
        .unwrap();
        assert!(!run.started);
        assert!(matches!(run.outcome, ProcessOutcome::TimedOut));
    }

    #[trace("FR-058-AC-10")]
    #[test]
    fn shared_output_launch_preserves_the_callers_deadline_cancellation() {
        let cancel = Cancel::new();
        cancel.cancel(CancelCause::Deadline);
        let run = run_bounded_process_until(
            ProcessRequest {
                executable: "/usr/bin/true".into(),
                arguments: vec![],
                stdin: vec![],
                limits: limits(1, 64),
                cancel,
            },
            Instant::now(),
        )
        .unwrap();
        assert!(!run.started);
        assert!(matches!(
            run.outcome,
            ProcessOutcome::Cancelled {
                source: CancelCause::Deadline
            }
        ));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn child_exit_before_consuming_input_refuses_as_unread_stdin() {
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/false".into(),
            arguments: vec![],
            stdin: vec![b'x'; 256 * 1024],
            limits: limits(256 * 1024, 64),
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(run.started);
        assert!(matches!(run.outcome, ProcessOutcome::InputUnread { .. }));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn running_child_stops_at_its_wall_clock_limit() {
        let mut bounds = limits(1, 64);
        bounds.wall_clock = Duration::from_secs(1);
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/sleep".into(),
            arguments: vec!["30".into()],
            stdin: vec![],
            limits: bounds,
            cancel: Cancel::new(),
        })
        .unwrap();
        assert!(run.started);
        assert!(matches!(run.outcome, ProcessOutcome::TimedOut));
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn overflowing_wall_clock_limit_refuses_before_spawn() {
        let marker = std::env::temp_dir().join(format!("cg-ir974-overflow-{}", std::process::id()));
        let mut bounds = limits(1, 64);
        bounds.wall_clock = Duration::MAX;
        let result = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/touch".into(),
            arguments: vec![marker.as_os_str().to_owned()],
            stdin: vec![],
            limits: bounds,
            cancel: Cancel::new(),
        });
        assert!(matches!(
            result,
            Err(ProcessError::Io { phase: ProcessFailurePhase::Selection, source })
                if source.kind() == io::ErrorKind::InvalidInput
        ));
        assert!(!marker.exists());
    }

    #[trace("FR-045-AC-3")]
    #[test]
    fn timed_out_child_retains_bounded_raw_output_without_a_success_status() {
        let mut bounds = limits(1, 64);
        bounds.wall_clock = Duration::from_secs(1);
        let run = run_bounded_process(ProcessRequest {
            executable: "/usr/bin/python3".into(),
            arguments: vec![
                "-c".into(),
                "import sys,time; sys.stdout.buffer.write(b'partial'); sys.stdout.flush(); time.sleep(30)".into(),
            ],
            stdin: vec![],
            limits: bounds,
            cancel: Cancel::new(),
        }).unwrap();
        assert!(run.started);
        assert!(matches!(run.outcome, ProcessOutcome::TimedOut));
        assert_eq!(run.stdout.as_deref(), Some(b"partial".as_slice()));
        assert_eq!(run.stderr.as_deref(), Some(b"".as_slice()));
    }

    #[cfg(unix)]
    #[trace("FR-045-AC-3")]
    #[test]
    fn selected_environment_variables_are_removed_from_the_child() {
        let request = ProcessRequest {
            executable: "/usr/bin/printenv".into(),
            arguments: vec!["PATH".into()],
            stdin: vec![],
            limits: limits(1, 64),
            cancel: Cancel::new(),
        };
        let run = run_bounded_process_with_env_removed(request, &[OsStr::new("PATH")])
            .expect("run child after removing PATH");
        assert!(
            matches!(
                &run.outcome,
                ProcessOutcome::Completed {
                    success: false,
                    exit_code: Some(1),
                    ..
                }
            ),
            "{:?}",
            run.outcome
        );
        assert_eq!(run.stdout, Some(Vec::new()));
    }
}
