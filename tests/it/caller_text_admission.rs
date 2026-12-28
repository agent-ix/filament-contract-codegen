// SPDX-License-Identifier: AGPL-3.0-or-later
//! Caller Text oracle controls and its installed Kani proof gate.

use std::{env, fs, path::PathBuf};

use filament_contract_codegen::{
    execute_kani_obligation,
    kani::generate::caller_text::{
        generate_caller_text_kani_harness, CallerTextHarness, CALLER_TEXT_ASSERTION,
        CALLER_TEXT_PAYLOAD_CLASS,
    },
    oracle::caller_text::generate_caller_text_oracle,
    KaniExecutionRequest, KaniInstallation, KaniRunOutcome, EXACT_DEPENDENCY_SOURCE,
};
use filament_exact::{TextProfile, TextType};
use ix_trace_rs::trace;

use crate::{
    kani_obligations_v2_clause_controls::ScratchCrate,
    scratch_crate::{resolve_seeded_lock_with_git_source, write_manifest, TemporaryDirectory},
};

mod verus;

/// Optional full Exact commit for qualifying the scratch proof independently of workspace pins.
const EXACT_REVISION_ENV: &str = "FILAMENT_TC_050_EXACT_REV";

const HOST_CONTROLS: &str = r#"
#[cfg(test)]
mod host_controls {
    use super::{admit_caller_text, widened};
    use filament_exact::{
        admit_text, Bounds, Cancel, Outcome, PhysicalStop, Refusal, SemanticStop, Stop, StorageBudget,
        StorageClass, TextPayload, TextProfile, TextProvenance, TextType, ValueLimits,
    };

    fn bounds() -> Bounds {
        Bounds::new(ValueLimits {
            integer_bits: 64, decimal_digits: 64, scale_expansion: 64, text_input_bytes: 8,
            text_scalars: 2, normalized_scalars: 8, unit_edges: 64, value_occurrences: 64,
        }, Cancel::new())
    }

    fn storage(bytes: u64) -> StorageBudget {
        StorageBudget::new(StorageClass::Workspace, bytes)
    }

    const CAPACITY: u64 = 1 << 20;

    #[test]
    fn caller_text_agrees_with_exact() {
        const ALPHABET: [&str; 4] = ["e", "\u{301}", "\u{e9}", "\u{1f600}"];
        let mut inputs = vec![String::new()];
        for first in ALPHABET {
            inputs.push(first.to_owned());
            for second in ALPHABET {
                inputs.push(format!("{first}{second}"));
            }
        }
        assert_eq!(inputs.len(), 21);
        let bounds = bounds();
        let payload_storage = storage(CAPACITY);
        for profile in TextProfile::ALL {
            for (min, max) in [(0, 8), (1, 1)] {
                let ty = TextType::new(min, max, profile).unwrap();
                for input in &inputs {
                    let payload = TextPayload::construct(input, None, &bounds, &payload_storage).unwrap();
                    let generated_storage = storage(CAPACITY);
                    let direct_storage = storage(CAPACITY);
                    let generated = admit_caller_text(&payload, &ty, &bounds, &generated_storage);
                    let direct = admit_text(&payload, &ty, &bounds, &direct_storage);
                    match (generated, direct) {
                        (Outcome::Completed(generated), Outcome::Completed(direct)) => {
                            assert_eq!(generated.text_type(), direct.text_type());
                            assert_eq!(generated.text_type(), &ty);
                            assert_eq!(generated.retained(), direct.retained());
                            assert_eq!(generated.payload(), direct.payload());
                            assert_eq!(generated.payload().as_str(), input);
                            assert_eq!(generated.payload().provenance(), &TextProvenance::Runtime);
                            if ty.max() == 1 && input == "e\u{301}" {
                                assert!(matches!(profile, TextProfile::Nfc | TextProfile::Nfkc));
                                assert_eq!(generated.retained(), "\u{e9}");
                            }
                        }
                        (Outcome::Stopped(generated), Outcome::Stopped(direct)) => {
                            assert_eq!(generated, direct);
                            assert_eq!(generated, Stop::Semantic(SemanticStop::Refused(
                                Refusal::TextLengthOutOfDomain { target: ty },
                            )));
                            assert_eq!(ty.max(), 1);
                            if input == "e\u{301}" {
                                assert!(!matches!(profile, TextProfile::Nfc | TextProfile::Nfkc));
                            }
                        }
                        (generated, direct) => panic!(
                            "{profile:?} [{min},{max}] {input:?}: {generated:?} differs from {direct:?}"
                        ),
                    }
                    assert_eq!(generated_storage.live(), 0);
                    assert_eq!(direct_storage.live(), 0);
                }
            }

            let ty = TextType::new(0, 8, profile).unwrap();
            let payload = TextPayload::construct("e", None, &bounds, &payload_storage).unwrap();
            let generated_storage = storage(0);
            let direct_storage = storage(0);
            let Outcome::Stopped(generated) = admit_caller_text(&payload, &ty, &bounds, &generated_storage)
            else { panic!("{profile:?}: generated admission must observe the storage denial") };
            let Outcome::Stopped(direct) = admit_text(&payload, &ty, &bounds, &direct_storage)
            else { panic!("{profile:?}: direct admission must observe the storage denial") };
            assert_eq!(generated, direct);
            assert!(matches!(generated, Stop::Physical(PhysicalStop::WorkspaceLimit {
                class: StorageClass::Workspace, bound: 0, ..
            })));
            assert_eq!(generated_storage.live(), 0);
            assert_eq!(direct_storage.live(), 0);
        }
    }

