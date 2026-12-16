//! Memory observations and process-group memory sampling for bounded child execution.

use std::{
    fmt::Debug,
    io,
    process::{Command, ExitStatus},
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

/// Checks before a bounded Kani launch that the host's process-group RSS sampler is usable.
pub fn require_process_group_memory_support() -> io::Result<()> {
    require_process_group_memory_support_with("/bin/ps")
}

fn require_process_group_memory_support_with(program: &str) -> io::Result<()> {
    let output = Command::new(program)
        .args(["-A", "-o", "pgid=,rss="])
        .output()?;
    require_process_group_memory_output(output.status, &output.stdout)
}

fn require_process_group_memory_output(status: ExitStatus, stdout: &[u8]) -> io::Result<()> {
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host process listing cannot enforce the Kani memory ceiling",
        ));
    }
    let text = std::str::from_utf8(stdout).map_err(|_| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "host process listing returned invalid memory data",
        )
    })?;
    let mut rows = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = line.split_ascii_whitespace();
        let group = fields.next().and_then(|field| field.parse::<u32>().ok());
        let rss = fields.next().and_then(|field| field.parse::<u64>().ok());
        if group.is_none() || rss.is_none() || fields.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "host process listing returned an invalid memory row",
            ));
        }
        rows += 1;
    }
    if rows == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host process listing returned no process memory rows",
        ));
    }
    Ok(())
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
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn memory_enforcement_preflight_rejects_unusable_host_memory_output() {
        assert!(require_process_group_memory_output(ExitStatus::from_raw(0), b"123 456\n").is_ok());
        assert!(matches!(
            require_process_group_memory_output(ExitStatus::from_raw(0), b"unknown row\n"),
            Err(error) if error.kind() == io::ErrorKind::Unsupported
        ));
        assert!(matches!(
            require_process_group_memory_output(ExitStatus::from_raw(0), b""),
            Err(error) if error.kind() == io::ErrorKind::Unsupported
        ));
        assert!(matches!(
            require_process_group_memory_support_with("/missing/ps"),
            Err(error) if error.kind() == io::ErrorKind::NotFound
        ));
    }
}
