//! Memory observations and process-group memory sampling for bounded child execution.

use std::{
    fmt::Debug,
    io,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

use ix_trace_rs::implements;
use serde::Serialize;

/// Samples the resident bytes of one owned process group for a caller-selected ceiling.
pub(super) trait ProcessGroupMemorySource: Debug + Send + Sync {
    /// Sum the resident set of all processes in `process_group`.
    fn resident_bytes(&self, process_group: u32) -> io::Result<u64>;
}

/// Resident-set sampler used when a caller selects a memory ceiling.
#[derive(Debug)]
pub(super) struct SystemProcessGroupMemory;

/// Checks that systemd can create a cgroup with a hard memory ceiling and whole-unit OOM teardown.
pub fn require_process_group_memory_support() -> io::Result<()> {
    let manager = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()?;
    if !manager.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host user service manager is unavailable for process-group memory enforcement",
        ));
    }
    let unit = fresh_memory_unit();
    let status = Command::new("systemd-run")
        .args([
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
        ])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host could not create a hard memory-limited process group with whole-group OOM teardown",
        ))
    }
}

static MEMORY_UNIT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

fn fresh_memory_unit() -> String {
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
) -> io::Result<(Command, String)> {
    let unit = fresh_memory_unit();
    let mut scoped = Command::new("systemd-run");
    scoped.args([
        "--user",
        "--scope",
        "--quiet",
        "--unit",
        &unit,
        &format!("--property=MemoryMax={memory_limit_bytes}"),
        "--property=MemorySwapMax=0",
        "--property=OOMPolicy=kill",
        "--",
    ]);
    scoped.arg(command.get_program());
    scoped.args(command.get_args());
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => {
                scoped.env(key, value);
            }
            None => {
                scoped.env_remove(key);
            }
        }
    }
    if let Some(directory) = command.get_current_dir() {
        scoped.current_dir(directory);
    }
    Ok((scoped, unit))
}

/// Whether a completed systemd unit stopped because its memory limit OOM-killed the group.
pub(super) fn memory_scope_oom_killed(unit: &str) -> io::Result<bool> {
    if memory_scope_load_state(unit)? == "not-found" {
        return Ok(false);
    }
    let output = systemctl_show(unit, "Result")?;
    if !output.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host did not retain the memory-limited process-group result",
        ));
    }
    Ok(output.stdout.trim_ascii() == b"oom-kill")
}

/// Kill every process remaining in the owned systemd scope, including descendants that changed
/// process group or session.
pub(super) fn kill_memory_scope(unit: &str) -> io::Result<()> {
    if memory_scope_load_state(unit)? == "not-found" {
        return Ok(());
    }
    let result = Command::new("systemctl")
        .args([
            "--user",
            "kill",
            "--kill-whom=all",
            "--signal=SIGKILL",
            unit,
        ])
        .output()?;
    if result.status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            String::from_utf8_lossy(&result.stderr).trim().to_owned(),
        ))
    }
}

fn memory_scope_load_state(unit: &str) -> io::Result<String> {
    let output = systemctl_show(unit, "LoadState")?;
    if !output.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host could not inspect the memory-limited process group",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn systemctl_show(unit: &str, property: &str) -> io::Result<std::process::Output> {
    Command::new("systemctl")
        .args([
            "--user",
            "show",
            &format!("--property={property}"),
            "--value",
            unit,
        ])
        .output()
}

impl ProcessGroupMemorySource for SystemProcessGroupMemory {
    #[implements("FR-045-AC-3")]
    fn resident_bytes(&self, process_group: u32) -> io::Result<u64> {
        let output = Command::new("/bin/ps")
            .args(["-A", "-o", "pgid=,rss="])
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("ps could not inspect process memory"));
        }
        let text = std::str::from_utf8(&output.stdout)
            .map_err(|_| io::Error::other("ps returned non-UTF-8 process memory data"))?;
        text.lines().try_fold(0_u64, |total, line| {
            let mut fields = line.split_ascii_whitespace();
            let Some(group) = fields.next() else {
                return Ok(total);
            };
            let Some(rss_kib) = fields.next() else {
                return Ok(total);
            };
            let group = group
                .parse::<u32>()
                .map_err(|_| io::Error::other("ps returned an invalid process-group id"))?;
            if group != process_group {
                return Ok(total);
            }
            let rss_kib = rss_kib
                .parse::<u64>()
                .map_err(|_| io::Error::other("ps returned an invalid resident-set size"))?;
            let rss_bytes = rss_kib
                .checked_mul(1024)
                .ok_or_else(|| io::Error::other("resident-set size overflowed bytes"))?;
            total
                .checked_add(rss_bytes)
                .ok_or_else(|| io::Error::other("process-group resident-set sum overflowed"))
        })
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
}

impl MemoryObservation {
    /// The observation of `source` for the run led by `launcher`, normalised to bytes.
    pub(super) fn observe(source: &dyn PeakMemorySource, launcher: u32) -> Self {
        match source.peak(launcher).and_then(PeakReading::bytes) {
            Some(bytes) => Self {
                source: Some(source.name().to_owned()),
                peak_resident_bytes: Some(bytes),
            },
            None => Self::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_scope_carries_exact_limit_and_group_oom_policy() {
        let (command, unit) = memory_limited_command(Command::new("true"), 67_108_864).unwrap();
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
}
