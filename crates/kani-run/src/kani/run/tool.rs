//! The Kani backend this crate runs and where it is located (FR-017).

use std::{
    env,
    ffi::OsString,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    capture::{KaniLaunchCapture, KaniLaunchObserver},
    memory::PeakMemorySource,
    owners::LaunchOwners,
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use ix_trace_rs::implements;
use serde::Serialize;

/// A backend component this module locates or reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniTool {
    /// The `cargo-kani` launcher.
    Launcher,
    /// The generated crate's `src/lib.rs`, checked for the harness's generated source.
    Library,
}

/// Why the installed backend could not be located or started.
#[derive(Debug)]
pub enum KaniToolError {
    /// The component is absent at the path it was looked for.
    Missing {
        /// Component.
        tool: KaniTool,
        /// Path looked at.
        path: PathBuf,
    },
    /// The component exists but could not be read or started.
    Io {
        /// Component.
        tool: KaniTool,
        /// Path read or started.
        path: PathBuf,
        /// Underlying error.
        error: io::Error,
    },
}

impl fmt::Display for KaniToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { tool, path } => {
                write!(formatter, "{tool:?} is absent at {}", path.display())
            }
            Self::Io { tool, path, error } => {
                write!(formatter, "{tool:?} at {}: {error}", path.display())
            }
        }
    }
}

impl std::error::Error for KaniToolError {}

/// The Kani launcher and immutable dependencies of its bounded execution.
#[derive(Clone, Debug)]
pub struct KaniInstallation {
    /// The `cargo-kani` executable that is invoked directly.
    pub launcher: PathBuf,
    owners: Arc<LaunchOwners>,
    scalar_native_launcher: PathBuf,
    observer: Option<Arc<dyn KaniLaunchObserver>>,
    deadline: Option<std::time::Instant>,
    #[cfg(test)]
    memory_enforcement_failure: Option<String>,
    #[cfg(test)]
    forced_memory_stop: Option<u64>,
    #[cfg(test)]
    forced_memory_observation_failure: Option<String>,
    #[cfg(test)]
    memory_enforcement_interruption:
        Option<(filament_process_runner::memory::PreflightStop, String)>,
}

impl PartialEq for KaniInstallation {
    #[implements("FR-017-AC-69")]
    fn eq(&self, other: &Self) -> bool {
        self.launcher == other.launcher
            && self.scalar_native_launcher == other.scalar_native_launcher
            && self.deadline == other.deadline
            && Arc::ptr_eq(&self.owners, &other.owners)
            && match (&self.observer, &other.observer) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                _ => false,
            }
    }
}

impl Eq for KaniInstallation {}

impl KaniInstallation {
    /// Construct an installation with the real bounded launch dependencies.
    pub fn new(launcher: impl Into<PathBuf>) -> Self {
        Self::with_owners(launcher.into(), LaunchOwners::real())
    }

    /// Return this installation with a different executable entry point.
    #[must_use]
    #[implements("FR-017-AC-69")]
    pub(super) fn with_launcher(&self, launcher: impl Into<PathBuf>) -> Self {
        let mut installation = self.clone();
        installation.launcher = launcher.into();
        installation
    }

    /// Construct with immutable owner dependencies; the public execution path stays identical.
    #[implements("FR-017-AC-69")]
    pub(super) fn with_owners(launcher: PathBuf, owners: Arc<LaunchOwners>) -> Self {
        Self {
            launcher,
            owners,
            scalar_native_launcher: PathBuf::from("cargo"),
            observer: None,
            deadline: None,
            #[cfg(test)]
            memory_enforcement_failure: None,
            #[cfg(test)]
            forced_memory_stop: None,
            #[cfg(test)]
            forced_memory_observation_failure: None,
            #[cfg(test)]
            memory_enforcement_interruption: None,
        }
    }

    /// This installation, reporting the peak memory of each run through `source` (FR-028-AC-21).
    /// An installation without a source records no peak.
    #[must_use]
    pub fn with_peak_memory_source(mut self, source: Arc<dyn PeakMemorySource>) -> Self {
        self.owners = self.owners.with_peak(source);
        self
    }

