use ix_trace_rs::implements;

// One execution: the request, refusal and evidence types and `execute_kani_obligation`.
/// Borrowed original launch observations for optional durable evidence capture.
pub mod capture;
pub mod execute;
// The harness of any kind this crate can run.
pub mod harness;
// Kani-specific interfaces over the shared bounded process runner.
pub use filament_process_runner::process;
pub use filament_process_runner::{launch, memory, owners};
// The unique report path, stale removal and bounded read.
pub mod report_file;
// Private staging and paired Kani/native execution for routed scalar obligations.
pub mod scalar;
// The backend and its location.
pub mod tool;

/// Private proof packages that depend on a snapshot of a user's Rust library.
pub mod user_source;

// The tool versions the launcher reports.
pub mod versions;

// Method-qualified state search shares the existing subsystem boundary.
pub mod constrained;

/// Result of an installed control that exited normally with confirmed group teardown.
pub struct InstalledControlOutput {
    /// The process exit code, including ordinary verification failure.
    pub exit_code: i32,
    /// Complete process output.
    pub streams: launch::CapturedStreams,
}

/// Run an installed proof control that owns its command and report format. Callers may
/// inspect a report only after this returns a normal exit with confirmed enforcement.
#[implements("FR-028-AC-21")]
pub fn run_installed_control(
    command: std::process::Command,
    wall_clock: std::time::Duration,
    memory_ceiling: Option<std::num::NonZeroU64>,
) -> std::io::Result<InstalledControlOutput> {
    let launch = launch::run_bounded_launcher_with_memory_limit(
        command,
        wall_clock,
        std::num::NonZeroUsize::MIN,
        None,
        &filament_exact::Cancel::new(),
        &owners::LaunchOwners::real(),
        Some(
            memory_ceiling.map_or(execute::KANI_MEMORY_LIMIT, |ceiling| {
                ceiling.min(execute::KANI_MEMORY_LIMIT)
            }),
        ),
    )?;
    match launch.outcome {
        launch::LaunchOutcome::Completed {
            exit_code: Some(exit_code),
            terminating_signal: None,
            streams,
            ..
        } if launch.memory_stop.is_none() => Ok(InstalledControlOutput { exit_code, streams }),
        outcome => Err(std::io::Error::other(format!(
            "installed Kani control did not finish within the enforced scope: {outcome:?}; {:?}",
            launch.memory_stop,
        ))),
    }
}
