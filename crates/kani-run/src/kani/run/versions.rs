//! The tool versions the installed Kani launcher reports (FR-028-AC-23).
//!
//! `cargo-kani --version` prints the Kani release on its first line and the CBMC release on its
//! second. The versions are read from the launcher a run uses, never from whichever `kani` or
//! `cbmc` is first on `PATH`, and a launcher that does not report them is recorded as such rather
//! than guessed.

use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use filament_exact::Cancel;
use filament_process_runner::{
    proof::ProofBudget,
    version::{
        confirm_selected_version, select_supported_version, ToolVersion, ToolVersionSet,
        VersionCheckError, VersionProbePoint, VersionSelection,
    },
};
use ix_trace_rs::implements;
use serde::Serialize;

use super::{
    launch::{BoundedLaunch, LaunchOutcome},
    memory::MemoryObservation,
    tool::KaniInstallation,
};

/// The wall-clock budget of the version probe.
pub(super) const PROBE_BUDGET: Duration = Duration::from_secs(60);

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
    /// The launcher did not report them.
    Unreported {
        /// Why no version is recorded.
        reason: KaniToolVersionsAbsence,
    },
}

/// Exact version observations used to explain a typed unavailable-tool refusal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum KaniToolVersionObservation {
    /// A complete parsed Kani/CBMC version pair.
    Reported { kani: String, cbmc: String },
    /// The launcher exited successfully but did not produce a recognized pair.
    Unrecognized { response: String },
}

/// Why Kani's selection/final version checks did not authorize proof launch.
pub enum KaniVersionCheckFailure {
    /// The version process timed out, was cancelled or stopped under a typed launch limit.
    Stopped {
        point: VersionProbePoint,
        stop: VersionProbeStop,
    },
    /// The observations were malformed, unsupported or unequal.
    Unavailable {
        point: Option<VersionProbePoint>,
        expected: Vec<ToolVersionSet>,
        observed: Vec<KaniToolVersionObservation>,
        cause: Option<String>,
    },
    /// The host could not provide the memory enforcement required for a bounded probe.
    MemoryEnforcementUnavailable { detail: String },
}

/// The bounded stop from a version request, with proof-launch identity deliberately excluded.
pub struct VersionProbeStop {
    pub launch: BoundedLaunch,
    pub started: bool,
}

enum KaniVersionProbeFailure {
    Stopped(VersionProbeStop),
    Unavailable(String),
    MemoryEnforcementUnavailable { detail: String },
}

/// Why a run records no tool versions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniToolVersionsAbsence {
    /// A probe was started but could not provide an admissible observation.
    ProbeFailed,
    /// The run was cancelled before the launcher was asked, so nothing was probed.
    NotProbed,
    /// The probe exited successfully but its output named no Kani release or no CBMC release.
    Unparseable,
}

impl KaniToolVersions {
    /// Reads the output of `cargo-kani --version`.
    pub fn parse(text: &str) -> Self {
        match parse_version_set(text) {
            Some(versions) => Self::from_version_set(&versions),
            _ => Self::Unreported {
                reason: KaniToolVersionsAbsence::Unparseable,
            },
        }
    }

    fn from_version_set(versions: &ToolVersionSet) -> Self {
        let release = |component: &str| {
            versions
                .versions()
                .iter()
                .find(|version| version.component() == component)
                .map(|version| version.release().to_owned())
        };
        match (release("Kani"), release("CBMC")) {
            (Some(kani), Some(cbmc)) => Self::Reported { kani, cbmc },
            _ => Self::Unreported {
                reason: KaniToolVersionsAbsence::Unparseable,
            },
        }
    }
}

/// The complete supported version sets for the checked Kani launcher.
pub(super) fn supported_versions() -> Vec<ToolVersionSet> {
    vec![ToolVersionSet::new([
        ToolVersion::new("Kani", PINNED_KANI_VERSION),
        ToolVersion::new("CBMC", PINNED_CBMC_VERSION),
    ])]
}

/// Probe the launcher's reported Kani and CBMC versions at the selection point.
#[implements("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93")]
pub(super) fn select_version(
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
) -> Result<VersionSelection, KaniVersionCheckFailure> {
    select_version_with_budget(installation, cancel, deadline, memory_ceiling, PROBE_BUDGET)
}

pub(super) fn select_version_with_budget(
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
    probe_budget: Duration,
) -> Result<VersionSelection, KaniVersionCheckFailure> {
    select_version_with_proof(
        installation,
        cancel,
        deadline,
        memory_ceiling,
        probe_budget,
        None,
    )
}

pub(super) fn select_version_with_proof(
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
    probe_budget: Duration,
    proof: Option<&ProofBudget>,
) -> Result<VersionSelection, KaniVersionCheckFailure> {
    let supported = supported_versions();
    let observed = probe_version(
        installation,
        cancel,
        deadline,
        memory_ceiling,
        probe_budget,
        proof,
    );
    select_supported_version(&supported, observed).map_err(|error| map_check_error(error, None))
}

