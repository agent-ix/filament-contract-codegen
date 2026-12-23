// SPDX-License-Identifier: AGPL-3.0-or-later
//! Authentic FSL inputs exercise the single generation entry and dedicated method execution.
mod support;
use filament_contract_codegen::*;
use fsl_replay::SnapshotValue;
use ix_trace_rs::trace;
use serde_json::json;
use support::*;

#[trace("FR-015-AC-174", "FR-048-AC-2")]
#[test]
fn identical_linked_methods_in_different_user_crates_refuse_at_generation() {
    let mut doc = document();
    let operations = doc["types"][1]["operations"].as_array_mut().unwrap();
    operations[0]["params"][0]["typeRef"] = json!("ix://filament/native/Boolean");
    operations[0]["returns"] = operations[1]["returns"].clone();
    let fixture = fixture(&doc, "separate-user-crates", "self.n <= 3", &["self.n < 2"]);
    let user = crate::scratch_crate::TemporaryDirectory::new("ir1666-separate-users");
    let create = |name: &str| {
        let directory = user.path.join(name);
        std::fs::create_dir_all(directory.join("src")).unwrap();
        std::fs::write(
            directory.join("Cargo.toml"),
            format!("[package]\nname = '{name}'\nversion = '0.0.0'\n"),
        )
        .unwrap();
        std::fs::write(directory.join("src/lib.rs"), "pub struct Node { pub n: i64, pub flag: bool, pub aux: i64 }\nimpl Node { pub fn update(&mut self, value: bool) -> bool { self.flag = value; value } }").unwrap();
        directory
    };
    let first = create("first");
    let second = create("second");
    let source = format!(
        r#"{}
post LinkedIdle using v on M::Node::idle {{ self.n >= 0 }}
post LinkedNudge using v on M::Node::nudge {{ self.n >= 0 }}
abstraction LinkedOperations using v {{
    type M::Node to "Node" {{ n to "n" means Int[0, 3]; flag to "flag"; aux to "aux" means Int[0, 3]; }};
    population M::nodes to "nodes";
    operation M::Node::idle to "Node::update" receiver "self" (enabled to "value" means Boolean);
    operation M::Node::nudge to "Node::update" receiver "self" (delta to "value" means Boolean);
}}
"#,
        fixture.source
    );
    let linked = export_link::export_from_source(
        fsl_replay::SourceIdentity::new("agent-ix", "separate-user-crates.native"),
        &fixture.name,
        &source,
        &fixture.document,
        &["LinkedIdle", "LinkedNudge"],
        &first,
    );
    let mut bindings = [
        ConstrainedOperationBinding {
            declaring_node: &fixture.context,
            name: "idle",
            link: linked[0].as_link(),
        },
        ConstrainedOperationBinding {
            declaring_node: &fixture.context,
            name: "nudge",
            link: linked[1].as_link(),
        },
    ];
    let initial = initial(0);
    assert!(emit_method(&request(&fixture, &initial, &bindings)).is_ok());
    bindings[1].link.user_crate = &second;
    let refusal = emit_method(&request(&fixture, &initial, &bindings)).unwrap_err();
    let ConstrainedMethodRefusal::RuleFunction { source } = refusal else {
        panic!("{refusal:?}")
    };
    assert_eq!(
        serde_json::to_value(source.code).unwrap(),
        "different_user_crate"
    );
    assert_eq!(source.element, "nudge");
}
#[trace("TC-062", "FR-048-AC-1", "FR-048-AC-2")]
#[test]
fn authentic_method_selection_is_exact_and_deterministic() {
    let f = fixture(
        &document(),
        "constrained-selection",
        "self.n <= 3",
        &["self.n < 2", "self.n < 3"],
    );
    assert_eq!(f.constraints.len(), 2);
    let initial = initial(0);
    let bindings = bindings(&f);
    let mut request = request(&f, &initial, &bindings);
    let a = emit_method(&request).unwrap();
    let again = emit_method(&request).unwrap();
    assert_eq!(a.identity(), again.identity());
    assert_eq!(a.rust(), again.rust());
    request.constraint.as_mut().unwrap().clause = &f.constraints[1];
    let b = emit_method(&request).unwrap();
    assert_eq!(a.identity().obligation, b.identity().obligation);
    assert_ne!(a.identity(), b.identity());
    assert_ne!(a.rust().path, b.rust().path);
    request.constraint = None;
    let ordinary = emit_method(&request).unwrap();
    assert_eq!(ordinary.identity().obligation, a.identity().obligation);
    assert_ne!(ordinary.identity(), a.identity());
    assert_ne!(ordinary.identity(), b.identity());
    assert_eq!(ordinary.rust().contents.matches("kani::cover!").count(), 1);
    request.constraint = Some(ConstrainedClauseSelection {
        package: &f.package,
        clause: &f.constraints[1],
    });

    request.constraint.as_mut().unwrap().clause = &f.safety;
    assert_eq!(
        emit_method(&request).unwrap_err(),
        ConstrainedMethodRefusal::NotConstraint
    );
    let mut missing = f.constraints[0].clone();
    missing.ordinal += 100;
    request.constraint.as_mut().unwrap().clause = &missing;
    assert_eq!(
        emit_method(&request).unwrap_err(),
        ConstrainedMethodRefusal::MissingConstraint
    );
    request.constraint.as_mut().unwrap().clause = &f.constraints[0];
    request.context = &f.safety;
    assert_eq!(
        emit_method(&request).unwrap_err(),
        ConstrainedMethodRefusal::WrongContext
    );
    let foreign = fixture(
        &document(),
        "constrained-foreign",
        "self.n <= 3",
        &["self.n < 2"],
    );
    request.context = &f.context;
    request.constraint = Some(ConstrainedClauseSelection {
        package: &foreign.package,
        clause: &foreign.constraints[0],
    });
    assert_eq!(
        emit_method(&request).unwrap_err(),
        ConstrainedMethodRefusal::WrongPackage
    );
}

