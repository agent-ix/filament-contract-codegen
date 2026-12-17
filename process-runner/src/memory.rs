//! Memory observations and process-group memory sampling for bounded child execution.

use std::{
    fmt::Debug,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;
use serde::Serialize;

use crate::scope_gate::{self, ScopeGate};

/// Samples the resident bytes of one owned process group for a caller-selected ceiling.
pub(super) trait ProcessGroupMemorySource: Debug + Send + Sync {
    /// Sum resident memory for every process in the owned cgroup scope.
    fn resident_bytes(&self, launcher: u32, scope: &Path) -> io::Result<u64>;
}

/// Resident-set sampler used when a caller selects a memory ceiling.
#[derive(Debug)]
pub(super) struct SystemProcessGroupMemory;

/// Host operations for the launch-time scope, separated so the public bounded-run path can be
/// exercised deterministically without inducing a real cgroup OOM.
pub(super) trait MemoryScopeControl: Debug + Send + Sync {
    fn require_support(
        &self,
        cancel: &filament_exact::Cancel,
        deadline: Option<Instant>,
    ) -> Result<(), PreflightError>;
    fn wrap(&self, command: Command, memory_limit_bytes: u64) -> io::Result<ScopedCommand>;
    fn confirm(
        &self,
        unit: &str,
        limit: u64,
        launcher: u32,
        cancel: &filament_exact::Cancel,
        deadline: Option<Instant>,
    ) -> Result<MemoryScope, PreflightError>;
    fn settle(
        &self,
        scope: &MemoryScope,
        sample_during_teardown: &mut dyn FnMut(),
    ) -> MemoryScopeSettlement;
    fn cleanup_scope(&self, scope: &MemoryScope) -> io::Result<()>;
    fn cleanup_unconfirmed(&self, unit: &str) -> io::Result<()>;
}

#[derive(Debug)]
pub(super) struct SystemMemoryScopeControl;

pub(super) struct ScopedCommand {
    pub command: Command,
    pub unit: String,
    pub gate: ScopeGate,
}

/// Independent OOM evidence and terminal-scope cleanup status for a signaled launch.
#[derive(Debug)]
pub(super) struct MemoryScopeSettlement {
    /// Whether host evidence establishes memory exhaustion.
    pub memory_exceeded: io::Result<bool>,
    /// Cleanup uncertainty retained alongside the evidence result.
    pub cleanup_error: Option<io::Error>,
}

impl MemoryScopeControl for SystemMemoryScopeControl {
    fn require_support(
        &self,
        cancel: &filament_exact::Cancel,
        deadline: Option<Instant>,
    ) -> Result<(), PreflightError> {
        require_memory_support_before(cancel, deadline)
    }

    fn wrap(&self, command: Command, memory_limit_bytes: u64) -> io::Result<ScopedCommand> {
        memory_limited_command(command, memory_limit_bytes)
    }

    fn confirm(
        &self,
        unit: &str,
        limit: u64,
        launcher: u32,
        cancel: &filament_exact::Cancel,
        deadline: Option<Instant>,
    ) -> Result<MemoryScope, PreflightError> {
        confirm_memory_scope(unit, limit, launcher, cancel, deadline)
    }

    fn settle(
        &self,
        scope: &MemoryScope,
        sample_during_teardown: &mut dyn FnMut(),
    ) -> MemoryScopeSettlement {
        memory_scope_oom_killed(scope, sample_during_teardown)
    }

    fn cleanup_scope(&self, scope: &MemoryScope) -> io::Result<()> {
        kill_memory_scope(scope)
    }

    fn cleanup_unconfirmed(&self, unit: &str) -> io::Result<()> {
        kill_memory_scope_by_unit(unit)
    }
}

/// Checks that systemd can create a cgroup with a hard memory ceiling and whole-unit OOM teardown.
pub fn require_process_group_memory_support() -> io::Result<()> {
    require_memory_support_before(&filament_exact::Cancel::new(), None).map_err(|error| match error
    {
        PreflightError::Host(source) => source,
        PreflightError::Stop(_) | PreflightError::StopWithCleanup { .. } => {
            io::Error::other("unexpected stopped memory preflight")
        }
    })
}

/// Caller stop that interrupted a manager operation before launch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreflightStop {
    /// Caller cancellation, retained verbatim.
    Cancelled(filament_exact::CancelCause),
    /// Caller deadline elapsed.
    TimedOut,
}

