// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bounded caller Text admission obligations (FR-035).

use std::{num::NonZeroU64, time::Duration};

use filament_codegen_oracle::oracle::caller_text::generate_caller_text_oracle;
use filament_exact::{TextProfile, TextType, UNICODE_TEXT_DEFINITION};
use ix_trace_rs::implements;
use serde::Serialize;

use crate::core::artifact::Artifact;
use crate::kani::{
    abi::{adapter_options, witness_options, KaniSolver},
    identity::ProofCeilings,
};

/// The exact symbolic input class supported by caller Text admission proofs.
pub const CALLER_TEXT_PAYLOAD_CLASS: &str = "zero-to-two-scalars:e,u+0301,u+00e9,u+1f600";

/// The agreement assertion identified in source and in Kani concrete playback.
pub const CALLER_TEXT_ASSERTION: &str = "generated caller Text admission agrees with Exact";

/// The order and inclusive upper bounds of the three symbolic draws.
pub const CALLER_TEXT_DRAWS: [(&str, i64); 3] = [("length", 2), ("first", 3), ("second", 3)];

/// A caller-ingress claim has its own type and provenance.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallerTextIdentity {
    /// Exact name selected by both the proof and witness phase.
    pub harness_path: String,
    /// Kernel definition whose Unicode tables the artifact calls.
    pub definition: &'static str,
    /// Text admission profile.
    pub profile: &'static str,
    /// Inclusive length bounds after normalization, as applicable.
    pub bounds: [u64; 2],
    /// The complete finite symbolic payload class.
    pub payload_class: &'static str,
    /// Backend wall-clock and memory ceilings.
    pub ceilings: ProofCeilings,
    /// Loop unwind bound.
    pub unwind: u32,
    /// Backend solver.
    pub solver: KaniSolver,
    /// Options for the proof phase.
    pub options: Vec<String>,
    /// Options for the matching concrete-playback phase.
    pub witness_options: Vec<String>,
}

/// Generated caller Text source and its identity record.
#[derive(Debug)]
pub struct CallerTextHarness {
    identity: CallerTextIdentity,
    rust: Artifact,
    record: Artifact,
}

impl CallerTextHarness {
    /// Caller-only identity for the generated artifact.
    pub fn identity(&self) -> &CallerTextIdentity {
        &self.identity
    }

    /// Complete Rust source with one harness and its oracle.
    pub fn rust(&self) -> &Artifact {
        &self.rust
    }

    /// Persisted claim identity.
    pub fn record(&self) -> &Artifact {
        &self.record
    }

    /// Use a widened length interval on the generated oracle side of the control.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn wrong_admission_for_test(mut self) -> Self {
        const CALL: &str = "let actual = admit_caller_text(&payload, &text_type,";
        assert_eq!(self.rust.contents.matches(CALL).count(), 1);
        self.rust.contents = self.rust.contents.replacen(
            CALL,
            "let wrong_type = rt::TextType::new(0, 8, text_type.profile()).unwrap();\n    \
             let actual = admit_caller_text(&payload, &wrong_type,",
            1,
        );
        self
    }
}

/// Why caller Text proof generation produced no harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CallerTextRefusal {
    /// The caller requested a different symbolic source class.
    #[error("unsupported caller Text payload class")]
    UnsupportedPayloadClass,
    /// The caller's interval lies outside the two supported proof bounds.
    #[error("caller Text proof requires bounds [0, 8] or [1, 1]")]
    RequiresBound,
    /// Source or identity rendering failed.
    #[error("caller Text harness could not be rendered")]
    RenderFailed,
}

