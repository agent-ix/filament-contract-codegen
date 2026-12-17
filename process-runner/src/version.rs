//! Shared admission of external proof-tool versions.
//!
//! A version is selected at invocation preparation and independently confirmed immediately
//! before launch. Only equal complete observations that belong to the tested list are admitted.

use ix_trace_rs::implements;

/// One named component reported by a tool's version command.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
pub struct ToolVersion {
    component: String,
    release: String,
}

impl ToolVersion {
    /// Construct one component/release pair.
    #[must_use]
    pub fn new(component: impl Into<String>, release: impl Into<String>) -> Self {
        Self {
            component: component.into(),
            release: release.into(),
        }
    }

    /// Component name reported by the probe.
    #[must_use]
    pub fn component(&self) -> &str {
        &self.component
    }

    /// Exact release value reported by the probe.
    #[must_use]
    pub fn release(&self) -> &str {
        &self.release
    }
}

/// A complete set of tool versions that must be accepted or refused together.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ToolVersionSet(Vec<ToolVersion>);

impl ToolVersionSet {
    /// Construct a version set in the caller's canonical component order.
    #[must_use]
    pub fn new(versions: impl IntoIterator<Item = ToolVersion>) -> Self {
        Self(versions.into_iter().collect())
    }

    /// The components in their canonical order.
    #[must_use]
    pub fn versions(&self) -> &[ToolVersion] {
        &self.0
    }
}

/// The independently timed points in a version admission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VersionProbePoint {
    /// The observation used while selecting a tool for this invocation.
    Selection,
    /// The observation immediately before the proof process is launched.
    Final,
}

/// A selected but not yet admitted tool version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionSelection {
    supported: Vec<ToolVersionSet>,
    observed: ToolVersionSet,
}

impl VersionSelection {
    /// Exact version pair observed at the selection point.
    #[must_use]
    pub fn observed(&self) -> &ToolVersionSet {
        &self.observed
    }
}

/// Why a selected executable did not receive launch authority.
#[derive(Debug)]
pub enum VersionCheckError<E> {
    /// A version probe stopped or could not provide a trustworthy observation.
    Probe { point: VersionProbePoint, source: E },
    /// An observation was not included in the caller's tested list.
    Unsupported {
        supported: Vec<ToolVersionSet>,
        observed: Vec<ToolVersionSet>,
    },
    /// Selection and final observations differ.
    Disagree {
        supported: Vec<ToolVersionSet>,
        selected: ToolVersionSet,
        final_observation: ToolVersionSet,
    },
}

/// Retain the complete selection observation for comparison with the final pre-launch probe.
/// Tested-list membership is deliberately deferred until both observations are available.
#[implements("FR-331-AC-93")]
pub fn select_supported_version<E>(
    supported: &[ToolVersionSet],
    observation: Result<ToolVersionSet, E>,
) -> Result<VersionSelection, VersionCheckError<E>> {
    let observed = observation.map_err(|source| VersionCheckError::Probe {
        point: VersionProbePoint::Selection,
        source,
    })?;
    Ok(VersionSelection {
        supported: supported.to_vec(),
        observed,
    })
}

/// Confirm the selection with a fresh final observation immediately before launch.
#[implements("FR-331-AC-93")]
pub fn confirm_selected_version<E>(
    selection: VersionSelection,
    observation: Result<ToolVersionSet, E>,
) -> Result<ToolVersionSet, VersionCheckError<E>> {
    let final_observation = observation.map_err(|source| VersionCheckError::Probe {
        point: VersionProbePoint::Final,
        source,
    })?;
    if final_observation != selection.observed {
        return Err(VersionCheckError::Disagree {
            supported: selection.supported,
            selected: selection.observed,
            final_observation,
        });
    }
    if !selection.supported.contains(&selection.observed) {
        return Err(VersionCheckError::Unsupported {
            supported: selection.supported,
            observed: vec![selection.observed, final_observation],
        });
    }
    Ok(selection.observed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    fn set(release: &str) -> ToolVersionSet {
        ToolVersionSet::new([ToolVersion::new("proof-tool", release)])
    }

    #[test]
    #[trace("TC-039", "FR-331-AC-93")]
    fn matching_selection_and_final_observations_admit_a_listed_version() {
        let selection =
            select_supported_version(&[set("1.2.3"), set("1.2.4")], Ok::<_, ()>(set("1.2.4")))
                .expect("listed selection");
        let admitted = confirm_selected_version(selection, Ok::<_, ()>(set("1.2.4")))
            .expect("equal final observation");
        assert_eq!(admitted, set("1.2.4"));
    }

    #[test]
    #[trace("TC-039", "FR-331-AC-93")]
    fn equal_unlisted_observations_are_refused_after_the_final_probe() {
        let selection = select_supported_version(&[set("1.2.3")], Ok::<_, ()>(set("1.2.4")))
            .expect("selection observation is retained for final comparison");
        assert!(matches!(
            confirm_selected_version(selection, Ok::<_, ()>(set("1.2.4"))),
            Err(VersionCheckError::Unsupported { supported, observed })
                if supported == vec![set("1.2.3")] && observed == vec![set("1.2.4"), set("1.2.4")]
        ));
    }

    #[test]
    #[trace("TC-039", "FR-331-AC-93")]
    fn a_changed_final_observation_is_refused_with_both_observations() {
        let selection =
            select_supported_version(&[set("1.2.3"), set("1.2.4")], Ok::<_, ()>(set("1.2.3")))
                .expect("listed selection");
        assert!(matches!(
            confirm_selected_version(selection, Ok::<_, ()>(set("1.2.4"))),
            Err(VersionCheckError::Disagree { supported, selected, final_observation })
                if supported == vec![set("1.2.3"), set("1.2.4")]
                    && selected == set("1.2.3")
                    && final_observation == set("1.2.4")
        ));
    }

    #[test]
    #[trace("TC-039", "FR-331-AC-93")]
    fn final_probe_failure_keeps_its_point_and_source() {
        let selection = select_supported_version(&[set("1.2.3")], Ok::<_, ()>(set("1.2.3")))
            .expect("listed selection");
        assert!(matches!(
            confirm_selected_version(selection, Err("tool lost")),
            Err(VersionCheckError::Probe {
                point: VersionProbePoint::Final,
                source: "tool lost"
            })
        ));
    }
}
