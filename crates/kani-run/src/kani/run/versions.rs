//! The tool versions the installed Kani launcher reports (FR-028-AC-23).
//!
//! `cargo-kani --version` prints the Kani release on its first line and the CBMC release on its
//! second. The versions are read from the launcher a run uses, never from whichever `kani` or
//! `cbmc` is first on `PATH`, and a launcher that does not report them is recorded as such rather
//! than guessed.

use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use filament_exact::Cancel;
use filament_process_runner::version::{
    check_supported_versions, ToolVersion, ToolVersionSet, VersionCheckError,
};
use serde::Serialize;

use super::{
    launch::{run_bounded_launcher, LaunchOutcome},
    tool::KaniInstallation,
};

/// The wall-clock budget of the version probe.
const PROBE_BUDGET: Duration = Duration::from_secs(60);

/// Kani release installed and accepted by Codegen.
pub const PINNED_KANI_VERSION: &str = env!("KANI_VERSION");
/// CBMC release installed by the pinned Kani setup.
pub const PINNED_CBMC_VERSION: &str = env!("CBMC_VERSION");

/// What a run records of the tools that produced it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum KaniToolVersions {
    /// The launcher reported both releases.
    Reported {
        /// The Kani release the launcher names on its `Kani Rust Verifier` line.
        kani: String,
        /// The CBMC release. The solver the run names is linked into this CBMC build, so this is
        /// also the solver's version.
        cbmc: String,
    },
    /// Two successful launcher probes returned different component versions.
    Disagreed {
        /// Complete version set reported by the first probe.
        first: ToolVersionSet,
        /// Complete version set reported by the second probe.
        second: ToolVersionSet,
    },
    /// The launcher did not report them.
    Unreported {
        /// Why no version is recorded.
        reason: KaniToolVersionsAbsence,
    },
}

/// Why a run records no tool versions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniToolVersionsAbsence {
    /// The probe could not be started, was stopped, exited unsuccessfully or overran its budget.
    ProbeFailed,
    /// The run was cancelled before the launcher was asked, so nothing was probed.
    NotProbed,
    /// The probe exited successfully but its output named no Kani release or no CBMC release.
    Unparseable,
}

impl KaniToolVersions {
    /// Reads the output of `cargo-kani --version`.
    pub fn parse(text: &str) -> Self {
        let release = |prefix: &str| {
            text.lines().find_map(|line| {
                let rest = line.trim().strip_prefix(prefix)?;
                let token = rest.split_whitespace().next()?;
                let valid = token.starts_with(|c: char| c.is_ascii_digit())
                    && token
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
                valid.then(|| token.to_owned())
            })
        };
        match (release("Kani Rust Verifier "), release("CBMC ")) {
            (Some(kani), Some(cbmc)) => Self::Reported { kani, cbmc },
            _ => Self::Unreported {
                reason: KaniToolVersionsAbsence::Unparseable,
            },
        }
    }

    /// Two matching successful probes of the installation's launcher are remembered for the
    /// launcher file they came from (path, size and modification time), so a clone given another
    /// launcher, or a launcher replaced on disk, is probed again; a failed probe is never
    /// remembered.
    pub fn of(installation: &KaniInstallation, cancel: &Cancel) -> Self {
        let identity = LauncherIdentity::of(&installation.launcher);
        let mut cache = installation
            .version_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let (Some(identity), Some((cached, versions))) = (&identity, cache.as_ref()) {
            if cached == identity {
                return versions.clone();
            }
        }
        if cancel.cause().is_some() {
            return Self::Unreported {
                reason: KaniToolVersionsAbsence::NotProbed,
            };
        }
        let probed = Self::probe(installation, cancel);
        if let (Some(identity), Self::Reported { .. }) = (identity, &probed) {
            *cache = Some((identity, probed.clone()));
        }
        probed
    }

    /// The probe runs under the run's cancellation handle, so a cancelled run neither starts nor
    /// waits on it, and only a successful probe is remembered, so a cancellation never decides what
    /// another run records. It runs in the launcher's own directory, so a launcher that writes
    /// to a relative path never writes into the caller's working directory.
    fn probe(installation: &KaniInstallation, cancel: &Cancel) -> Self {
        let supported = [ToolVersionSet::new([
            ToolVersion::new("Kani", PINNED_KANI_VERSION),
            ToolVersion::new("CBMC", PINNED_CBMC_VERSION),
        ])];
        match check_supported_versions(&supported, || {
            let mut command = Command::new(&installation.launcher);
            command.arg("--version");
            command.current_dir(
                installation
                    .launcher
                    .parent()
                    .filter(|directory| !directory.as_os_str().is_empty())
                    .map_or_else(std::env::temp_dir, Path::to_path_buf),
            );
            match run_bounded_launcher(
                command,
                PROBE_BUDGET,
                NonZeroUsize::MIN,
                None,
                cancel,
                installation.owners(),
            ) {
                Ok(launch) => match launch.outcome {
                    LaunchOutcome::Completed {
                        exited_successfully: true,
                        streams,
                        ..
                    } => match Self::parse(&streams.merged_text()) {
                        Self::Reported { kani, cbmc } => Ok(ToolVersionSet::new([
                            ToolVersion::new("Kani", kani),
                            ToolVersion::new("CBMC", cbmc),
                        ])),
                        Self::Unreported { reason } => Err(reason),
                        Self::Disagreed { .. } => unreachable!("single probe cannot disagree"),
                    },
                    _ => Err(KaniToolVersionsAbsence::ProbeFailed),
                },
                Err(_) => Err(KaniToolVersionsAbsence::ProbeFailed),
            }
        }) {
            Ok(versions)
            | Err(VersionCheckError::Unsupported {
                observed: versions, ..
            }) => Self::from_version_set(versions),
            Err(VersionCheckError::ProbesDisagree { first, second }) => {
                Self::Disagreed { first, second }
            }
            Err(VersionCheckError::Probe { source, .. }) => Self::Unreported { reason: source },
        }
    }

    fn from_version_set(versions: ToolVersionSet) -> Self {
        let kani = versions
            .versions()
            .iter()
            .find(|version| version.component() == "Kani")
            .expect("Kani probe parser includes Kani")
            .release()
            .to_owned();
        let cbmc = versions
            .versions()
            .iter()
            .find(|version| version.component() == "CBMC")
            .expect("Kani probe parser includes CBMC")
            .release()
            .to_owned();
        Self::Reported { kani, cbmc }
    }
}

/// The launcher file a remembered probe belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LauncherIdentity {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

impl LauncherIdentity {
    fn of(launcher: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(launcher).ok()?;
        Some(Self {
            path: std::fs::canonicalize(launcher).ok()?,
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[ix_trace_rs::trace("TC-039", "FR-028-AC-23")]
    #[test]
    fn the_real_launcher_output_parses_and_noise_does_not() {
        assert_eq!(
            KaniToolVersions::parse(
                "Kani Rust Verifier 1.2.3-test (cargo plugin)\nCBMC 4.5.6-test\n"
            ),
            KaniToolVersions::Reported {
                kani: "1.2.3-test".into(),
                cbmc: "4.5.6-test".into()
            }
        );
        for text in [
            "",
            "Kani Rust Verifier 1.2.3-test (cargo plugin)\n",
            "CBMC 4.5.6-test\n",
            "Kani Rust Verifier (cargo plugin)\nCBMC unknown\n",
        ] {
            assert_eq!(
                KaniToolVersions::parse(text),
                KaniToolVersions::Unreported {
                    reason: KaniToolVersionsAbsence::Unparseable
                },
                "{text:?}"
            );
        }
    }
}