/// Checks host scope capability while bounding each manager process by the caller's stop.
pub fn require_memory_support_before(
    cancel: &filament_exact::Cancel,
    deadline: Option<Instant>,
) -> Result<(), PreflightError> {
    let manager = match bounded_status(
        Command::new("systemctl").args(["--user", "show-environment"]),
        Some((cancel, deadline)),
    ) {
        Ok(status) => status,
        Err(PreflightError::Host(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Err(PreflightError::Host(io::Error::new(
                io::ErrorKind::Unsupported,
                "this host has no systemd user scope for hard process-group memory enforcement",
            )));
        }
        Err(error) => return Err(error),
    };
    if !manager.success() {
        return Err(PreflightError::Host(io::Error::new(
            io::ErrorKind::Unsupported,
            "host user service manager is unavailable for process-group memory enforcement",
        )));
    }
    let unit = fresh_memory_unit();
    let mut command = Command::new("systemd-run");
    command.args([
        "--user",
        "--scope",
        "--quiet",
        "--unit",
        &unit,
        "--property=MemoryMax=16G",
        "--property=MemorySwapMax=0",
        "--property=OOMPolicy=kill",
        "--",
        "/bin/true",
    ]);
    let status = match bounded_status(&mut command, Some((cancel, deadline))) {
        Ok(status) => status,
        Err(error) => {
            let cleanup = kill_memory_scope_by_unit(&unit);
            return match (error, cleanup) {
                (PreflightError::Stop(stop), Ok(())) => Err(PreflightError::Stop(stop)),
                (PreflightError::Stop(stop), Err(cleanup)) => {
                    Err(PreflightError::StopWithCleanup { stop, cleanup })
                }
                (
                    PreflightError::StopWithCleanup {
                        stop,
                        cleanup: prior,
                    },
                    Ok(()),
                ) => Err(PreflightError::StopWithCleanup {
                    stop,
                    cleanup: prior,
                }),
                (
                    PreflightError::StopWithCleanup {
                        stop,
                        cleanup: prior,
                    },
                    Err(cleanup),
                ) => Err(PreflightError::StopWithCleanup {
                    stop,
                    cleanup: io::Error::other(format!("{prior}; scope cleanup failed: {cleanup}")),
                }),
                (PreflightError::Host(error), Ok(())) => Err(PreflightError::Host(error)),
                (PreflightError::Host(error), Err(cleanup)) => Err(PreflightError::Host(
                    io::Error::other(format!("{error}; scope cleanup failed: {cleanup}")),
                )),
            };
        }
    };
    if status.success() {
        Ok(())
    } else {
        let cleanup = kill_memory_scope_by_unit(&unit);
        if let Err(cleanup) = cleanup {
            return Err(PreflightError::Host(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "host could not create a memory-limited scope and cleanup was unconfirmed: {cleanup}"
                ),
            )));
        }
        Err(PreflightError::Host(io::Error::new(
            io::ErrorKind::Unsupported,
            "host could not create a hard memory-limited process group with whole-group OOM teardown",
        )))
    }
}

#[derive(Debug)]
pub enum PreflightError {
    Stop(PreflightStop),
    /// The caller stop remains primary when manager or scope cleanup also fails.
    StopWithCleanup {
        stop: PreflightStop,
        cleanup: io::Error,
    },
    Host(io::Error),
}

fn bounded_status(
    command: &mut Command,
    stop: Option<(&filament_exact::Cancel, Option<Instant>)>,
) -> Result<ExitStatus, PreflightError> {
    let fallback_cancel = filament_exact::Cancel::new();
    let fallback_deadline = Instant::now().checked_add(Duration::from_secs(5));
    let effective = stop.unwrap_or((&fallback_cancel, fallback_deadline));
    check_manager_stop(effective)?;
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(PreflightError::Host)?;
    wait_manager(&mut child, Some(effective))
}

fn bounded_output(
    command: &mut Command,
    stop: Option<(&filament_exact::Cancel, Option<Instant>)>,
) -> Result<std::process::Output, PreflightError> {
    let fallback_cancel = filament_exact::Cancel::new();
    let fallback_deadline = Instant::now().checked_add(Duration::from_secs(5));
    let effective = stop.unwrap_or((&fallback_cancel, fallback_deadline));
    check_manager_stop(effective)?;
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(PreflightError::Host)?;
    wait_manager(&mut child, Some(effective))?;
    child.wait_with_output().map_err(PreflightError::Host)
}

pub(super) fn check_manager_stop(
    (cancel, deadline): (&filament_exact::Cancel, Option<Instant>),
) -> Result<(), PreflightError> {
    if let Some(source) = cancel.cause() {
        return Err(PreflightError::Stop(PreflightStop::Cancelled(source)));
    }
    if deadline.is_some_and(|until| Instant::now() >= until) {
        return Err(PreflightError::Stop(PreflightStop::TimedOut));
    }
    Ok(())
}

