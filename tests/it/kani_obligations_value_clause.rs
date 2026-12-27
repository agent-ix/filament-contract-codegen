//! Authored value-clause generation, nonvacuity controls and installed Kani verdicts.

use std::{fs, num::NonZeroU64, path::PathBuf, time::Duration};

use filament_contract_codegen::{
    execute_kani_concrete_playback,
    kani::{
        generate::checked_rule::{
            CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, SelectedCheckedRule,
        },
        identity::{SymbolicArgumentBounds, SymbolicBounds, V2_VALUE_CLAUSE_ASSERTION_MESSAGE},
    },
    negotiate_kani_obligations,
    replay::{
        compile_package, CompileRequest, CompileUnit, DependencyInput, ReplayLimits, StageLimits,
    },
    InvalidObligationItem, KaniConcretePlayback, KaniConcretePlaybackOutcome, KaniExecutionRequest,
    KaniInstallation, KaniObligationOutcome, KaniObligationRequest, KaniRunOutcome,
    KaniV2ClauseObligationHarness, ObligationDisposition, ObligationKind, ProofCeilings,
    RequirementOccurrence, UnsupportedObligation,
};
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrenceRole, CheckedPackageEvidence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedPackageV2BudgetedReadResult,
};
use fsl_foundation::SourceIdentity;
use fsl_package::ObligationIdentity;
use ix_trace_rs::trace;

use super::kani_obligations_v2_clause_controls::{
    append_inside_module, assert_two_phase_falsified, host_source, run_installed, ScratchCrate,
    HOST_KANI,
};
use filament_contract_codegen::kani::generate::outcome::V2ClauseControlReason;

const SOURCE_HEADER: &str = r#"
language "ix:native" edition "1-draft";
profile v = "filament.value.complete/v1";
"#;
const LIMITS: ProofCeilings = ProofCeilings {
    memory_bytes: NonZeroU64::new(14 * 1024 * 1024 * 1024).unwrap(),
    wall_clock: Duration::from_secs(600),
};
const TRUE: &str = "function Growth using v(n: Int[0, 255]): Boolean pure { n + 1 > n }";
const BROKEN: &str = "function Growth using v(n: Int[0, 255]): Boolean pure { n + 1 < 256 }";

struct Fixture {
    package: CheckedPackageV2,
    declaration: CheckedNodeId,
    occurrence: RequirementOccurrence,
    obligation: ObligationIdentity,
}

fn fixture(source: &str) -> Fixture {
    let authored = format!("{SOURCE_HEADER}{source}");
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::oracle::function::kani_harness::BODY_VALUE_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        filament_contract_codegen::oracle::function::kani_harness::BODY_STORAGE_BYTES,
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.value_clause_fixture"),
    );
    let compiled = compile_package(
        CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("test", "value-clause.native"),
                package_name: "value-clause".to_owned(),
                path: "value-clause.native",
                bytes: authored.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("compile the authored FSL value clause");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let read = CheckedPackageV2::read_with_budget_bounded(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
        &bounds,
        &storage,
    );
    let CheckedPackageV2BudgetedReadResult::Admitted(package) = read else {
        if let Some(root) = std::env::var_os("IR1773_ADMISSION_EVIDENCE_DIR") {
            let directory = PathBuf::from(root).join("decimal-value-clause");
            fs::create_dir_all(&directory).expect("retain the Decimal admission case");
            fs::write(directory.join("value-clause.native"), &authored)
                .expect("retain original FSL source");
            fs::write(
                directory.join("checked-package.json"),
                compiled.package().bytes(),
            )
            .expect("retain original package bytes");
        }
        panic!("Contract IR refused the emitted value clause: {read:?}");
    };
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "function"
                && node.declaration.as_ref().is_some_and(|decl| {
                    decl.qualified_name
                        .iter()
                        .any(|name| name.as_ref() == "Growth")
                })
        })
        .expect("source declaration")
        .node_id
        .clone();
    let callable_read = package
        .source_callable_bounded(&declaration, &bounds, &storage)
        .expect("read callable");
    let root = &callable_read.callable().expect("source callable").body;
    let entry = package
        .source_map()
        .iter()
        .find(|entry| &entry.node_id == root && entry.role == CheckedOccurrenceRole::Claim)
        .expect("selected claim occurrence");
    let occurrence = RequirementOccurrence {
        node_id: root.clone(),
        role: entry.role.clone(),
        ordinal: entry.ordinal,
    };
    let key = crate::common::v2_claim::resolved_key(&package, root);
    let obligation = ObligationIdentity::new(key, None, 0);
    Fixture {
        package: *package,
        declaration,
        occurrence,
        obligation,
    }
}

