// SPDX-License-Identifier: AGPL-3.0-or-later
//! Host controls for the emitted caller Text oracle.

use filament_contract_codegen::oracle::caller_text::generate_caller_text_oracle;
use filament_exact::{TextProfile, TextType};
use ix_trace_rs::trace;

use crate::kani_obligations_v2_clause_controls::ScratchCrate;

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