fn wait_manager(
    child: &mut Child,
    stop: Option<(&filament_exact::Cancel, Option<Instant>)>,
) -> Result<ExitStatus, PreflightError> {
    let fallback_cancel = filament_exact::Cancel::new();
    let fallback_deadline = Instant::now().checked_add(Duration::from_secs(5));
    let (cancel, deadline) = stop.unwrap_or((&fallback_cancel, fallback_deadline));
    if let Some(source) = cancel.cause() {
        return Err(stop_manager_preserving(
            child,
            PreflightStop::Cancelled(source),
        ));
    }
    if deadline.is_some_and(|until| Instant::now() >= until) {
        return Err(stop_manager_preserving(child, PreflightStop::TimedOut));
    }
    loop {
        if let Some(source) = cancel.cause() {
            return Err(stop_manager_preserving(
                child,
                PreflightStop::Cancelled(source),
            ));
        }
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err(stop_manager_preserving(child, PreflightStop::TimedOut));
        }
        if let Some(status) = child.try_wait().map_err(PreflightError::Host)? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn stop_manager_preserving(child: &mut Child, stop: PreflightStop) -> PreflightError {
    settle_preflight_cleanup(stop, stop_manager(child))
}

fn settle_preflight_cleanup(stop: PreflightStop, cleanup: io::Result<()>) -> PreflightError {
    match cleanup {
        Ok(()) => PreflightError::Stop(stop),
        Err(cleanup) => PreflightError::StopWithCleanup { stop, cleanup },
    }
}

/// Validated per-run scope evidence, captured while the unit is live.
#[derive(Clone, Debug)]
pub(super) struct MemoryScope {
    /// systemd unit name.
    pub unit: String,
    /// cgroup-v2 directory containing every process in the unit.
    pub path: PathBuf,
    /// Latest counter observed while the cgroup was available.
    pub(super) observed_oom_kills: Arc<AtomicU64>,
}

impl MemoryScope {
    pub(super) fn observe_oom_kill_count(&self) {
        if let Ok(count) = cgroup_counter(&self.path, "oom_kill") {
            self.observed_oom_kills.fetch_max(count, Ordering::Relaxed);
        }
    }
}

/// Confirm that the launched run has the exact requested controller and whole-unit policy.
fn confirm_memory_scope(
    unit: &str,
    limit: u64,
    launcher: u32,
    cancel: &filament_exact::Cancel,
    deadline: Option<Instant>,
) -> Result<MemoryScope, PreflightError> {
    confirm_memory_scope_with(
        unit,
        limit,
        launcher,
        (cancel, deadline),
        Path::new("/sys/fs/cgroup"),
        || {
            bounded_output(
            Command::new("systemctl").args([
                "--user",
                "show",
                "--property=LoadState,ControlGroup,MemoryMax,MemorySwapMax,OOMPolicy,ActiveState,Result",
                unit,
            ]),
            Some((cancel, deadline)),
        )
        },
    )
}

#[implements("FR-028-AC-21", "FR-045-AC-3")]
pub(super) fn confirm_memory_scope_with(
    unit: &str,
    limit: u64,
    launcher: u32,
    (cancel, confirmation_deadline): (&filament_exact::Cancel, Option<Instant>),
    cgroup_mount: &Path,
    mut query: impl FnMut() -> Result<std::process::Output, PreflightError>,
) -> Result<MemoryScope, PreflightError> {
    loop {
        let output = query()?;
        let properties = String::from_utf8_lossy(&output.stdout);
        let property = |key: &str| {
            properties
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{key}=")))
        };
        if property("LoadState") == Some("not-found") {
            return Err(PreflightError::Host(io::Error::new(
                io::ErrorKind::NotFound,
                "launch memory scope was removed before confirmation",
            )));
        }
        if !output.status.success() {
            return Err(PreflightError::Host(io::Error::other(
                "host could not inspect the launched memory scope",
            )));
        }
        let unit_terminal = matches!(property("ActiveState"), Some("inactive" | "failed"));
        let Some(cgroup) = property("ControlGroup").filter(|value| !value.is_empty()) else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(format!(
                    "launch scope reached terminal state before cgroup confirmation (ActiveState={:?}, Result={:?})",
                    property("ActiveState"),
                    property("Result")
                ))));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        if !Path::new(cgroup).is_absolute()
            || Path::new(cgroup)
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(PreflightError::Host(io::Error::other(format!(
                "host returned an invalid cgroup path for the memory scope: {cgroup:?}"
            ))));
        }
        let Some(memory_max) = property("MemoryMax").and_then(|value| value.parse::<u64>().ok())
        else {
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        let Some(swap_max) = property("MemorySwapMax").and_then(|value| value.parse::<u64>().ok())
        else {
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        let Some(oom_policy) = property("OOMPolicy") else {
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        if memory_max != limit || swap_max != 0 || oom_policy != "kill" {
            return Err(PreflightError::Host(io::Error::other(
                "launched scope does not have the requested memory and OOM policy",
            )));
        }
        let path = cgroup_mount.join(cgroup.trim_start_matches('/'));
        let read = |file: &Path| match fs::read_to_string(file) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(PreflightError::Host(error)),
        };
        let Some(cgroup_max) = read(&path.join("memory.max"))? else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(
                    "launch scope exited before cgroup memory enforcement was confirmed",
                )));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        let Some(cgroup_swap) = read(&path.join("memory.swap.max"))? else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(
                    "launch scope exited before cgroup swap policy was confirmed",
                )));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        if cgroup_max.trim().parse::<u64>().ok() != Some(limit) || cgroup_swap.trim() != "0" {
            return Err(PreflightError::Host(io::Error::other(
                "launched cgroup does not enforce the exact memory and swap ceilings",
            )));
        }
        let Some(oom_group) = read(&path.join("memory.oom.group"))? else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(
                    "launch scope exited before whole-group OOM enforcement was confirmed",
                )));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        if oom_group.trim() != "1" {
            return Err(PreflightError::Host(io::Error::other(
                "launched cgroup does not enable whole-group OOM killing",
            )));
        }
        let Some(members) = read(&path.join("cgroup.procs"))? else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(
                    "launch scope exited before process membership was confirmed",
                )));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        let Some(events) = read(&path.join("cgroup.events"))? else {
            if unit_terminal {
                return Err(PreflightError::Host(io::Error::other(
                    "launch scope exited before recursive containment was confirmed",
                )));
            }
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        };
        if !members
            .lines()
            .any(|line| line.trim().parse() == Ok(launcher))
        {
            return Err(PreflightError::Host(io::Error::other(
                "memory scope waiter is not in the confirmed cgroup",
            )));
        }
        if !events.lines().any(|line| line.trim() == "populated 1") {
            wait_scope_confirmation(cancel, confirmation_deadline)?;
            continue;
        }
        return Ok(MemoryScope {
            unit: unit.to_owned(),
            path,
            observed_oom_kills: Arc::new(AtomicU64::new(0)),
        });
    }
}