/// Confirm the selected pair with an independent pre-launch probe.
#[implements("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93")]
pub(super) fn confirm_version(
    selection: VersionSelection,
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
) -> Result<KaniToolVersions, KaniVersionCheckFailure> {
    confirm_version_with_proof(
        selection,
        installation,
        cancel,
        deadline,
        memory_ceiling,
        None,
    )
}

pub(super) fn confirm_version_with_proof(
    selection: VersionSelection,
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
    proof: Option<&ProofBudget>,
) -> Result<KaniToolVersions, KaniVersionCheckFailure> {
    let observed = probe_version(
        installation,
        cancel,
        deadline,
        memory_ceiling,
        PROBE_BUDGET,
        proof,
    );
    let selected = confirm_selected_version(selection, observed)
        .map_err(|error| map_check_error(error, Some(VersionProbePoint::Final)))?;
    Ok(KaniToolVersions::from_version_set(&selected))
}

#[implements("FR-017-AC-71", "FR-028-AC-21", "FR-028-AC-23", "FR-331-AC-93")]
fn probe_version(
    installation: &KaniInstallation,
    cancel: &Cancel,
    deadline: Option<Instant>,
    memory_ceiling: NonZeroU64,
    probe_budget: Duration,
    proof: Option<&ProofBudget>,
) -> Result<ToolVersionSet, KaniVersionProbeFailure> {
    if let Some(source) = cancel.cause() {
        return Err(KaniVersionProbeFailure::Stopped(VersionProbeStop {
            started: false,
            launch: BoundedLaunch {
                started: false,
                launcher: None,
                outcome: LaunchOutcome::Cancelled { source },
                memory: MemoryObservation::default(),
                memory_stop: None,
            },
        }));
    }
    let sampled_now = Instant::now();
    let remaining = deadline.map(|until| until.saturating_duration_since(sampled_now));
    if remaining.is_some_and(|duration| duration.is_zero()) {
        return Err(KaniVersionProbeFailure::Stopped(VersionProbeStop {
            started: false,
            launch: BoundedLaunch {
                started: false,
                launcher: None,
                outcome: LaunchOutcome::TimedOut,
                memory: MemoryObservation::default(),
                memory_stop: None,
            },
        }));
    }
    let (budget, stop_deadline, caller_deadline_limited) =
        select_probe_deadline(sampled_now, deadline, probe_budget);
    let mut command = Command::new(&installation.launcher);
    command.arg("--version");
    command.current_dir(
        installation
            .launcher
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
            .map_or_else(std::env::temp_dir, Path::to_path_buf),
    );
    let (launch, _) = super::launch_selected(
        command,
        budget,
        NonZeroUsize::MIN,
        stop_deadline,
        cancel,
        installation.owners(),
        memory_ceiling,
        proof,
    )
    .map_err(|error| {
        KaniVersionProbeFailure::Unavailable(format!("probe launch failed: {error}"))
    })?;
    classify_version_probe(launch, budget, caller_deadline_limited)
}

fn classify_version_probe(
    launch: BoundedLaunch,
    budget: Duration,
    caller_deadline_limited: bool,
) -> Result<ToolVersionSet, KaniVersionProbeFailure> {
    match launch.outcome {
        LaunchOutcome::Completed {
            exited_successfully: true,
            streams,
            ..
        } => parse_version_set(&streams.merged_text()).ok_or_else(|| {
            KaniVersionProbeFailure::Unavailable(format!(
                "malformed version output: {}",
                streams.merged_text()
            ))
        }),
        LaunchOutcome::Completed {
            exit_code, streams, ..
        } => Err(KaniVersionProbeFailure::Unavailable(format!(
            "version probe exited unsuccessfully ({exit_code:?}): {}",
            streams.merged_text()
        ))),
        LaunchOutcome::Cancelled { .. } | LaunchOutcome::MemoryLimitExceeded => {
            Err(KaniVersionProbeFailure::Stopped(VersionProbeStop {
                started: launch.started,
                launch,
            }))
        }
        LaunchOutcome::TimedOut if caller_deadline_limited => {
            Err(KaniVersionProbeFailure::Stopped(VersionProbeStop {
                started: launch.started,
                launch,
            }))
        }
        LaunchOutcome::TimedOut => Err(KaniVersionProbeFailure::Unavailable(format!(
            "version probe exceeded its {budget:?} probe limit"
        ))),
        LaunchOutcome::MemoryEnforcementUnavailable { detail } => {
            Err(KaniVersionProbeFailure::MemoryEnforcementUnavailable { detail })
        }
        LaunchOutcome::MemoryObservationFailed { .. }
        | LaunchOutcome::OutputOverLimit { .. }
        | LaunchOutcome::OutputUnread { .. } => Err(KaniVersionProbeFailure::Unavailable(format!(
            "version probe stopped before admission: {:?}",
            launch.outcome
        ))),
    }
}