#[trace("FR-833-AC-29")]
#[test]
fn constrained_method_request_preserves_explicit_and_default_unwind() {
    use filament_contract_codegen::kani::abi::KaniUnwind;

    let f = fixture(
        &document(),
        "constrained-unwind-policy",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let mut request = request(&f, &initial, &bindings);

    let explicit = emit_method_with_policy(&request, KaniUnwind::Explicit(8)).unwrap();
    assert_eq!(explicit.identity().unwind, KaniUnwind::Explicit(8));
    assert!(
        explicit
            .identity()
            .options
            .windows(2)
            .any(|pair| pair == ["--unwind", "8"])
    );

    request.maximum_steps = 8;
    assert_eq!(
        emit_method_with_policy(&request, KaniUnwind::Explicit(8)).unwrap_err(),
        ConstrainedMethodRefusal::Provision,
        "an explicit unwind must still exceed the finite transition horizon"
    );

    let default = emit_method_with_policy(&request, KaniUnwind::ToolchainDefault).unwrap();
    assert_eq!(default.identity().unwind, KaniUnwind::ToolchainDefault);
    assert_eq!(default.identity().maximum_steps, 8);
    assert!(
        !default
            .identity()
            .options
            .iter()
            .any(|argument| { argument == "--unwind" || argument == "--default-unwind" })
    );
    assert_eq!(
        serde_json::to_value(default.identity()).unwrap()["unwind"],
        serde_json::json!("toolchain_default")
    );
}

#[trace("TC-062", "FR-048-AC-2")]
#[test]
fn caller_value_occurrence_limit_is_bound_into_method_identity_and_evaluator() {
    let f = fixture(
        &document(),
        "constrained-projection-limits",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let mut low_request = request(&f, &initial, &bindings);
    low_request.evaluator_limits.value_occurrences = 17;
    let mut high_request = request(&f, &initial, &bindings);
    high_request.evaluator_limits.value_occurrences = 29;

    let low = emit_method(&low_request).unwrap();
    let high = emit_method(&high_request).unwrap();

    assert_ne!(low.identity(), high.identity());
    assert_ne!(low.identity().module_symbol, high.identity().module_symbol);
    assert_eq!(low.identity().evaluator_limits[7], 17);
    assert_eq!(high.identity().evaluator_limits[7], 29);
    assert_eq!(
        serde_json::to_value(low.identity()).unwrap()["evaluator_limits"][7],
        "17"
    );
    assert_eq!(
        serde_json::to_value(high.identity()).unwrap()["evaluator_limits"][7],
        "29"
    );
    assert!(low.rust().contents.contains("value_occurrences: 17u64"));
    assert!(high.rust().contents.contains("value_occurrences: 29u64"));
}

#[trace("TC-062", "FR-048-AC-1", "FR-048-AC-11")]
#[test]
fn complete_census_retains_unread_fields_and_uncalled_operations() {
    let f = fixture(
        &document(),
        "constrained-census",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let request = request(&f, &initial, &bindings);
    let method = emit_method(&request).unwrap();
    assert_eq!(
        method
            .identity()
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
        ["n", "flag", "aux"]
    );
    assert_eq!(
        method
            .identity()
            .operations
            .iter()
            .map(|operation| operation.name.as_str())
            .collect::<Vec<_>>(),
        ["idle", "nudge"]
    );
    assert_eq!(method.identity().operations[0].parameters[0].0, "enabled");
    assert_eq!(
        method.identity().operations[0].parameters[0].1.bounds,
        SymbolicBounds::Boolean
    );
    assert_eq!(
        method.identity().operations[0]
            .result
            .as_ref()
            .map(|domain| &domain.bounds),
        Some(&SymbolicBounds::Boolean)
    );
    let mut incomplete = request;
    incomplete.operations = &bindings[..1];
    assert_eq!(
        emit_method(&incomplete).unwrap_err(),
        ConstrainedMethodRefusal::OperationBindings
    );
    let mut missing = initial.clone();
    missing.remove("aux");
    incomplete.initial = &missing;
    assert_eq!(
        emit_method(&incomplete).unwrap_err(),
        ConstrainedMethodRefusal::InitialState
    );
    let mut invalid = initial.clone();
    invalid.insert("n".into(), SnapshotValue::integer("4"));
    incomplete.initial = &invalid;
    assert_eq!(
        emit_method(&incomplete).unwrap_err(),
        ConstrainedMethodRefusal::InitialState
    );
}

/// The generated method matches the native oracle's thin result: a completed `false` is the
/// boundary, a completed `true` continues, and every stop is a panic that is neither a boundary
/// nor a Boolean assumption.
#[trace("TC-062", "FR-048-AC-3", "FR-048-AC-6", "FR-015-AC-150")]
#[test]
fn native_conditions_stop_the_method_without_becoming_a_boundary() {
    let f = fixture(
        &document(),
        "constrained-native-arms",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let method = emit_method(&request(&f, &initial, &bindings)).unwrap();
    let text = &method.rust().contents;
    assert!(text.contains("Ok(false) => { boundary = true; break; },\nOk(true) => {},"));
    for stop in [
        "Undefined",
        "IntegerOutOfDomain | constraint::ClauseStop::Refused",
        "Incomplete",
    ] {
        assert!(
            text.contains(&format!("Err(constraint::ClauseStop::{stop})")),
            "{stop}"
        );
    }
    assert!(
        text.contains(
            "Err(safety::ClauseStop::Undefined) => panic!(\"undefined safety evaluation\")"
        )
    );
    assert!(!text.contains("filament_exact::Outcome::Completed(false)"));
}

#[trace("TC-062", "FR-048-AC-9")]
#[test]
fn ordinary_execution_cannot_publish_a_constrained_success() {
    let f = fixture(
        &document(),
        "constrained-route",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let method = emit_method(&request(&f, &initial, &bindings)).unwrap();
    let installation = KaniInstallation::new("absent-no-spawn");
    let cancel = filament_exact::Cancel::new();
    let execution = KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: KaniExecutableHarness::Constrained(&method),
        crate_directory: std::path::Path::new("absent"),
        target_directory: std::path::Path::new("absent-target"),
        home_directory: None,
    };
    assert!(matches!(
        execute_kani_obligation(&execution),
        Err(KaniExecutionRefusal::WrongMethodExecutionRoute)
    ));
    assert!(matches!(
        execute_kani_obligations(&[execution]),
        Err(KaniExecutionRefusal::WrongMethodExecutionRoute)
    ));
}

#[trace("TC-062", "FR-048-AC-10")]
#[test]
fn fsl_owner_evaluates_the_complete_small_state_domain() {
    let f = fixture(
        &document(),
        "constrained-owner-domain",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let provisions = request(&f, &initial, &bindings);
    for n in 0..=3 {
        for flag in [false, true] {
            for aux in 0..=3 {
                assert!(matches!(
                    owner_evaluation(&f, "Safe", n, flag, aux, provisions.evaluator_limits),
                    fsl_replay::ClauseEvaluation::Completed(true)
                ));
                assert!(
                    matches!(owner_evaluation(&f,"Limit0",n,flag,aux,provisions.evaluator_limits),fsl_replay::ClauseEvaluation::Completed(value) if value==(n<2))
                );
            }
        }
    }
}

#[trace(
    "TC-062",
    "FR-048-AC-3",
    "FR-048-AC-4",
    "FR-048-AC-5",
    "FR-048-AC-8",
    "FR-048-AC-9",
    "FR-048-AC-10"
)]
#[test]
#[ignore = "installed bounded Kani lane; explicit 4 GiB per control, never the parked 16 GiB proof"]
fn installed_small_method_controls_retain_boundary_safety_and_no_boundary_success() {
    for (name, safety, constraint, initial_n, observation_n, status) in [
        (
            "healthy-boundary",
            "true",
            "self.flag",
            0,
            0,
            ConstrainedMethodStatus::ConstraintReached,
        ),
        (
            "healthy-no-boundary",
            "true",
            "true",
            0,
            0,
            ConstrainedMethodStatus::BoundedSuccess,
        ),
        (
            "later-boundary-violation",
            "self.flag",
            "self.flag",
            0,
            0,
            ConstrainedMethodStatus::Falsified,
        ),
        (
            "initial-boundary-violation",
            "self.flag",
            "self.flag",
            1,
            0,
            ConstrainedMethodStatus::Falsified,
        ),
    ] {
        let mut document = document();
        document["types"][0]["constraints"][1]["operands"]["value"] = json!("1");
        let f = fixture(&document, name, safety, &[constraint]);
        let mut initial = initial(0);
        initial.insert("flag".into(), SnapshotValue::boolean(initial_n == 0));
        let bindings = bindings(&f);
        let mut provisions = request(&f, &initial, &bindings);
        provisions.maximum_steps = 1;
        let bounds = filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        generate_v2_clause_native_oracle(&f.package, &f.safety, &bounds, &storage)
            .expect("native safety condition");
        generate_v2_clause_native_oracle(&f.package, &f.constraints[0], &bounds, &storage)
            .expect("native constraint condition");
        let method = emit_method_with_unwind(&provisions, 3).unwrap();
        // Independently evaluate every state in this admitted domain, including every
        // possible initial/successor/boundary state of either complete-census operation.
        for n in 0..=1 {
            for flag in [false, true] {
                for aux in 0..=1 {
                    for (function, expression) in [("Safe", safety), ("Limit0", constraint)] {
                        let original = owner_evaluation(
                            &f,
                            function,
                            n,
                            flag,
                            aux,
                            provisions.evaluator_limits,
                        );
                        assert!(
                            matches!(original, fsl_replay::ClauseEvaluation::Completed(value) if value == (expression == "true" || flag)),
                            "{name}: {function} at ({n},{flag},{aux})"
                        );
                    }
                }
            }
        }
        let evidence = run_installed(&method);
        let safety = owner_evaluation(
            &f,
            "Safe",
            observation_n,
            false,
            i64::from(initial_n == 0),
            provisions.evaluator_limits,
        );
        let constraint = owner_evaluation(
            &f,
            "Limit0",
            observation_n,
            false,
            i64::from(initial_n == 0),
            provisions.evaluator_limits,
        );
        let observation = ConstrainedOwnerObservation {
            method: method.identity(),
            safety: Ok(&safety),
            constraint: if status == ConstrainedMethodStatus::Falsified {
                None
            } else {
                Some(Ok(&constraint))
            },
            playback: evidence.playback(),
        };
        let result = classify_constrained_method(&evidence, &observation).unwrap_or_else(|error| {
            panic!(
                "{name}: {error}; {}",
                serde_json::to_string(&evidence).unwrap()
            )
        });
        assert_eq!(result.status(), status, "{name}");
        if status == ConstrainedMethodStatus::Falsified {
            assert!(
                evidence.playback().is_some(),
                "{name}: actual backend playback"
            );
            assert_eq!(
                constrained_terminal_value(&result, None).unwrap_err(),
                ConstrainedBindingRefusal::MissingReplay
            );
            assert_eq!(
                constrained_terminal_value(
                    &result,
                    Some(ConstrainedReplaySettlement {
                        method: method.identity(),
                        settlement: ReplaySettlement::Reproduced
                    })
                )
                .unwrap_err(),
                ConstrainedBindingRefusal::UnsupportedTerminalRepresentation
            );
        } else {
            assert_eq!(
                result.boundary(),
                Some(if status == ConstrainedMethodStatus::ConstraintReached {
                    ConstraintBoundary::Reached
                } else {
                    ConstraintBoundary::NotReached
                })
            );
            assert_eq!(
                constrained_terminal_value(&result, None).unwrap_err(),
                ConstrainedBindingRefusal::UnsupportedTerminalRepresentation
            );
            assert_eq!(
                constrained_terminal_value(
                    &result,
                    Some(ConstrainedReplaySettlement {
                        method: method.identity(),
                        settlement: ReplaySettlement::Reproduced
                    })
                )
                .unwrap_err(),
                ConstrainedBindingRefusal::UnexpectedReplay
            );
        }
        println!(
            "CONTROL {name}: {:?} {:?}",
            result.status(),
            result.boundary()
        );
    }
}

#[trace("TC-062", "FR-048-AC-1", "FR-048-AC-6", "FR-048-AC-11")]
#[test]
fn boolean_and_partial_conditions_use_the_owner_oracle_and_unbounded_domains_refuse() {
    for condition in ["self.flag", "true", "false", "self.n mod self.aux = 0"] {
        let f = fixture(
            &nonzero_aux_document(),
            "constrained-conditions",
            "self.n <= 3",
            &[condition],
        );
        let initial = initial_positive_aux(0);
        let bindings = bindings(&f);
        let request = request(&f, &initial, &bindings);
        let method = emit_method(&request).expect("Boolean and partial integer owner conditions");
        if condition == "self.n mod self.aux = 0" {
            assert!(
                method
                    .rust()
                    .contents
                    .contains("undefined constraint evaluation")
            );
        }
        // FSL's owner evaluator at `n = 1`, `aux = 2`: `1 mod 2 = 0` is false, so a constant-true
        // owner would fail here. A zero `aux` is outside the `Positive` type, so the owner's
        // `Undefined` is not reachable from FSL source: FSL refuses an unproved-nonzero divisor at
        // compile time (see the lib conversion test).
        let outcome = owner_evaluation(&f, "Limit0", 1, false, 2, request.evaluator_limits);
        let expected = condition == "true";
        assert!(
            matches!(outcome, fsl_replay::ClauseEvaluation::Completed(value) if value == expected),
            "{condition}: {outcome:?}"
        );
        if condition == "self.n mod self.aux = 0" {
            // CG's own rendering: the modulo takes the left operand, then the right, then the
            // domain, so an operand swap fails here.
            assert!(
                method
                    .rust()
                    .contents
                    .contains("rt::modulo(left, right, &domain, bounds, storage)")
            );
        }
    }
    for slot in ["unread-field", "uncalled-parameter", "uncalled-result"] {
        let mut doc = document();
        match slot {
            "unread-field" => {
                doc["types"][1]["fields"][2]["typeRef"] = json!("ix://filament/native/Integer")
            }
            "uncalled-parameter" => {
                doc["types"][1]["operations"][0]["params"][0]["typeRef"] =
                    json!("ix://filament/native/Integer")
            }
            "uncalled-result" => {
                doc["types"][1]["operations"][1]["returns"]["typeRef"] =
                    json!("ix://filament/native/Integer")
            }
            _ => unreachable!(),
        }
        let f = fixture(
            &doc,
            "constrained-unbounded",
            "self.n <= 3",
            &["self.n < 2"],
        );
        let initial = initial(0);
        let bindings = bindings(&f);
        assert_eq!(
            emit_method(&request(&f, &initial, &bindings)).unwrap_err(),
            ConstrainedMethodRefusal::UnsupportedDomain,
            "{slot}"
        );
    }
}

#[trace("TC-062", "FR-048-AC-1", "FR-048-AC-2", "FR-048-AC-8")]
#[test]
fn equivalent_package_instances_cannot_mix_handles_and_census_refusal_retains_owner_payload() {
    let a = fixture(
        &document(),
        "constrained-instance",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let b = fixture(
        &document(),
        "constrained-instance",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings_a = bindings(&a);
    let bindings_b = bindings(&b);
    let mut request_a = request(&a, &initial, &bindings_a);
    let request_b = request(&b, &initial, &bindings_b);
    assert_eq!(
        emit_method(&request_a).unwrap().identity(),
        emit_method(&request_b).unwrap().identity()
    );
    request_a.constraint = request_b.constraint;
    assert_eq!(
        emit_method(&request_a).unwrap_err(),
        ConstrainedMethodRefusal::WrongPackage
    );
    request_a.constraint = request(&a, &initial, &bindings_a).constraint;
}

fn run_installed(method: &KaniConstrainedMethodHarness) -> ConstrainedBackendEvidence {
    let scratch = crate::scratch_crate::TemporaryDirectory::new("constrained-method-installed");
    std::fs::create_dir_all(scratch.path.as_path().join("src")).unwrap();
    std::fs::create_dir_all(scratch.path.as_path().join(".cargo")).unwrap();
    crate::scratch_crate::write_manifest(
        scratch.path.as_path(),
        &format!(
            "[package]\nname=\"constrained_method_control\"\nversion=\"0.0.0\"\nedition=\"2021\"\n[workspace]\n[dependencies]\nfilament-exact={{{}}}\nfilament-contract-runtime={{{},features=[\"exact\"]}}\n",
            filament_contract_codegen::EXACT_DEPENDENCY_SOURCE,
            filament_contract_codegen::RUNTIME_DEPENDENCY_SOURCE
        ),
    );
    std::fs::write(
        scratch.path.as_path().join(".cargo/config.toml"),
        "[build]\njobs=2\n",
    )
    .unwrap();
    std::fs::write(
        scratch.path.as_path().join("src/lib.rs"),
        format!(
            "#![allow(dead_code)]\nextern crate self as filament_user_crate;\n{}\n{SUBJECT}",
            method.rust().contents
        ),
    )
    .unwrap();
    let installation = KaniInstallation::discover().expect("installed bounded Kani");
    let cancel = filament_exact::Cancel::new();
    let target =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/constrained-method-backend");
    let evidence = execute_constrained_method(&KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: KaniExecutableHarness::Constrained(method),
        crate_directory: scratch.path.as_path(),
        target_directory: &target,
        home_directory: None,
    })
    .unwrap_or_else(|error| panic!("bounded constrained execution refused: {error}"));
    println!("BACKEND {}", serde_json::to_string(&evidence).unwrap());
    evidence
}

const SUBJECT: &str = include_str!("constrained_method/user_crate/src/lib.rs");

#[trace("TC-062", "FR-048-AC-1")]
#[test]
fn structurally_identical_constraint_occurrences_require_an_explicit_selection() {
    let f = fixture(
        &document(),
        "constrained-ambiguous",
        "self.n <= 3",
        &["self.n < 2", "self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    assert_eq!(
        f.constraints.len(),
        1,
        "canonical interning retains both occurrences on one node"
    );
    assert_eq!(
        emit_method(&request(&f, &initial, &bindings)).unwrap_err(),
        ConstrainedMethodRefusal::AmbiguousConstraint
    );
}

pub(crate) fn guard_sources() -> Vec<(&'static str, String)> {
    let f = fixture(
        &document(),
        "constrained-cover-audit",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = initial(0);
    let bindings = bindings(&f);
    let mut request = request(&f, &initial, &bindings);
    let constrained = emit_method(&request).unwrap().rust().contents.clone();
    request.constraint = None;
    let unconstrained = emit_method(&request).unwrap().rust().contents.clone();
    vec![
        ("constrained method", constrained),
        ("unconstrained method", unconstrained),
    ]
}

#[trace("TC-062", "FR-048-AC-11")]
#[test]
fn a_standalone_collection_constraint_remains_unsupported_without_a_harness() {
    let mut doc = document();
    let mut field = doc["types"][1]["fields"][2].clone();
    field["name"] = json!("items");
    field["identity"] = json!(format!("{OBJECT}/items"));
    field["multiplicity"] = json!({"lower":0,"upper":3,"ordered":true,"unique":false});
    doc["types"][1]["fields"]
        .as_array_mut()
        .unwrap()
        .push(field);
    let bytes = filament_canonical::to_vec(&doc, filament_canonical::Limits::new(1 << 20)).unwrap();
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.model.complete/v1\";\nmodel M = \"{MODEL}\";\ninvariant Safe using v on M::Node at current {{ self.n <= 3 }}\nconstraint Limit using v on M::Node at current {{ forall(item in self.items: item >= 0) }}\n"
    );
    let f = fixture_source(bytes, "constrained-standalone-collection", source);
    let quantifier = f.package.resolved_graph().nodes.iter().find(|node| matches!(f.package.term(&node.node_id),Some(filament_contract_model::CheckedTerm::Application {operation,..}) if operation.identity()==Some("filament.op.collection.forall"))).expect("FSL emitted forall");
    let items = [ObligationItem::CollectionClaim {
        package: &f.package,
        function_id: &f.constraints[0],
        node_id: &quantifier.node_id,
    }];
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: proof_ceilings(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(8),
            items: &items,
        },
    )
    .unwrap();
    let KaniObligationOutcome::Emitted {
        records,
        collection_harnesses,
        constrained_harnesses,
        ..
    } = outcome
    else {
        panic!("per-item typed unsupported")
    };
    assert!(collection_harnesses.is_empty());
    assert!(constrained_harnesses.is_empty());
    assert!(matches!(
        records[0].disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::CollectionClaimNotRendered {
                reason: CollectionUnsupportedReason::UnsupportedClaimShape,
                ..
            }
        }
    ));
}

#[trace("TC-062", "FR-048-AC-2", "FR-048-AC-8")]
#[test]
fn same_named_general_clause_bodies_and_preconditions_cannot_reuse_a_method() {
    for changed in ["safety", "constraint", "precondition"] {
        let make = |constant: u8| {
            let safety = if changed == "safety" {
                format!("self.n mod self.aux = {constant}")
            } else {
                "self.n <= 3".into()
            };
            let constraint = if changed == "constraint" {
                format!("self.n mod self.aux = {constant}")
            } else {
                "self.n < 2".into()
            };
            let precondition = if changed == "precondition" {
                format!("delta mod self.aux = {constant}")
            } else {
                "delta >= 0".into()
            };
            let source = format!(
                "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.model.complete/v1\";\nmodel M = \"{MODEL}\";\ninvariant Safe using v on M::Node at current {{ {safety} }}\nconstraint Limit0 using v on M::Node at current {{ {constraint} }}\npre Ready using v on M::Node::nudge {{ {precondition} }}\n"
            );
            let bytes = filament_canonical::to_vec(
                &nonzero_aux_document(),
                filament_canonical::Limits::new(1 << 20),
            )
            .unwrap();
            fixture_source(bytes, "same-labelled-general-body", source)
        };
        let a = make(0);
        let b = make(1);
        // Clause identity is content-derived and position-independent: the clause whose body
        // changed takes another identity; a clause with the same body keeps its own.
        let same = |x: &filament_contract_model::CheckedNodeId,
                    y: &filament_contract_model::CheckedNodeId| {
            // The node id carries graph row positions; the structural key is the identity.
            a.package.structural_key(x) == b.package.structural_key(y)
        };
        assert_eq!(
            same(&a.safety, &b.safety),
            changed != "safety",
            "{changed}: safety identity follows its body content"
        );
        assert_eq!(
            same(&a.constraints[0], &b.constraints[0]),
            changed != "constraint",
            "{changed}: constraint identity follows its body content"
        );
        let initial = initial_positive_aux(0);
        let bindings_a = bindings(&a);
        let bindings_b = bindings(&b);
        let request_a = request(&a, &initial, &bindings_a);
        let request_b = request(&b, &initial, &bindings_b);
        let method_a = emit_method(&request_a).unwrap();
        let method_b = emit_method(&request_b).unwrap();
        let legacy = |method: &ConstrainedMethodIdentity| {
            let mut value = serde_json::to_value(method).unwrap();
            let object = value.as_object_mut().unwrap();
            object.remove("oracle_contents");
            object.insert("module_symbol".into(), json!(""));
            object.insert("options".into(), json!([]));
            // Both vectors name the digest-derived module symbol, as `options` does.
            object.insert("witness_options".into(), json!([]));
            value
        };
        // Clause node ids carry graph row positions, so a changed body that shifts rows also
        // changes the bare id preimage; only the precondition body keeps it equal. The preimage is the
        // method identity serialized as the generator defines it, which holds the raw node ids (not
        // the structural keys), so this assertion cannot be made position-independent.
        assert_eq!(
            legacy(method_a.identity()) == legacy(method_b.identity()),
            changed == "precondition",
            "{changed}: the id-only preimage binds content only through row positions"
        );
        assert_ne!(
            method_a.identity().oracle_contents,
            method_b.identity().oracle_contents,
            "{changed}"
        );
        assert_ne!(
            method_a.identity().module_symbol,
            method_b.identity().module_symbol,
            "{changed}"
        );
        assert_ne!(method_a.rust().path, method_b.rust().path, "{changed}");
        assert!(
            method_a
                .identity()
                .oracles
                .iter()
                .any(|(_, native)| native.is_none()),
            "{changed}: genuine general owner fallback"
        );
    }
}
