//! Process-group creation and bounded process-tree cleanup shared by callers.

use std::{
    io,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use ix_trace_rs::implements;
pub use process_wrap::std::ChildWrapper;
use process_wrap::std::CommandWrap;

/// The maximum time a caller may spend confirming that a stopped process tree has exited.
pub const CLEANUP_LIMIT: Duration = Duration::from_secs(1);

/// Spawn a command as the leader of an owned process group or job object.
#[implements("FR-045-AC-3", "FR-013-AC-1")]
pub fn spawn_process_group(command: Command) -> io::Result<Box<dyn ChildWrapper>> {
    let mut command = CommandWrap::from(command);
    #[cfg(unix)]
    command.wrap(process_wrap::std::ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(process_wrap::std::JobObject);
    command.spawn()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use ix_trace_rs::trace;

    use super::*;

    #[cfg(unix)]
    #[trace("FR-045-AC-3", "FR-013-AC-5")]
    #[test]
    fn cleanup_terminates_and_reaps_the_owned_process_group() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & wait"]);
        let mut child = spawn_process_group(command).expect("spawn owned process group");
        let mut tree = ProcessTree::new(child.as_ref());

        assert!(tree.terminate_tree(child.as_mut()));
        assert!(child.try_wait().expect("read child exit state").is_some());
        #[cfg(target_os = "linux")]
        assert_eq!(
            process_group_is_stopped(child.id()),
            Some(true),
            "all descendants in the owned process group must have exited"
        );
    }

    #[cfg(target_os = "linux")]
    #[trace("FR-013-AC-5", "TC-026")]
    #[test]
    fn process_table_scan_skips_only_disappeared_entries() {
        assert!(proc_entry_vanished(&io::Error::from(
            io::ErrorKind::NotFound
        )));
        assert!(proc_entry_vanished(&io::Error::from_raw_os_error(
            nix::errno::Errno::ESRCH as i32
        )));
        assert!(!proc_entry_vanished(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
    }
}

/// Tracks and terminates the process tree associated with one wrapped child.
#[derive(Debug)]
pub struct ProcessTree {
    #[cfg(unix)]
    group_id: Option<u32>,
}

impl ProcessTree {
    /// Capture the child identity needed to confirm cleanup on this platform.
    #[must_use]
    pub fn new(child: &dyn ChildWrapper) -> Self {
        Self {
            #[cfg(unix)]
            group_id: Some(child.id()),
        }
    }

    /// Kill the owned process tree and confirm its leader exited within `limit`.
    #[implements("FR-045-AC-3", "FR-013-AC-5")]
    pub fn terminate_tree(&mut self, child: &mut dyn ChildWrapper) -> bool {
        let Some(until) = Instant::now().checked_add(CLEANUP_LIMIT) else {
            return false;
        };
        #[cfg(unix)]
        if self.group_id.is_none() {
            let _ = child.try_wait();
            return false;
        }
        loop {
            let status = match child.try_wait() {
                Ok(status) => status,
                Err(_) => return false,
            };
            match child.start_kill() {
                Ok(()) => {}
                Err(error) if process_group_is_gone(&error) => return status.is_some(),
                Err(_) => return false,
            }
            #[cfg(target_os = "linux")]
            if status.is_some()
                && self
                    .group_id
                    .and_then(process_group_is_stopped)
                    .unwrap_or(false)
            {
                return true;
            }
            #[cfg(not(target_os = "linux"))]
            if status.is_some() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(target_os = "linux")]
#[implements("FR-013-AC-5")]
fn process_group_is_stopped(group_id: u32) -> Option<bool> {
    for entry in std::fs::read_dir("/proc").ok()? {
        let entry = entry.ok()?;
        if entry.file_name().to_str()?.parse::<u32>().is_err() {
            continue;
        }
        let stat = match std::fs::read_to_string(entry.path().join("stat")) {
            Ok(stat) => stat,
            Err(error) if proc_entry_vanished(&error) => continue,
            Err(_) => return None,
        };
        let close = stat.rfind(')')?;
        let fields = stat
            .get(close + 1..)?
            .split_ascii_whitespace()
            .collect::<Vec<_>>();
        let state = fields.first()?.chars().next()?;
        let process_group = fields.get(2)?.parse::<u32>().ok()?;
        if process_group == group_id && !matches!(state, 'Z' | 'X') {
            return Some(false);
        }
    }
    Some(true)
}

#[cfg(target_os = "linux")]
#[implements("FR-013-AC-5")]
fn proc_entry_vanished(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || error.raw_os_error() == Some(nix::errno::Errno::ESRCH as i32)
}

#[implements("FR-013-AC-5")]
fn process_group_is_gone(error: &io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(nix::errno::Errno::ESRCH as i32)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}