#[implements("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93")]
fn select_probe_deadline(
    sampled_now: Instant,
    caller_deadline: Option<Instant>,
    probe_budget: Duration,
) -> (Duration, Option<Instant>, bool) {
    let caller_remaining =
        caller_deadline.map(|until| until.saturating_duration_since(sampled_now));
    let budget = caller_remaining.map_or(probe_budget, |remaining| remaining.min(probe_budget));
    let probe_deadline = sampled_now.checked_add(probe_budget);
    let (deadline, caller_limited) = match (caller_deadline, probe_deadline) {
        (Some(caller), Some(probe)) if caller <= probe => (Some(caller), true),
        (Some(_), Some(probe)) => (Some(probe), false),
        (caller, probe) => (caller.or(probe), caller.is_some()),
    };
    (budget, deadline, caller_limited)
}

#[cfg(test)]
mod deadline_tests {
    use super::{
        map_check_error, select_probe_deadline, KaniVersionCheckFailure, KaniVersionProbeFailure,
    };
    use filament_process_runner::version::{VersionCheckError, VersionProbePoint};
    use ix_trace_rs::trace;
    use std::time::{Duration, Instant};

    #[trace("FR-028-AC-21", "TC-039")]
    #[test]
    fn version_probe_memory_exhaustion_retains_the_bounded_stop() {
        use super::{classify_version_probe, BoundedLaunch, LaunchOutcome, MemoryObservation};
        use crate::kani::run::launch::MemoryStop;
        let observation = MemoryObservation {
            source: Some("process_group_rss".into()),
            peak_resident_bytes: Some(64_000_000),
            enforcement_error: None,
        };
        let result = classify_version_probe(
            BoundedLaunch {
                started: true,
                launcher: Some(1),
                outcome: LaunchOutcome::MemoryLimitExceeded,
                memory: observation.clone(),
                memory_stop: Some(MemoryStop::Exceeded {
                    resident_bytes: 64_000_000,
                }),
            },
            Duration::from_secs(1),
            false,
        );
        assert!(matches!(
            result,
            Err(KaniVersionProbeFailure::Stopped(stop))
                if stop.started
                    && matches!(stop.launch.outcome, LaunchOutcome::MemoryLimitExceeded)
                    && stop.launch.memory == observation
        ));
    }

    #[trace("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93", "TC-039")]
    #[test]
    fn near_boundary_deadline_owner_matches_selected_absolute_deadline() {
        let now = Instant::now();
        let budget = Duration::from_secs(10);
        let caller_deadline = now + budget + Duration::from_nanos(1);
        let (selected_budget, selected_deadline, caller_limited) =
            select_probe_deadline(now, Some(caller_deadline), budget);

        assert_eq!(selected_budget, budget);
        assert_eq!(selected_deadline, Some(now + budget));
        assert!(
            !caller_limited,
            "the selected probe deadline owns the timeout"
        );
    }

    #[trace("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93", "TC-039")]
    #[test]
    fn equal_absolute_deadlines_are_caller_owned() {
        let now = Instant::now();
        let budget = Duration::from_secs(10);
        let (selected_budget, selected_deadline, caller_limited) =
            select_probe_deadline(now, Some(now + budget), budget);

        assert_eq!(selected_budget, budget);
        assert_eq!(selected_deadline, Some(now + budget));
        assert!(caller_limited, "ties are assigned to the caller deadline");
    }

    #[trace("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93", "TC-039")]
    #[test]
    fn host_enforcement_refusal_survives_selection_and_final_probe_mapping() {
        for point in [VersionProbePoint::Selection, VersionProbePoint::Final] {
            let failure = map_check_error(
                VersionCheckError::Probe {
                    point,
                    source: KaniVersionProbeFailure::MemoryEnforcementUnavailable {
                        detail: "host cannot enforce launcher memory".to_owned(),
                    },
                },
                None,
            );
            assert!(matches!(
                failure,
                KaniVersionCheckFailure::MemoryEnforcementUnavailable { ref detail }
                    if detail == "host cannot enforce launcher memory"
            ));
        }
    }
}