    #[test]
    fn caller_text_detects_widening_mutation() {
        let bounds = bounds();
        let payload = TextPayload::construct("ee", None, &bounds, &storage(CAPACITY)).unwrap();
        let ty = TextType::new(1, 1, TextProfile::Nfc).unwrap();
        let expected = Stop::Semantic(SemanticStop::Refused(Refusal::TextLengthOutOfDomain { target: ty }));
        assert!(matches!(admit_text(&payload, &ty, &bounds, &storage(CAPACITY)),
            Outcome::Stopped(stop) if stop == expected));
        assert!(matches!(widened::admit_caller_text(&payload, &ty, &bounds, &storage(CAPACITY)),
            Outcome::Completed(text) if text.retained() == "ee"));
        assert!(matches!(admit_caller_text(&payload, &ty, &bounds, &storage(CAPACITY)),
            Outcome::Stopped(stop) if stop == expected));
    }
}
"#;

#[test]
#[trace("TC-050", "FR-035-AC-1", "FR-035-AC-3")]
fn caller_text_oracle_executes_exact_on_the_host() {
    let text_type = TextType::new(1, 1, TextProfile::Nfc).expect("valid caller type");
    let oracle = generate_caller_text_oracle(text_type);
    assert_eq!(oracle.declared_type, text_type);
    for profile in TextProfile::ALL {
        for (min, max) in [(0, 8), (1, 1)] {
            let text_type = TextType::new(min, max, profile).expect("valid caller type");
            let candidate = generate_caller_text_oracle(text_type);
            assert_eq!(candidate.declared_type, text_type);
            assert_eq!(candidate.source, oracle.source);
        }
    }

    let source = &oracle.source.contents;
    let call = "rt::admit_text(payload, text_type, bounds, storage)";
    assert_eq!(source.matches(call).count(), 1);
    let mutant = source.replacen(
        call,
        "rt::admit_text(payload, &rt::TextType::new(0, 8, text_type.profile()).unwrap(), bounds, storage)",
        1,
    );
    let library = format!("{source}\n#[cfg(test)]\nmod widened {{\n{mutant}\n}}\n{HOST_CONTROLS}");
    let scratch = ScratchCrate::new("caller-text-agreement", &library, None);
    let (passed, output) = scratch.host_test("caller_text_");
    assert!(passed && output.contains("2 passed"), "{output}");
}