impl Fixture {
    fn generate(&self, declaration: &CheckedNodeId) -> KaniObligationOutcome {
        self.generate_with_ceilings(declaration, LIMITS)
    }

    fn generate_with_ceilings(
        &self,
        declaration: &CheckedNodeId,
        ceilings: ProofCeilings,
    ) -> KaniObligationOutcome {
        let rule = SelectedCheckedRule {
            package: &self.package,
            occurrence: &self.occurrence,
            name: "Growth",
            kind: CheckedRuleKind::ValueClause,
        };
        negotiate_kani_obligations(
            crate::generation_context::generation_context!(),
            &KaniObligationRequest {
                items: &[rule.with_inputs(CheckedRuleInputs::ValueClause {
                    declaration,
                    obligation: &self.obligation,
                })],
                unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4),
                ceilings,
            },
        )
        .expect("negotiate the typed Codegen request")
    }

    fn harness(&self) -> KaniV2ClauseObligationHarness {
        let outcome = self.generate(&self.declaration);
        let Some(CheckedRuleHarness::ValueClause(harness)) = outcome.checked_rule_harness(0) else {
            panic!("selected value clause must render: {:?}", outcome.records());
        };
        harness.clone()
    }
}

#[trace("FR-056-AC-10", "TC-070")]
#[test]
#[ignore = "installed full-width Decimal qualification; set IR1773_FULL_WIDTH_DECIMAL"]
fn ir1773_measures_full_width_decimal_multiplication() {
    if std::env::var_os("IR1773_FULL_WIDTH_DECIMAL").is_none() {
        eprintln!("Set IR1773_FULL_WIDTH_DECIMAL to measure the full-width Decimal fixture.");
        return;
    }
    let input = fixture(
        r#"
type Wide = Decimal[-170141183460469231731687303715884105728,170141183460469231731687303715884105727;0,0;exact];
function Growth using v(left: Wide, right: Wide): Boolean pure {
    let product: Wide = convert<Wide>(left * right) in
    (product = 0.0) implies ((left = 0.0) or (right = 0.0))
}
"#,
    );
    let outcome = input.generate_with_ceilings(
        &input.declaration,
        ProofCeilings {
            memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
            wall_clock: Duration::from_secs(300),
        },
    );
    let Some(CheckedRuleHarness::ValueClause(harness)) = outcome.checked_rule_harness(0) else {
        panic!(
            "full-width Decimal did not reach the backend: {:?}",
            outcome.records()[0].disposition
        );
    };
    let scratch = ScratchCrate::new(
        "ir1773-decimal-multiplication",
        &harness.rust.contents,
        None,
    );
    let run = run_installed(&scratch, harness);
    assert!(
        matches!(
            run.evidence.outcome,
            KaniRunOutcome::Verified
                | KaniRunOutcome::Inconclusive {
                    reason: filament_contract_codegen::KaniInconclusiveReason::TimedOut
                        | filament_contract_codegen::KaniInconclusiveReason::MemoryExhausted,
                }
        ),
        "expected a checked proof or a measured stop, got {:?}",
        run.evidence.outcome
    );
}

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1")]
#[test]
fn unused_parameters_keep_their_declared_order_and_full_domains() {
    let input = fixture(
        "function Growth using v(unused: Boolean, n: Int[0, 255], spare: Int[-4, -1]): Boolean pure { n + 1 > n }",
    );
    let harness = input.harness();
    let scope = harness
        .identity
        .value_clause
        .as_ref()
        .expect("value proof scope");
    assert_eq!(harness.identity.kind, ObligationKind::ValueClause);
    assert_eq!(scope.declaration, input.declaration);
    assert_eq!(scope.occurrence, input.occurrence);
    assert_eq!(
        scope.parameters,
        vec![
            SymbolicArgumentBounds {
                identifier: "unused".to_owned(),
                bounds: SymbolicBounds::Boolean
            },
            SymbolicArgumentBounds {
                identifier: "n".to_owned(),
                bounds: SymbolicBounds::Integer {
                    minimum: 0,
                    maximum: 255
                }
            },
            SymbolicArgumentBounds {
                identifier: "spare".to_owned(),
                bounds: SymbolicBounds::Integer {
                    minimum: -4,
                    maximum: -1
                }
            },
        ]
    );
    assert!(harness.identity.subject_path.is_empty());
    assert_eq!(harness.rust.contents.matches("kani::any()").count(), 3);
    let cover = harness
        .rust
        .contents
        .find("kani::cover!(domain_0 && domain_1,")
        .unwrap();
    assert!(cover < harness.rust.contents.find("assert!(clause_holds").unwrap());
    assert!(harness
        .record
        .contents
        .contains("certifies no user Rust implementation"));
}

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1")]
#[test]
fn checked_growth_controls_render_only_the_machine_expression() {
    for source in [TRUE, BROKEN] {
        let harness = fixture(source).harness();
        assert_eq!(harness.identity.arguments[0].minimum, 0);
        assert_eq!(harness.identity.arguments[0].maximum, 255);
        assert!(!harness.rust.contents.contains("filament_exact"));
        assert!(harness
            .rust
            .contents
            .contains(V2_VALUE_CLAUSE_ASSERTION_MESSAGE));
    }
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn a_closed_value_clause_has_one_empty_assignment() {
    let harness = fixture("function Growth using v(): Boolean pure { 1 < 2 }").harness();
    assert!(harness.identity.arguments.is_empty());
    assert!(harness
        .rust
        .contents
        .contains("kani::cover!(matches!((), ()),"));
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn a_different_callable_cannot_bind_the_selected_occurrence() {
    let input = fixture(TRUE);
    let result = input.generate(&input.occurrence.node_id);
    assert!(matches!(
        result.records()[0].disposition,
        ObligationDisposition::InvalidRequest {
            reason: InvalidObligationItem::ValueClauseCallableMismatch
        }
    ));
    assert!(result.checked_rule_harness(0).is_none());
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn a_parameter_outside_the_machine_population_is_refused_without_a_harness() {
    for domain in ["Integer", "Int[0, 9223372036854775808]"] {
        let input = fixture(&format!(
            "function Growth using v(unused: {domain}, n: Int[0, 9]): Boolean pure {{ n <= 9 }}"
        ));
        let result = input.generate(&input.declaration);
        assert!(
            matches!(
                result.records()[0].disposition,
                ObligationDisposition::Unsupported {
                    reason: UnsupportedObligation::V2ValueClauseParameterNotBounded { .. }
                }
            ),
            "{domain}: {:?}",
            result.records()
        );
        assert!(result.checked_rule_harness(0).is_none());
    }
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn value_clause_nonliteral_narrowing_refuses_the_checked_operator() {
    let input = fixture(
        "function Growth using v(n: Int[0,20], m: Int[0,9]): Boolean pure {\n\
            if n <= 9 then let x = convert<Int[0,9]>(n) in x = m else false\n\
        }",
    );
    let outcome = input.generate(&input.declaration);
    assert!(
        matches!(
            &outcome.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseOperatorNotSupported { node_id, operation_identity, .. }
            } if node_id == &input.occurrence.node_id && operation_identity == "filament.op.numeric.narrow"
        ),
        "{:?}",
        outcome.records()
    );
    assert!(outcome.checked_rule_harness(0).is_none());
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn value_clause_cases_keep_member_order_and_refuse_payload_cases_by_name() {
    let input = fixture(
        "union Choice { A, B }\n\
         function Growth using v(k: Choice): Boolean pure { case k { B: false; A: true; } }",
    );
    let harness = input.harness();
    let scope = harness.identity.value_clause.as_ref().unwrap();
    assert_eq!(scope.union_members["k"], ["A", "B"]);
    assert_eq!(
        (
            harness.identity.arguments[0].minimum,
            harness.identity.arguments[0].maximum
        ),
        (0, 1)
    );

    let input = fixture(
        "union Shape { Empty, Circle(Integer) }\n\
         function Growth using v(s: Shape): Boolean pure { case s { Empty: true; Circle(r): r > 0; } }",
    );
    let outcome = input.generate(&input.declaration);
    assert!(
        matches!(
            &outcome.records()[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseControlNotSupported {
                    reason: V2ClauseControlReason::CaseUnionPayloadNotSupported,
                    ..
                }
            }
        ),
        "{:?}",
        outcome.records()
    );
    assert!(outcome.checked_rule_harness(0).is_none());
}

#[trace("TC-030", "FR-019-AC-55")]
#[test]
fn authored_zero_divisor_branch_completes_with_the_rules_result() {
    let input = fixture(
        r#"
        profile law = "filament.value.integer-division.euclidean/v1";
        function Growth using v(n: Int[0, 3]): Boolean pure { if n = 0 then true else (6 div n) > 0 }
    "#,
    );
    let harness = input.harness();
    let probe = r#"
    #[test]
    fn all_division_inputs() {
        for n in 0_i64..=3 {
            kani::concrete_playback_run(vec![n.to_le_bytes().to_vec()], prove_value_clause);
        }
    }
"#;
    let generated = append_inside_module(&harness.rust.contents, probe);
    let lib = format!("{}\n{HOST_KANI}", host_source(&generated));
    let crate_dir = ScratchCrate::new("ir1674-guarded-division", &lib, None);
    let (passed, output) = crate_dir.host_test("all_division_inputs");
    assert!(passed && output.contains("1 passed"), "{output}");
}

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1")]
#[test]
#[ignore = "kani lane: installed Kani control on titan"]
fn installed_kani_proves_and_replays_value_clause_controls() {
    let healthy = fixture(TRUE).harness();
    let scratch = ScratchCrate::new_native("ir1674-growth", &healthy.rust.contents);
    let run = run_installed(&scratch, &healthy);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert_eq!(run.evidence.kind, Some(ObligationKind::ValueClause));
    assert_eq!(run.evidence.value_clause, healthy.identity.value_clause);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));

    let broken = fixture(BROKEN).harness();
    let scratch = ScratchCrate::new_native("ir1674-broken-growth", &broken.rust.contents);
    let run = run_installed(&scratch, &broken);
    assert_eq!(
        assert_two_phase_falsified(&run, &broken, V2_VALUE_CLAUSE_ASSERTION_MESSAGE),
        vec![255]
    );
    let appended = format!(
        r#"
    #[test]
    #[should_panic(expected = {V2_VALUE_CLAUSE_ASSERTION_MESSAGE:?})]
    fn replay_value_clause_255() {{
        kani::concrete_playback_run(vec![255_i64.to_le_bytes().to_vec()], prove_value_clause);
    }}
"#
    );
    fs::write(
        scratch.directory.path.join("src/lib.rs"),
        append_inside_module(&broken.rust.contents, &appended),
    )
    .unwrap();
    let installation = KaniInstallation::discover().expect("installed cargo-kani");
    let test_name = format!("{}::replay_value_clause_255", broken.identity.module_symbol);
    let replay = execute_kani_concrete_playback(
        &KaniExecutionRequest {
            cancel: &filament_exact::Cancel::new(),
            installation: &installation,
            harness: (&broken).into(),
            crate_directory: &scratch.directory.path,
            target_directory: &PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir1674-playback"),
            home_directory: None,
        },
        &KaniConcretePlayback {
            test_name: &test_name,
            appended_test: &appended,
        },
    )
    .expect("concrete playback executes");
    assert!(
        matches!(
            replay,
            KaniConcretePlaybackOutcome::Completed {
                succeeded: true,
                ..
            }
        ),
        "{replay:?}"
    );
    println!("IR1674 concrete playback reproduced the authored clause failure at n=255");
}