pub(super) fn wait_scope_confirmation(
    cancel: &filament_exact::Cancel,
    deadline: Option<Instant>,
) -> Result<(), PreflightError> {
    check_manager_stop((cancel, deadline))?;
    thread::sleep(Duration::from_millis(20));
    check_manager_stop((cancel, deadline))
}

fn cgroup_counter(path: &Path, counter: &str) -> io::Result<u64> {
    let events = fs::read_to_string(path.join("memory.events"))?;
    events
        .lines()
        .find_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            (fields.next() == Some(counter))
                .then(|| fields.next()?.parse().ok())
                .flatten()
        })
        .ok_or_else(|| io::Error::other(format!("cgroup has no {counter} memory event counter")))
}

/// OOM is confirmed only by systemd's terminal OOM result or an observed positive counter.
pub(super) fn memory_scope_oom_killed(
    scope: &MemoryScope,
    mut sample_during_teardown: impl FnMut(),
) -> MemoryScopeSettlement {
    memory_scope_oom_killed_with(
        scope,
        &mut sample_during_teardown,
        |sample| kill_memory_scope_with(scope, sample),
        || terminal_memory_scope_result(&scope.unit),
    )
}

fn memory_scope_oom_killed_with(
    scope: &MemoryScope,
    sample_during_teardown: &mut dyn FnMut(),
    mut teardown: impl FnMut(&mut dyn FnMut()) -> io::Result<()>,
    terminal_result: impl FnOnce() -> io::Result<String>,
) -> MemoryScopeSettlement {
    let cleanup_error = teardown(sample_during_teardown).err();
    // The cgroup may disappear at teardown; only evidence sampled while it existed is retained.
    let current_oom_kills = scope.observed_oom_kills.load(Ordering::Relaxed);
    let result = terminal_result();
    let memory_exceeded = if result.as_ref().is_ok_and(|result| result == "oom-kill")
        || current_oom_kills > 0
    {
        Ok(true)
    } else {
        match result {
            Ok(result) if result == "success" || result == "signal" => {
                Err(io::Error::other(format!(
                    "signal termination lacked authoritative memory exhaustion evidence (Result={result})"
                )))
            }
            Ok(result) => Err(io::Error::other(format!(
                "host returned unsupported terminal memory-scope result {result:?}"
            ))),
            Err(error) => Err(io::Error::other(format!(
                "terminal memory-scope result was unavailable and no OOM counter was observed: {error}"
            ))),
        }
    };
    MemoryScopeSettlement {
        memory_exceeded,
        cleanup_error,
    }
}