    /// Observe each actual proof or witness launch's original bounded data before classification.
    /// A persistence error refuses the launch; the observer never supplies or changes a verdict.
    #[must_use]
    #[implements("FR-017-AC-69")]
    pub fn with_launch_observer(mut self, observer: Arc<dyn KaniLaunchObserver>) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Set a caller deadline shared by the proof and witness phases of each run.
    #[must_use]
    pub fn with_deadline(mut self, deadline: std::time::Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    pub(super) fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline
    }

    #[cfg(target_os = "linux")]
    pub(super) fn has_launch_observer(&self) -> bool {
        self.observer.is_some()
    }

    #[implements("FR-017-AC-69")]
    pub(super) fn observe(&self, capture: KaniLaunchCapture<'_>) -> io::Result<()> {
        match &self.observer {
            Some(observer) => observer.observe(capture),
            None => Ok(()),
        }
    }

    // The native program is an immutable dependency, separate from the proof launcher.
    pub(super) fn scalar_native_launcher(&self) -> &Path {
        &self.scalar_native_launcher
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_scalar_native_launcher(mut self, launcher: PathBuf) -> Self {
        self.scalar_native_launcher = launcher;
        self
    }

    /// The construction-time dependencies shared by every run of this installation.
    pub(super) fn owners(&self) -> &LaunchOwners {
        &self.owners
    }

    /// Verify before probing versions that this host can enforce a launch-time memory cap and
    /// terminate the whole process group through its host scope.
    pub(in crate::kani::run) fn require_memory_enforcement(
        &self,
        cancel: &filament_exact::Cancel,
        deadline: Option<std::time::Instant>,
    ) -> Result<(), MemoryEnforcementError> {
        #[cfg(test)]
        if let Some(detail) = &self.memory_enforcement_failure {
            return Err(MemoryEnforcementError::Host(detail.clone()));
        }
        #[cfg(test)]
        if let Some((stop, cleanup_error)) = &self.memory_enforcement_interruption {
            return Err(MemoryEnforcementError::Interrupted {
                stop: stop.clone(),
                cleanup_error: Some(cleanup_error.clone()),
            });
        }
        match filament_process_runner::memory::require_memory_support_before(cancel, deadline) {
            Ok(()) => Ok(()),
            Err(filament_process_runner::memory::PreflightError::Stop(stop)) => {
                Err(MemoryEnforcementError::Interrupted {
                    stop,
                    cleanup_error: None,
                })
            }
            Err(filament_process_runner::memory::PreflightError::StopWithCleanup {
                stop,
                cleanup,
            }) => Err(MemoryEnforcementError::Interrupted {
                stop,
                cleanup_error: Some(cleanup.to_string()),
            }),
            Err(filament_process_runner::memory::PreflightError::Host(error)) => {
                Err(MemoryEnforcementError::Host(error.to_string()))
            }
        }
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn with_memory_enforcement_failure_for_test(
        mut self,
        detail: impl Into<String>,
    ) -> Self {
        self.memory_enforcement_failure = Some(detail.into());
        self
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn with_memory_stop_for_test(mut self, sampled_bytes: u64) -> Self {
        self.forced_memory_stop = Some(sampled_bytes);
        self
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn forced_memory_stop_for_test(&self) -> Option<u64> {
        self.forced_memory_stop
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn with_memory_observation_failure_for_test(
        mut self,
        detail: impl Into<String>,
    ) -> Self {
        self.forced_memory_observation_failure = Some(detail.into());
        self
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn with_memory_preflight_interruption_for_test(
        mut self,
        stop: filament_process_runner::memory::PreflightStop,
        cleanup_error: impl Into<String>,
    ) -> Self {
        self.memory_enforcement_interruption = Some((stop, cleanup_error.into()));
        self
    }

    #[cfg(test)]
    pub(in crate::kani::run) fn forced_memory_observation_failure_for_test(&self) -> Option<&str> {
        self.forced_memory_observation_failure.as_deref()
    }

    /// Inspects the launcher's current file kind and Unix execute bits before dispatch.
    /// This snapshot does not pin the file or eliminate replacement/permission races at exec.
    pub(super) fn require_executable(&self) -> Result<(), KaniToolError> {
        let fault = |error| KaniToolError::Io {
            tool: KaniTool::Launcher,
            path: self.launcher.clone(),
            error,
        };
        let metadata = fs::metadata(&self.launcher).map_err(fault)?;
        #[cfg(unix)]
        let executable = metadata.permissions().mode() & 0o111 != 0;
        #[cfg(not(unix))]
        let executable = true;
        if !metadata.is_file() || !executable {
            return Err(fault(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "launcher must be a regular executable file",
            )));
        }
        Ok(())
    }

    /// Locates the launcher the way Cargo resolves a subcommand — `$CARGO_HOME/bin`
    /// (default `$HOME/.cargo/bin`) first, then `PATH`.
    pub fn discover() -> Result<Self, KaniToolError> {
        Self::discover_from(
            env::var_os("HOME"),
            env::var_os("CARGO_HOME"),
            env::var_os("PATH"),
        )
    }

    /// `discover`'s resolution logic, taking each environment variable as an explicit argument
    /// instead of reading the process environment. `discover` is the only caller in this crate;
    /// tests call this directly so every `HOME`/`CARGO_HOME`/`PATH` combination is
    /// exercised as a pure function of its arguments, never by mutating process-wide state with
    /// `env::set_var`/`env::remove_var`, which races with any other thread reading `environ` —
    /// including a concurrently spawned child process snapshotting the environment at fork/exec.
    fn discover_from(
        home: Option<OsString>,
        cargo_home: Option<OsString>,
        path: Option<OsString>,
    ) -> Result<Self, KaniToolError> {
        let home = home.map(PathBuf::from);
        let launcher_name = format!("cargo-kani{}", env::consts::EXE_SUFFIX);
        let cargo_home = cargo_home
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".cargo")));
        let launcher = cargo_home
            .map(|directory| directory.join("bin").join(&launcher_name))
            .into_iter()
            .chain(
                path.map(|value| env::split_paths(&value).collect::<Vec<_>>())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|directory| directory.join(&launcher_name)),
            )
            .find(|candidate| candidate.is_file())
            .ok_or_else(|| KaniToolError::Missing {
                tool: KaniTool::Launcher,
                path: PathBuf::from(&launcher_name),
            })?;
        Ok(Self::new(launcher))
    }
}

#[derive(Debug)]
pub(super) enum MemoryEnforcementError {
    Host(String),
    Interrupted {
        stop: filament_process_runner::memory::PreflightStop,
        cleanup_error: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;
    use std::fs;

    use super::*;
    use crate::core::test_support::discover_scratch;

    /// `discover_from` is a pure function of its arguments, so every `HOME`/`CARGO_HOME`/`PATH`
    /// combination is exercised directly here with no process environment mutation.
    #[trace("FR-017-AC-2", "TC-027")]
    #[test]
    fn tc_027_the_launcher_resolves_through_cargo_home_then_path() {
        let directory = discover_scratch("launcher");
        let cargo_home = directory.join("cargo-home");
        let on_path = directory.join("on-path");
        fs::create_dir_all(cargo_home.join("bin")).unwrap();
        fs::create_dir_all(&on_path).unwrap();
        let launcher_name = format!("cargo-kani{}", env::consts::EXE_SUFFIX);

        // Nothing to find: refused as a missing launcher.
        let error = KaniInstallation::discover_from(
            None,
            Some(cargo_home.clone().into_os_string()),
            Some(on_path.clone().into_os_string()),
        )
        .unwrap_err();
        assert!(
            matches!(
                error,
                KaniToolError::Missing {
                    tool: KaniTool::Launcher,
                    ..
                }
            ),
            "got {error}"
        );

        // Only on PATH: found there, and HOME need not be set.
        fs::write(on_path.join(&launcher_name), b"").unwrap();
        let installation = KaniInstallation::discover_from(
            None,
            Some(cargo_home.clone().into_os_string()),
            Some(on_path.clone().into_os_string()),
        )
        .unwrap();
        assert_eq!(installation.launcher, on_path.join(&launcher_name));

        // `$CARGO_HOME/bin` wins over PATH.
        fs::write(cargo_home.join("bin").join(&launcher_name), b"").unwrap();
        let installation = KaniInstallation::discover_from(
            None,
            Some(cargo_home.clone().into_os_string()),
            Some(on_path.into_os_string()),
        )
        .unwrap();
        assert_eq!(
            installation.launcher,
            cargo_home.join("bin").join(&launcher_name)
        );

        let _ = fs::remove_dir_all(directory);
    }
}
