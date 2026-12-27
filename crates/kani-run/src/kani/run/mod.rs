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

/// Use the same bounded launcher while allowing a linked invocation to own the child permit.
fn launch_selected(
    command: std::process::Command,
    wall_clock: std::time::Duration,
    harnesses: std::num::NonZeroUsize,
    deadline: Option<std::time::Instant>,
    cancel: &filament_exact::Cancel,
    owners: &owners::LaunchOwners,
    memory: std::num::NonZeroU64,
    proof: Option<&filament_process_runner::proof::ProofBudget>,
) -> std::io::Result<(launch::BoundedLaunch, std::num::NonZeroU64)> {
    if let Some(proof) = proof {
        let child = proof
            .child(Some(memory))
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::Interrupted))?;
        let requested = child.memory_bytes();
        let clock = deadline.map_or(wall_clock, |until| {
            wall_clock.min(until.saturating_duration_since(std::time::Instant::now()))
        });
        child
            .launch(
                command,
                clock,
                harnesses,
                launch::ProofLaunchOptions::default(),
                owners,
            )
            .map(|run| {
                let applied = run
                    .memory
                    .proof_ceiling
                    .map_or(requested, memory::ProofMemoryCeiling::effective_bytes);
                (run, applied)
            })
    } else {
        launch::run_bounded_launcher_with_memory_limit(
            command,
            wall_clock,
            harnesses,
            deadline,
            cancel,
            owners,
            Some(memory),
        )
        .map(|run| (run, memory))
    }
}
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
    /// Hard ceiling applied to the entire process group.
    pub memory_ceiling: std::num::NonZeroU64,
    /// Peak memory observation through teardown, with its source when available.
    pub memory: memory::MemoryObservation,
}

/// Run an installed proof control that owns its command and report format. Callers may
/// inspect a report only after this returns a normal exit with confirmed enforcement.
#[implements("FR-028-AC-21")]
pub fn run_installed_control(
    command: std::process::Command,
    wall_clock: std::time::Duration,
    memory_ceiling: Option<std::num::NonZeroU64>,
) -> std::io::Result<InstalledControlOutput> {
    let memory_ceiling = memory_ceiling.map_or(execute::KANI_MEMORY_LIMIT, |ceiling| {
        ceiling.min(execute::KANI_MEMORY_LIMIT)
    });
    let launch = launch::run_bounded_launcher_with_memory_limit(
        command,
        wall_clock,
        std::num::NonZeroUsize::MIN,
        None,
        &filament_exact::Cancel::new(),
        &owners::LaunchOwners::real(),
        Some(memory_ceiling),
    )?;
    match launch.outcome {
        launch::LaunchOutcome::Completed {
            exit_code: Some(exit_code),
            terminating_signal: None,
            streams,
            ..
        } if launch.memory_stop.is_none() => Ok(InstalledControlOutput {
            exit_code,
            streams,
            memory_ceiling,
            memory: launch.memory,
        }),
        outcome => Err(std::io::Error::other(format!(
            "installed Kani control did not finish under the {memory_ceiling}-byte ceiling: {outcome:?}; {:?}; {:?}",
            launch.memory_stop, launch.memory,
        ))),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod installed_scope_tests {
    use super::*;
    use ix_trace_rs::trace;
    use std::{path::Path, process::Command, time::Duration};

    const CHILD: &str = "FILAMENT_KANI_SCOPE_TEST_CHILD";

    #[test]
    #[ignore = "requires a delegated cgroup v2 memory scope; launches no proof"]
    #[trace("FR-028-AC-21")]
    fn installed_control_confirms_the_live_child_and_its_descendant() {
        if let Ok(ceiling) = std::env::var(CHILD) {
            let group = std::fs::read_to_string("/proc/self/cgroup").unwrap();
            let path = group.trim().strip_prefix("0::/").unwrap();
            let scope = Path::new("/sys/fs/cgroup").join(path);
            assert_eq!(
                std::fs::read_to_string(scope.join("memory.max"))
                    .unwrap()
                    .trim(),
                ceiling
            );
            assert_eq!(
                std::fs::read_to_string(scope.join("memory.swap.max"))
                    .unwrap()
                    .trim(),
                "0"
            );
            let descendant = Command::new("cat")
                .arg("/proc/self/cgroup")
                .output()
                .unwrap();
            assert!(descendant.status.success());
            assert_eq!(descendant.stdout, group.as_bytes());
            std::thread::sleep(Duration::from_millis(30));
            println!("confirmed Kani control scope {path}");
            return;
        }

        for requested in [None, std::num::NonZeroU64::new(64_000_000)] {
            let expected = requested.unwrap_or(execute::KANI_MEMORY_LIMIT);
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .env(CHILD, expected.to_string())
                .args(["--ignored", "--exact", "--nocapture"])
                .arg("kani::run::installed_scope_tests::installed_control_confirms_the_live_child_and_its_descendant");
            let output =
                run_installed_control(command, Duration::from_secs(30), requested).unwrap();
            let transcript = output.streams.merged_text();
            assert_eq!(output.exit_code, 0, "{transcript}");
            assert!(
                transcript.contains("confirmed Kani control scope"),
                "{transcript}"
            );
            assert_eq!(output.memory_ceiling, expected);
            assert_eq!(output.memory.source.as_deref(), Some("process_group_rss"));
            assert!(output
                .memory
                .peak_resident_bytes
                .is_some_and(|peak| peak > 0));
            println!("{transcript}ceiling={expected} memory={:?}", output.memory);
        }
    }
}