fn map_check_error(
    error: VersionCheckError<KaniVersionProbeFailure>,
    fallback_point: Option<VersionProbePoint>,
) -> KaniVersionCheckFailure {
    let expected = supported_versions();
    match error {
        VersionCheckError::Probe { point, source } => match source {
            KaniVersionProbeFailure::Stopped(launch) => KaniVersionCheckFailure::Stopped {
                point,
                stop: launch,
            },
            KaniVersionProbeFailure::Unavailable(cause) => KaniVersionCheckFailure::Unavailable {
                point: Some(point),
                expected,
                observed: vec![KaniToolVersionObservation::Unrecognized {
                    response: cause.clone(),
                }],
                cause: Some(cause),
            },
            KaniVersionProbeFailure::MemoryEnforcementUnavailable { detail } => {
                KaniVersionCheckFailure::MemoryEnforcementUnavailable { detail }
            }
        },
        VersionCheckError::Unsupported {
            supported,
            observed,
        } => KaniVersionCheckFailure::Unavailable {
            point: fallback_point,
            expected: supported,
            observed: observed.into_iter().map(observation_of).collect(),
            cause: None,
        },
        VersionCheckError::Disagree {
            supported,
            selected,
            final_observation,
        } => KaniVersionCheckFailure::Unavailable {
            point: fallback_point,
            expected: supported,
            observed: vec![observation_of(selected), observation_of(final_observation)],
            cause: None,
        },
    }
}

fn observation_of(versions: ToolVersionSet) -> KaniToolVersionObservation {
    match KaniToolVersions::from_version_set(&versions) {
        KaniToolVersions::Reported { kani, cbmc } => {
            KaniToolVersionObservation::Reported { kani, cbmc }
        }
        KaniToolVersions::Unreported { .. } => KaniToolVersionObservation::Unrecognized {
            response: versions
                .versions()
                .iter()
                .map(|version| format!("{} {}", version.component(), version.release()))
                .collect::<Vec<_>>()
                .join(", "),
        },
    }
}

#[implements("FR-017-AC-71", "FR-028-AC-23", "FR-331-AC-93")]
fn parse_version_set(text: &str) -> Option<ToolVersionSet> {
    fn release<'a>(text: &'a str, prefix: &str, annotation: &str) -> Option<&'a str> {
        let matches = text
            .lines()
            .filter_map(|line| line.trim().strip_prefix(prefix))
            .map(str::trim)
            .collect::<Vec<_>>();
        let [value] = matches.as_slice() else {
            return None;
        };
        let value = value.strip_suffix(annotation)?;
        let valid = value.starts_with(|c: char| c.is_ascii_digit())
            && !value.chars().any(char::is_whitespace)
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
        valid.then_some(value)
    }
    Some(ToolVersionSet::new([
        ToolVersion::new(
            "Kani",
            release(text, "Kani Rust Verifier ", " (cargo plugin)")?,
        ),
        ToolVersion::new("CBMC", release(text, "CBMC ", "")?),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("TC-039", "FR-028-AC-23", "FR-331-AC-93")]
    #[test]
    fn the_real_launcher_output_parses_and_noise_does_not() {
        assert_eq!(
            KaniToolVersions::parse("Kani Rust Verifier 0.68.0 (cargo plugin)\nCBMC 6.11.0\n"),
            KaniToolVersions::Reported {
                kani: "0.68.0".into(),
                cbmc: "6.11.0".into()
            }
        );
        for text in [
            "",
            "Kani Rust Verifier 1.2.3-test (cargo plugin)\n",
            "CBMC 4.5.6-test\n",
            "Kani Rust Verifier (cargo plugin)\nCBMC unknown\n",
            "Kani Rust Verifier 1.2.3-test (cargo plugin)\nCBMC 4.5.6-test (unexpected)\n",
            "Kani Rust Verifier 1.2.3-test (cargo plugin)\nCBMC 4.5.6-test\nCBMC 4.5.6-test\n",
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

    /// Provenance: IR-1703 plan comment f4fdede8
    #[trace("TC-039", "FR-028-AC-23")]
    #[test]
    #[ignore = "installed Kani version probe lane: run once through ix-build class kani"]
    fn installed_kani_version_is_selected_and_confirmed_through_the_product_route() {
        let installation = super::KaniInstallation::discover().expect("cargo-kani is installed");
        let cancel = filament_exact::Cancel::new();
        let selection = match super::select_version(
            &installation,
            &cancel,
            None,
            super::super::execute::KANI_MEMORY_LIMIT,
        ) {
            Ok(selection) => selection,
            Err(_) => panic!("installed Kani and CBMC versions are supported"),
        };
        let observed = match super::confirm_version(
            selection,
            &installation,
            &cancel,
            None,
            super::super::execute::KANI_MEMORY_LIMIT,
        ) {
            Ok(observed) => observed,
            Err(_) => panic!("the independent final Kani version probe agrees"),
        };

        assert_eq!(
            observed,
            super::KaniToolVersions::Reported {
                kani: super::PINNED_KANI_VERSION.to_owned(),
                cbmc: super::PINNED_CBMC_VERSION.to_owned(),
            }
        );
        println!("product-route version evidence: {observed:?}");
    }
}