/// Generate a bounded caller Text admission proof over the specified finite class.
#[implements("FR-035-AC-4", "FR-035-AC-6")]
pub fn generate_caller_text_kani_harness(
    declared_type: TextType,
    payload_class: &str,
) -> Result<CallerTextHarness, CallerTextRefusal> {
    if payload_class != CALLER_TEXT_PAYLOAD_CLASS {
        return Err(CallerTextRefusal::UnsupportedPayloadClass);
    }
    let bounds = [declared_type.min(), declared_type.max()];
    if !matches!(bounds, [0, 8] | [1, 1]) {
        return Err(CallerTextRefusal::RequiresBound);
    }
    let profile = declared_type.profile();
    let domain = format!(
        "{}_{}_{}",
        profile.as_str().replace('-', "_"),
        bounds[0],
        bounds[1]
    );
    let module = format!("caller_text_{domain}");
    // Kani's concrete playback names the original function with its bare symbol.
    let function = format!("admit_{domain}");
    let harness_path = super::record::harness_path(&module, &function)
        .map_err(|_| CallerTextRefusal::RenderFailed)?
        .to_string();
    let solver = KaniSolver::Cadical;
    let unwind = 8;
    const MEMORY: NonZeroU64 = NonZeroU64::new(16_000_000_000).unwrap();
    let identity = CallerTextIdentity {
        definition: UNICODE_TEXT_DEFINITION,
        profile: profile.as_str(),
        bounds,
        payload_class: CALLER_TEXT_PAYLOAD_CLASS,
        ceilings: ProofCeilings {
            memory_bytes: MEMORY,
            wall_clock: Duration::from_secs(300),
        },
        unwind,
        solver,
        options: adapter_options(&harness_path, unwind, solver, false),
        witness_options: witness_options(&harness_path, unwind, solver, false),
        harness_path,
    };
    let oracle = generate_caller_text_oracle(declared_type);
    let body = include_str!("caller_text_harness.rs.in")
        .replace("__HARNESS__", &function)
        .replace("__PROFILE__", profile_source(profile))
        .replace("__MIN__", &bounds[0].to_string())
        .replace("__MAX__", &bounds[1].to_string())
        .replace("__LENGTH_MAX__", &CALLER_TEXT_DRAWS[0].1.to_string())
        .replace("__FIRST_MAX__", &CALLER_TEXT_DRAWS[1].1.to_string())
        .replace("__SECOND_MAX__", &CALLER_TEXT_DRAWS[2].1.to_string())
        .replace("__ASSERTION__", &format!("{CALLER_TEXT_ASSERTION:?}"));
    let contents = format!(
        "pub mod {module} {{\n{}\n{body}\n}}\n",
        oracle.source.contents
    );
    syn::parse_file(&contents).map_err(|_| CallerTextRefusal::RenderFailed)?;
    let rust = Artifact::new("src/lib.rs", contents);
    let record = super::record::record(&module, &identity, &rust)
        .map_err(|_| CallerTextRefusal::RenderFailed)?;
    Ok(CallerTextHarness {
        identity,
        rust,
        record,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ix_trace_rs::trace;

    use super::*;

    #[test]
    fn generates_all_declared_profiles_and_bounds_with_one_final_cover() {
        let mut functions = BTreeSet::new();
        for profile in TextProfile::ALL {
            for (minimum, maximum) in [(0, 8), (1, 1)] {
                let harness = generate_caller_text_kani_harness(
                    TextType::new(minimum, maximum, profile).unwrap(),
                    CALLER_TEXT_PAYLOAD_CLASS,
                )
                .unwrap();
                let source = &harness.rust.contents;
                let identity = &harness.identity;
                let (_, function) = identity.harness_path.rsplit_once("::").unwrap();
                assert!(source.contains(&format!("pub fn {function}()")));
                assert!(
                    functions.insert(function.to_owned()),
                    "repeated bare function {function}"
                );
                assert_eq!(identity.bounds, [minimum, maximum]);
                assert_eq!(identity.profile, profile.as_str());
                assert_eq!(source.matches("kani::any()").count(), 3);
                assert_eq!(source.matches("kani::cover!").count(), 1);
                assert!(
                    source.rfind("assert!(agrees,").unwrap()
                        < source.rfind("kani::cover!").unwrap()
                );
                assert!(source.contains(
                    "rt::TextPayload::from_utf8(&utf8[..used], &bounds, &input_storage)"
                ));
                assert!(harness
                    .record
                    .contents
                    .contains(identity.harness_path.as_str()));
            }
        }
        assert_eq!(functions.len(), 12);
    }

    #[test]
    #[trace("TC-050", "FR-035-AC-6")]
    fn refuses_unsupported_payload_class_and_bounds() {
        let input = TextType::new(1, 1, TextProfile::Nfc).unwrap();
        assert!(matches!(
            generate_caller_text_kani_harness(input, "anything"),
            Err(CallerTextRefusal::UnsupportedPayloadClass)
        ));
        let outside = TextType::new(0, 9, TextProfile::Nfc).unwrap();
        assert!(matches!(
            generate_caller_text_kani_harness(outside, CALLER_TEXT_PAYLOAD_CLASS),
            Err(CallerTextRefusal::RequiresBound)
        ));
    }
}

fn profile_source(profile: TextProfile) -> &'static str {
    match profile {
        TextProfile::UnicodeScalars => "UnicodeScalars",
        TextProfile::Nfc => "Nfc",
        TextProfile::Nfd => "Nfd",
        TextProfile::Nfkc => "Nfkc",
        TextProfile::Nfkd => "Nfkd",
        TextProfile::BinaryUtf8 => "BinaryUtf8",
    }
}
