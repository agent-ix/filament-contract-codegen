//! Shared admission of external proof-tool versions.
//!
//! A version decision is based on two independent probes of the executable that will be used.
//! Both results must be identical, and that complete version set must match an entry in the
//! caller's explicit supported list.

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

    /// Exact release token reported by the probe.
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

/// Why the shared two-probe version check did not admit the executable.
#[derive(Debug)]
pub enum VersionCheckError<E> {
    /// A probe failed to produce a trustworthy version set.
    Probe { number: u8, source: E },
    /// Two successful probes of the selected executable disagreed.
    ProbesDisagree {
        first: ToolVersionSet,
        second: ToolVersionSet,
    },
    /// Both probes agreed, but the set was not listed as supported.
    Unsupported {
        supported: Vec<ToolVersionSet>,
        observed: ToolVersionSet,
    },
}

/// Probe an executable twice, require exact agreement, then require a listed version set.
///
/// Probe errors are returned with their ordinal so the caller can preserve typed process stops.
pub fn check_supported_versions<E>(
    supported: &[ToolVersionSet],
    mut probe: impl FnMut() -> Result<ToolVersionSet, E>,
) -> Result<ToolVersionSet, VersionCheckError<E>> {
    let first = probe().map_err(|source| VersionCheckError::Probe { number: 1, source })?;
    let second = probe().map_err(|source| VersionCheckError::Probe { number: 2, source })?;
    if first != second {
        return Err(VersionCheckError::ProbesDisagree { first, second });
    }
    if !supported.contains(&first) {
        return Err(VersionCheckError::Unsupported {
            supported: supported.to_vec(),
            observed: first,
        });
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn set(release: &str) -> ToolVersionSet {
        ToolVersionSet::new([ToolVersion::new("proof-tool", release)])
    }

    #[test]
    fn two_matching_probes_must_name_a_listed_version() {
        let calls = Cell::new(0);
        let accepted = [set("1.2.3"), set("1.2.4")];
        let result = check_supported_versions(&accepted, || {
            calls.set(calls.get() + 1);
            Ok::<_, ()>(set("1.2.4"))
        });
        assert_eq!(calls.get(), 2);
        assert_eq!(result.expect("listed version"), set("1.2.4"));
    }

    #[test]
    fn mismatching_probes_refuse_even_when_one_version_is_listed() {
        let calls = Cell::new(0);
        let result = check_supported_versions(&[set("1.2.3")], || {
            calls.set(calls.get() + 1);
            Ok::<_, ()>(set(if calls.get() == 1 { "1.2.3" } else { "1.2.4" }))
        });
        assert_eq!(calls.get(), 2);
        assert!(matches!(
            result,
            Err(VersionCheckError::ProbesDisagree { .. })
        ));
    }

    #[test]
    fn an_unlisted_agreed_version_refuses_with_expected_and_observed() {
        let result = check_supported_versions(&[set("1.2.3")], || Ok::<_, ()>(set("1.2.4")));
        assert!(matches!(
            result,
            Err(VersionCheckError::Unsupported { supported, observed })
                if supported == vec![set("1.2.3")] && observed == set("1.2.4")
        ));
    }

    #[test]
    fn failed_second_probe_is_not_mistaken_for_an_unsupported_version() {
        let calls = Cell::new(0);
        let result = check_supported_versions(&[set("1.2.3")], || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                Ok(set("1.2.3"))
            } else {
                Err("probe failed")
            }
        });
        assert!(matches!(
            result,
            Err(VersionCheckError::Probe {
                number: 2,
                source: "probe failed"
            })
        ));
    }
}