fn terminal_memory_scope_result(unit: &str) -> io::Result<String> {
    let output = systemctl_show(unit, "Result")?;
    if !output.status.success() {
        return Err(io::Error::other(
            "host did not retain the terminal memory-scope result",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Kill every unit member and confirm that the cgroup has become empty or been removed.
pub(super) fn kill_memory_scope(scope: &MemoryScope) -> io::Result<()> {
    kill_memory_scope_with(scope, || {})
}

fn kill_memory_scope_with(
    scope: &MemoryScope,
    mut sample_during_teardown: impl FnMut(),
) -> io::Result<()> {
    if !cgroup_empty(&scope.path)? {
        sample_during_teardown();
        let result = bounded_output(
            Command::new("systemctl").args([
                "--user",
                "kill",
                "--kill-who=all",
                "--signal=SIGKILL",
                &scope.unit,
            ]),
            None,
        )
        .map_err(preflight_io)?;
        if !result.status.success() && scope.path.exists() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&result.stderr).trim().to_owned(),
            ));
        }
    }
    let until = Instant::now() + Duration::from_secs(5);
    let mut terminal_error = None;
    loop {
        let empty = cgroup_empty(&scope.path)?;
        if empty {
            sample_during_teardown();
            match confirm_terminal_memory_scope(scope) {
                Ok(()) => return Ok(()),
                Err(error) => terminal_error = Some(error),
            }
        }
        if Instant::now() >= until {
            return Err(terminal_error.unwrap_or_else(|| {
                io::Error::other("memory scope did not become empty after teardown")
            }));
        }
        if !empty {
            sample_during_teardown();
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn cgroup_empty(path: &Path) -> io::Result<bool> {
    match fs::read_to_string(path.join("cgroup.events")) {
        Ok(events) => Ok(events.lines().any(|line| line.trim() == "populated 0")),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.try_exists()? => Ok(true),
        Err(error) => Err(error),
    }
}

pub(super) fn confirm_terminal_memory_scope(scope: &MemoryScope) -> io::Result<()> {
    let output = bounded_output(
        Command::new("systemctl").args([
            "--user",
            "show",
            "--property=LoadState,ActiveState",
            &scope.unit,
        ]),
        None,
    )
    .map_err(preflight_io)?;
    let properties = String::from_utf8_lossy(&output.stdout);
    let property = |key: &str| {
        properties
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
    };
    if property("LoadState") == Some("not-found") && !scope.path.try_exists()? {
        return Ok(());
    }
    if !output.status.success() || !matches!(property("ActiveState"), Some("inactive" | "failed")) {
        return Err(io::Error::other(
            "host did not confirm terminal memory-scope state",
        ));
    }
    Ok(())
}

/// Tear down a scope whose controller evidence was unavailable.
pub(super) fn kill_memory_scope_by_unit(unit: &str) -> io::Result<()> {
    let output = bounded_output(
        Command::new("systemctl").args([
            "--user",
            "show",
            "--property=LoadState,ControlGroup,ActiveState,Result",
            unit,
        ]),
        None,
    )
    .map_err(preflight_io)?;
    let properties = String::from_utf8_lossy(&output.stdout);
    let property = |key: &str| {
        properties
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
    };
    if property("LoadState") == Some("not-found") {
        return Ok(());
    }
    if !output.status.success() {
        return Err(io::Error::other(
            "could not locate unconfirmed memory scope for teardown",
        ));
    }
    let cgroup = property("ControlGroup").unwrap_or_default();
    if cgroup.is_empty()
        && matches!(property("ActiveState"), Some("inactive" | "failed"))
        && matches!(property("Result"), Some("success" | "oom-kill"))
    {
        return Ok(());
    }
    if cgroup.is_empty() {
        return Err(io::Error::other(
            "unconfirmed memory scope has no cgroup path",
        ));
    }
    let path = Path::new("/sys/fs/cgroup").join(cgroup.trim_start_matches('/'));
    let deadline = Instant::now().checked_add(Duration::from_secs(5));
    if !cgroup_empty(&path)? {
        let cleanup_cancel = filament_exact::Cancel::new();
        let killed = bounded_output(
            Command::new("systemctl").args([
                "--user",
                "kill",
                "--kill-who=all",
                "--signal=SIGKILL",
                unit,
            ]),
            Some((&cleanup_cancel, deadline)),
        )
        .map_err(preflight_io)?;
        if !killed.status.success() && path.exists() {
            return Err(io::Error::other("could not kill unconfirmed memory scope"));
        }
    }
    loop {
        if cgroup_empty(&path)? {
            let scope = MemoryScope {
                unit: unit.to_owned(),
                path: path.clone(),
                observed_oom_kills: Arc::new(AtomicU64::new(0)),
            };
            if confirm_terminal_memory_scope(&scope).is_ok() {
                return Ok(());
            }
        }
        if deadline.is_some_and(|until| Instant::now() >= until) {
            return Err(io::Error::other(
                "unconfirmed memory scope did not become empty",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn preflight_io(error: PreflightError) -> io::Error {
    match error {
        PreflightError::Host(error) => error,
        PreflightError::Stop(_) | PreflightError::StopWithCleanup { .. } => {
            io::Error::other("unexpected stop while cleaning up memory scope")
        }
    }
}

fn stop_manager(child: &mut Child) -> io::Result<()> {
    match child.kill() {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
        Err(error) => return Err(error),
    }
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(io::Error::other(
                "manager process did not stop within the cleanup bound",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

static MEMORY_UNIT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub(super) fn fresh_memory_unit() -> String {
    format!(
        "cgk-{}-{}.scope",
        std::process::id(),
        MEMORY_UNIT_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

/// Wrap a command in a host scope whose memory limit is active before its first instruction.
pub(super) fn memory_limited_command(
    command: Command,
    memory_limit_bytes: u64,
) -> io::Result<ScopedCommand> {
    let unit = fresh_memory_unit();
    let wrapper = scope_command(&unit, memory_limit_bytes);
    let (command, gate) = scope_gate::prepare(Some(wrapper), &command)?;
    Ok(ScopedCommand {
        command,
        unit,
        gate,
    })
}

pub(super) fn scope_command(unit: &str, memory_limit_bytes: u64) -> Command {
    let mut scoped = Command::new("systemd-run");
    scoped.args([
        "--user",
        "--scope",
        "--quiet",
        "--unit",
        unit,
        &format!("--property=MemoryMax={memory_limit_bytes}"),
        "--property=MemorySwapMax=0",
        "--property=OOMPolicy=kill",
        "--",
    ]);
    scoped
}

fn systemctl_show(unit: &str, property: &str) -> io::Result<std::process::Output> {
    bounded_output(
        Command::new("systemctl").args([
            "--user",
            "show",
            &format!("--property={property}"),
            "--value",
            unit,
        ]),
        None,
    )
    .map_err(preflight_io)
}

impl ProcessGroupMemorySource for SystemProcessGroupMemory {
    #[implements("FR-045-AC-3")]
    fn resident_bytes(&self, _launcher: u32, scope: &Path) -> io::Result<u64> {
        let stat = fs::read_to_string(scope.join("memory.stat"))?;
        let value = |key: &str| -> io::Result<u64> {
            stat.lines()
                .find_map(|line| {
                    let mut fields = line.split_ascii_whitespace();
                    (fields.next() == Some(key))
                        .then(|| fields.next()?.parse().ok())
                        .flatten()
                })
                .ok_or_else(|| io::Error::other(format!("memory.stat has no {key} counter")))
        };
        // Anonymous and mapped-file pages are resident; this excludes unmapped page cache.
        value("anon")?
            .checked_add(value("file_mapped")?)
            .ok_or_else(|| io::Error::other("cgroup resident-memory sum overflowed"))
    }
}

/// The unit a [`PeakMemorySource`] reports in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryUnit {
    /// Bytes, as `ru_maxrss` is on macOS.
    Bytes,
    /// Kibibytes, as `ru_maxrss` is on Linux.
    Kibibytes,
}

/// One peak figure in the unit its source reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeakReading {
    /// The figure, in `unit`.
    pub value: u64,
    /// The unit of `value`.
    pub unit: MemoryUnit,
}

impl PeakReading {
    /// The figure in bytes, or none when it does not fit a `u64`.
    fn bytes(self) -> Option<u64> {
        match self.unit {
            MemoryUnit::Bytes => Some(self.value),
            MemoryUnit::Kibibytes => self.value.checked_mul(1024),
        }
    }
}

/// A named source of the peak resident memory of a finished run.
pub trait PeakMemorySource: Debug + Send + Sync {
    /// The name the evidence records beside the peak.
    fn name(&self) -> &str;

    /// The largest resident set of any one process in the run whose launcher had process id
    /// `launcher`, or none when the environment provides none.
    fn peak(&self, launcher: u32) -> Option<PeakReading>;
}

/// The source of an environment that provides no peak: runs record none.
#[derive(Debug)]
pub(super) struct NoPeakMemory;

impl PeakMemorySource for NoPeakMemory {
    fn name(&self) -> &str {
        "none"
    }

    fn peak(&self, _launcher: u32) -> Option<PeakReading> {
        None
    }
}

/// The peak memory recorded by one launch, with the name of the source that provided it.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryObservation {
    /// The name of the source that provided the peak. Absent when none provided one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Largest resident set of any one process of the run, in bytes. Absent when the environment
    /// provided none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_resident_bytes: Option<u64>,
    /// Host cleanup uncertainty retained alongside a caller cancellation or deadline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enforcement_error: Option<String>,
}

impl MemoryObservation {
    /// The observation of `source` for the run led by `launcher`, normalised to bytes.
    pub(super) fn observe(source: &dyn PeakMemorySource, launcher: u32) -> Self {
        match source.peak(launcher).and_then(PeakReading::bytes) {
            Some(bytes) => Self {
                source: Some(source.name().to_owned()),
                peak_resident_bytes: Some(bytes),
                enforcement_error: None,
            },
            None => Self::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use ix_trace_rs::trace;
    #[cfg(target_os = "linux")]
    use std::os::unix::process::ExitStatusExt;

    #[trace("FR-028-AC-21", "TC-039")]
    #[test]
    fn launch_scope_carries_exact_limit_and_group_oom_policy() {
        let unit = fresh_memory_unit();
        let command = scope_command(&unit, 67_108_864);
        let args: Vec<String> = command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        assert!(unit.ends_with(".scope"));
        assert!(args
            .iter()
            .any(|arg| arg == "--property=MemoryMax=67108864"));
        assert!(args.iter().any(|arg| arg == "--property=MemorySwapMax=0"));
        assert!(args.iter().any(|arg| arg == "--property=OOMPolicy=kill"));
    }

    #[cfg(target_os = "linux")]
    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_refuses_wrong_limit_or_missing_membership_before_target_exec() {
        let root = std::env::temp_dir().join(fresh_memory_unit());
        fs::create_dir(&root).unwrap();
        let marker = root.join("target-ran");
        let limit = 64 * 1024 * 1024;
        for (manager_limit, controller_limit, member_is_waiter, expected) in [
            (limit + 4096, limit, true, "requested memory and OOM policy"),
            (limit, limit + 4096, true, "exact memory and swap ceilings"),
            (limit, limit, false, "waiter is not in the confirmed cgroup"),
        ] {
            let mut target = Command::new("/usr/bin/touch");
            target.arg(&marker);
            let (mut command, gate) = scope_gate::prepare(None, &target).unwrap();
            let mut child = command.spawn().unwrap();
            fs::write(root.join("memory.max"), controller_limit.to_string()).unwrap();
            fs::write(root.join("memory.swap.max"), "0\n").unwrap();
            fs::write(root.join("memory.oom.group"), "1\n").unwrap();
            fs::write(root.join("cgroup.events"), "populated 1\n").unwrap();
            let member = if member_is_waiter {
                child.id()
            } else {
                child.id() + 1
            };
            fs::write(root.join("cgroup.procs"), member.to_string()).unwrap();

            let cancel = filament_exact::Cancel::new();
            let deadline = Some(Instant::now() + Duration::from_secs(5));
            let result = gate.authorize(&cancel, deadline, || {
                confirm_memory_scope_with(
                    "wrong.scope", limit, child.id(), (&cancel, deadline), &root, || {
                        Ok(std::process::Output {
                            status: ExitStatus::from_raw(0),
                            stdout: format!(
                                "LoadState=loaded\nActiveState=active\nControlGroup=/\nMemoryMax={manager_limit}\nMemorySwapMax=0\nOOMPolicy=kill\n"
                            ).into_bytes(),
                            stderr: Vec::new(),
                        })
                    },
                )
            });
            assert!(matches!(
                result, Err(PreflightError::Host(error)) if error.to_string().contains(expected)
            ));
            assert!(!child.wait().unwrap().success());
            assert!(
                !marker.exists(),
                "target executed despite refused scope: {expected}"
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[trace("FR-028-AC-21", "FR-045-AC-3", "TC-039", "TC-059")]
    #[test]
    fn scope_gate_refuses_a_removed_unit_on_the_first_manager_read() {
        for status in [ExitStatus::from_raw(0), ExitStatus::from_raw(1 << 8)] {
            let cancel = filament_exact::Cancel::new();
            let deadline = Some(Instant::now() + Duration::from_secs(5));
            let mut reads = 0;
            let result = confirm_memory_scope_with(
                "removed.scope",
                64 * 1024 * 1024,
                std::process::id(),
                (&cancel, deadline),
                Path::new("/sys/fs/cgroup"),
                || {
                    reads += 1;
                    assert_eq!(reads, 1, "a removed unit should never be polled again");
                    Ok(std::process::Output {
                        status,
                        stdout: b"LoadState=not-found\nActiveState=inactive\nControlGroup=\n"
                            .to_vec(),
                        stderr: Vec::new(),
                    })
                },
            );
            assert!(matches!(
                result,
                Err(PreflightError::Host(error)) if error.kind() == io::ErrorKind::NotFound
            ));
            assert_eq!(reads, 1);
        }
    }

    #[test]
    fn terminal_oom_result_is_authoritative_without_a_counter_read() {
        let scope = MemoryScope {
            unit: "fresh.scope".to_owned(),
            path: PathBuf::new(),
            observed_oom_kills: Arc::new(AtomicU64::new(0)),
        };
        let settlement = memory_scope_oom_killed_with(
            &scope,
            &mut || {},
            |_| Ok(()),
            || Ok("oom-kill".to_owned()),
        );
        assert!(settlement.memory_exceeded.unwrap());
        assert!(settlement.cleanup_error.is_none());
    }

    #[test]
    fn observed_oom_counter_confirms_signal_when_result_is_unavailable() {
        let scope = MemoryScope {
            unit: "fresh.scope".to_owned(),
            path: PathBuf::new(),
            observed_oom_kills: Arc::new(AtomicU64::new(1)),
        };
        let settlement = memory_scope_oom_killed_with(
            &scope,
            &mut || {},
            |_| Err(io::Error::other("scope teardown unavailable")),
            || Err(io::Error::other("systemd Result unavailable")),
        );
        assert!(settlement.memory_exceeded.unwrap());
        assert!(settlement
            .cleanup_error
            .unwrap()
            .to_string()
            .contains("scope teardown unavailable"));
    }

    #[test]
    fn signal_without_oom_evidence_or_result_is_refused() {
        let scope = MemoryScope {
            unit: "fresh.scope".to_owned(),
            path: PathBuf::new(),
            observed_oom_kills: Arc::new(AtomicU64::new(0)),
        };
        let settlement = memory_scope_oom_killed_with(
            &scope,
            &mut || {},
            |_| Ok(()),
            || Err(io::Error::other("systemd Result unavailable")),
        );
        let error = settlement.memory_exceeded.unwrap_err();
        assert!(error.to_string().contains("systemd Result unavailable"));
        assert!(settlement.cleanup_error.is_none());
    }

    #[test]
    fn manager_preflight_preserves_cancellation_while_command_is_running() {
        let cancel = Arc::new(filament_exact::Cancel::new());
        let requested = Arc::clone(&cancel);
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            requested.cancel(filament_exact::CancelCause::Requested);
        });
        let mut manager = Command::new("sleep");
        manager.arg("10");
        let result = bounded_status(
            &mut manager,
            Some((&cancel, Instant::now().checked_add(Duration::from_secs(2)))),
        );
        canceller.join().unwrap();
        assert!(matches!(
            result,
            Err(PreflightError::Stop(PreflightStop::Cancelled(
                filament_exact::CancelCause::Requested
            )))
        ));
    }

    #[test]
    fn preflight_settlement_retains_requested_and_deadline_when_cleanup_fails() {
        for stop in [
            PreflightStop::Cancelled(filament_exact::CancelCause::Requested),
            PreflightStop::TimedOut,
        ] {
            let error = settle_preflight_cleanup(
                stop.clone(),
                Err(io::Error::other("scope terminal state unavailable")),
            );
            assert!(matches!(
                error,
                PreflightError::StopWithCleanup {
                    stop: retained,
                    cleanup,
                } if retained == stop && cleanup.to_string().contains("scope terminal state unavailable")
            ));
        }
    }
}