fn caller_text_exact_scratch() -> TemporaryDirectory {
    let revision = match env::var(EXACT_REVISION_ENV) {
        Ok(revision) => {
            assert!(
                revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "{EXACT_REVISION_ENV} must be a full 40-hex Exact commit"
            );
            Some(revision.to_ascii_lowercase())
        }
        Err(env::VarError::NotPresent) => None,
        Err(error) => panic!("cannot read {EXACT_REVISION_ENV}: {error}"),
    };
    let default: toml::Table = format!("exact = {{ {EXACT_DEPENDENCY_SOURCE} }}")
        .parse()
        .expect("read the workspace Exact source");
    let git = default["exact"]["git"]
        .as_str()
        .expect("workspace Exact has a Git source");
    let (dependency, expected_source) = match revision {
        Some(revision) => (
            format!("git = {git:?}, rev = {revision:?}"),
            Some(format!("git+{git}?rev={revision}#{revision}")),
        ),
        None => (EXACT_DEPENDENCY_SOURCE.to_owned(), None),
    };
    let scratch = TemporaryDirectory::new("ir837-exact-only");
    let manifest = format!(
        "[package]\nname = \"ir837-caller-text\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
         [dependencies]\nfilament-exact = {{ {dependency} }}\n\n[workspace]\n"
    );
    write_manifest(&scratch.path, &manifest);
    fs::write(scratch.path.join("src/lib.rs"), "").expect("initialize the scratch library");
    let metadata = resolve_seeded_lock_with_git_source(&scratch.path, expected_source.as_deref());
    let packages = metadata["packages"].as_array().expect("metadata packages");
    let mut exact = packages
        .iter()
        .filter(|package| package["name"] == "filament-exact");
    let source = exact.next().expect("one Exact source")["source"]
        .as_str()
        .expect("Exact was resolved from Git");
    assert!(
        exact.next().is_none(),
        "scratch resolved more than one Exact"
    );
    assert!(
        source.starts_with(&format!("git+{git}?")),
        "unexpected Exact source {source}"
    );
    if let Some(expected) = expected_source {
        assert_eq!(
            source, expected,
            "scratch did not resolve the requested Exact commit"
        );
    }
    assert!(
        !packages.iter().any(|package| {
            matches!(
                package["name"].as_str(),
                Some("filament-contract-runtime" | "filament-semantic-value")
            )
        }),
        "caller Text scratch dependency graph includes Runtime or Semantic Value"
    );
    eprintln!("TC-050 scratch Exact source {source}");
    scratch
}

#[test]
#[trace("TC-050")]
fn tc_050_resolves_exact_only_scratch_lock() {
    let _scratch = caller_text_exact_scratch();
}

#[test]
#[ignore = "requires installed Kani and the Exact bounded UTF-8 constructor"]
#[trace("TC-050", "FR-035-AC-4", "FR-035-AC-5", "FR-017-AC-26")]
fn tc_050_installed_kani_proves_caller_text_and_falsifies_widened_admission() {
    let install = KaniInstallation::discover().expect("cargo-kani is installed");
    let cancel = filament_exact::Cancel::new();
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir837-kani-target");
    let scratch = caller_text_exact_scratch();
    let root = &scratch.path;
    let run = |harness: &CallerTextHarness| {
        fs::write(root.join("src/lib.rs"), &harness.rust().contents).unwrap();
        let evidence = execute_kani_obligation(&KaniExecutionRequest {
            cancel: &cancel,
            installation: &install,
            harness: harness.into(),
            crate_directory: root,
            target_directory: &target,
            home_directory: None,
        })
        .unwrap_or_else(|refusal| panic!("{}: {refusal}", harness.identity().harness_path));
        assert_eq!(evidence.caller_text.as_ref(), Some(harness.identity()));
        assert_eq!(
            evidence.selected_harness_path.as_deref(),
            Some(harness.identity().harness_path.as_str())
        );
        assert_eq!(evidence.kind, None);
        evidence
    };
    let generate = |profile, minimum, maximum| {
        let text_type = TextType::new(minimum, maximum, profile).unwrap();
        generate_caller_text_kani_harness(text_type, CALLER_TEXT_PAYLOAD_CLASS).unwrap()
    };

    let mut failures = Vec::new();
    let mut check = |phase, harness: &CallerTextHarness, expected: fn(&KaniRunOutcome) -> bool| {
        let evidence = run(harness);
        let identity = &harness.identity().harness_path;
        eprintln!(
            "TC-050 {phase} {identity}: {:?}; memory {:?}; tools {:?}",
            evidence.outcome, evidence.memory, evidence.tool_versions
        );
        if !expected(&evidence.outcome) {
            failures.push(format!("{phase} {identity}: {:?}", evidence.outcome));
        }
    };
    for profile in TextProfile::ALL {
        for (minimum, maximum) in [(0, 8), (1, 1)] {
            let harness = generate(profile, minimum, maximum);
            check("baseline", &harness, |outcome| {
                *outcome == KaniRunOutcome::Verified
            });
        }
    }

    let mutant = generate(TextProfile::Nfc, 1, 1).wrong_admission_for_test();
    check("mutant", &mutant, |outcome| {
        matches!(outcome, KaniRunOutcome::Falsified { counterexample }
            if counterexample.contains(CALLER_TEXT_ASSERTION))
    });
    let restored = generate(TextProfile::Nfc, 1, 1);
    assert_eq!(restored.identity(), mutant.identity());
    check("restored", &restored, |outcome| {
        *outcome == KaniRunOutcome::Verified
    });
    assert!(
        failures.is_empty(),
        "TC-050 failures: {}",
        failures.join("\n")
    );
}
