//! Authored value-clause generation, nonvacuity controls and installed Kani verdicts.

use std::{fs, num::NonZeroU64, path::PathBuf, time::Duration};

use filament_contract_codegen::{
    execute_kani_concrete_playback,
    kani::{
        generate::checked_rule::{
            CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind, SelectedCheckedRule,
        },
        identity::{SymbolicArgumentBounds, SymbolicBounds, V2_VALUE_CLAUSE_ASSERTION_MESSAGE},
        output::playback::{
            parse_assertion_playback, Playback, RenderedValue, WitnessDecodeLimits,
        },
    },
    negotiate_kani_obligations,
    replay::{
        compile_package, CompileRequest, CompileUnit, DependencyInput, ReplayLimits, ReplayRefusal,
        StageLimits,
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
use fsl_replay_base::witness::WitnessValue;
use ix_trace_rs::trace;

use super::kani_obligations_v2_clause_controls::{
    append_inside_module, assert_two_phase_structure, host_source, run_installed, ScratchCrate,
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
const FULL_WIDTH_DECIMAL: &str = r#"
type Wide = Decimal[-170141183460469231731687303715884105728,170141183460469231731687303715884105727;0,0;exact];
function Growth using v(left: Wide, right: Wide): Boolean pure {
    let product: Wide = convert<Wide>(left * right) in
    (product = 0.0) implies ((left = 0.0) or (right = 0.0))
}
"#;

struct Fixture {
    package: CheckedPackageV2,
    declaration: CheckedNodeId,
    occurrence: RequirementOccurrence,
    obligation: ObligationIdentity,
}

fn fixture(source: &str) -> Fixture {
    try_fixture(source).expect("compile the authored FSL value clause")
}

fn try_fixture(source: &str) -> Result<Fixture, ReplayRefusal> {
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
    )?;
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let CheckedPackageV2BudgetedReadResult::Admitted(package) =
        CheckedPackageV2::read_with_budget_bounded(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
            &bounds,
            &storage,
        )
    else {
        panic!("Contract IR must admit the emitted value clause");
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
    Ok(Fixture {
        package: *package,
        declaration,
        occurrence,
        obligation,
    })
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

fn harness_in_proof_envelope(input: &Fixture) -> KaniV2ClauseObligationHarness {
    let ceilings = ProofCeilings {
        memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
        wall_clock: Duration::from_secs(300),
    };
    let outcome = input.generate_with_ceilings(&input.declaration, ceilings);
    let Some(CheckedRuleHarness::ValueClause(harness)) = outcome.checked_rule_harness(0) else {
        panic!(
            "checked value clause did not render: {:?}",
            outcome.records()
        );
    };
    let scope = harness
        .identity
        .value_clause
        .as_ref()
        .expect("checked scope");
    assert_eq!(scope.declaration, input.declaration);
    assert_eq!(scope.occurrence, input.occurrence);
    assert_eq!(harness.identity.ceilings, ceilings);
    harness.clone()
}

fn full_width_decimal_harness(input: &Fixture) -> KaniV2ClauseObligationHarness {
    let harness = harness_in_proof_envelope(input);
    let scope = harness.identity.value_clause.as_ref().unwrap();
    assert_eq!(scope.decimal_parameters.len(), 2);
    for (decimal, draws) in scope
        .decimal_parameters
        .iter()
        .zip(harness.identity.arguments.chunks_exact(2))
    {
        assert_eq!(
            decimal.parameter_name,
            input
                .package
                .parameter_declaration(&decimal.parameter)
                .unwrap()
                .name
                .as_ref(),
        );
        assert_eq!(decimal.coefficient_min, i128::MIN.to_string());
        assert_eq!(decimal.coefficient_max, i128::MAX.to_string());
        assert_eq!(decimal.scale, 0);
        assert_eq!(
            decimal.coefficient_words.as_slice(),
            &[draws[0].identifier.clone(), draws[1].identifier.clone()]
        );
    }
    assert_eq!(harness.identity.arguments.len(), 4);
    assert!(harness
        .rust
        .contents
        .contains("rt::DecimalOperation::Multiply"));
    assert!(harness.rust.contents.contains("rt::planned_equality"));
    assert!(harness.rust.contents.contains("let bound_0 ="));
    harness
}

#[trace("FR-060-AC-7")]
#[test]
fn full_width_decimal_let_uses_all_coefficient_words() {
    let input = fixture(FULL_WIDTH_DECIMAL);
    let harness = full_width_decimal_harness(&input);
    let probe = r#"
    #[test]
    fn decimal_coefficient_controls() {
        let bounds = rt::Bounds::new(rt::ValueLimits {
            integer_bits: 1024, decimal_digits: 1024, scale_expansion: 1024,
            text_input_bytes: 1024, text_scalars: 1024, normalized_scalars: 1024,
            unit_edges: 1024, value_occurrences: 1024,
        }, rt::Cancel::new());
        let storage = rt::StorageBudget::new(rt::StorageClass::Workspace, 1024 * 1024);
        let draw = |word| nx::NativeInteger::new(word);
        let call = |left_low, left_high, right_low, right_high| oracle_clause(
            &draw(left_low), &draw(left_high), &draw(right_low), &draw(right_high),
            &bounds, &storage,
        );
        assert!(matches!(call(0, i128::from(i64::MIN), 1, 0), Ok(true)));
        assert!(matches!(call(-1, i128::from(i64::MAX), 0, 0), Ok(true)));
        assert!(matches!(call(0, i128::from(i64::MIN), 2, 0), Err(ClauseStop::Refused)));
    }
"#;
    let generated = append_inside_module(&harness.rust.contents, probe);
    let lib = format!("{}\n{HOST_KANI}", host_source(&generated));
    let scratch = ScratchCrate::new("checked-decimal-width-host", &lib, None);
    let (passed, output) = scratch.host_test("decimal_coefficient_controls");
    assert!(passed && output.contains("1 passed"), "{output}");
}

#[test]
#[trace("FR-060-AC-6", "FR-060-AC-7")]
fn value_clause_replay_checks_the_joint_decimal_coefficient() {
    let input = fixture(
        "function Growth using v(flag: Boolean, amount: Decimal[0,3;2,2;nearest-even], tail: Int[1,3]): Boolean pure {\n\
         (flag or amount = 0.03) and tail = 2 }",
    );
    let harness = harness_in_proof_envelope(&input);
    let property = format!(": \"\"{V2_VALUE_CLAUSE_ASSERTION_MESSAGE}\"\"\n");
    let path = format!(
        "{}::{}",
        harness.identity.module_symbol, harness.identity.harness_symbol
    );
    let word = |raw: i64| {
        (
            RenderedValue {
                boolean: None,
                integer: Some(raw),
            },
            raw.to_le_bytes().to_vec(),
        )
    };
    let mut playback = Playback {
        source_len: 0,
        harness: &path,
        check_text: "",
        check_clause: &property,
        entries: vec![
            (
                RenderedValue {
                    boolean: Some(false),
                    integer: None,
                },
                vec![0],
            ),
            word(2),
            word(0),
            word(3),
        ],
    };
    let decode = |playback: &Playback<'_>| {
        super::decode_v2_clause_falsification_with_test_owners(
            &harness,
            playback,
            WitnessDecodeLimits {
                bytes: 4096,
                values: 4,
            },
        )
    };
    assert_eq!(
        decode(&playback).unwrap(),
        [
            (
                harness.identity.arguments[0].identifier.clone(),
                WitnessValue::Boolean(false)
            ),
            (
                "amount".to_owned(),
                WitnessValue::Decimal {
                    coefficient: filament_exact::Integer::from(2_i64),
                    scale: filament_exact::Integer::from(2_i64),
                }
            ),
            (
                harness.identity.arguments[3].identifier.clone(),
                WitnessValue::Integer(3)
            ),
        ]
    );
    for (low, high) in [(4, 0), (-1, 0), (2, -1), (0, 2)] {
        playback.entries[1] = word(low);
        playback.entries[2] = word(high);
        assert_eq!(
            decode(&playback).unwrap_err().code,
            "cg_witness_out_of_domain"
        );
    }
    let mut swapped = harness.clone();
    swapped
        .identity
        .value_clause
        .as_mut()
        .unwrap()
        .decimal_parameters[0]
        .coefficient_words
        .swap(0, 1);
    assert!(!swapped.has_valid_provenance());
}

#[test]
#[trace("FR-060-AC-6")]
fn value_clause_checks_unused_decimal_draws_in_the_inline_route() {
    let input = fixture(
        "function Growth using v(amount: Decimal[-20,30;2,2;exact], tail: Int[1,3]): Boolean pure { tail = 2 }",
    );
    let harness = input.harness();
    let scope = harness.identity.value_clause.as_ref().unwrap();
    let [low, high] = &scope.decimal_parameters[0].coefficient_words;
    let rust = &harness.rust.contents;
    assert!(rust.contains(&format!("({low}) as u64")), "{rust}");
    assert!(rust.contains(&format!("({high}) as i128")), "{rust}");
    assert!(rust.contains("kani::assume(decimal_domain_0)"), "{rust}");
}

#[trace("FR-060-AC-7")]
#[test]
#[ignore = "kani lane: full-width Decimal on installed Kani"]
fn installed_kani_runs_the_checked_full_width_decimal_let() {
    let input = fixture(FULL_WIDTH_DECIMAL);
    let harness = full_width_decimal_harness(&input);
    // Kani appends the mangled harness symbol to the Cargo output stem.
    let scratch = ScratchCrate::new("d128", &harness.rust.contents, None);
    let run = run_installed(&scratch, &harness);
    assert!(
        matches!(
            run.evidence.outcome,
            KaniRunOutcome::Verified
                | KaniRunOutcome::Falsified { .. }
                | KaniRunOutcome::Inconclusive {
                    reason: filament_contract_codegen::KaniInconclusiveReason::TimedOut
                        | filament_contract_codegen::KaniInconclusiveReason::MemoryExhausted,
                }
        ),
        "expected an executed Decimal verdict or a measured stop, got {:?}",
        run.evidence.outcome
    );
}

#[trace("FR-060-AC-6")]
#[test]
#[ignore = "kani lane: serial fixed-scale Decimal controls on installed Kani"]
fn installed_kani_proves_and_replays_fixed_scale_decimal_controls() {
    let prepare = |condition| {
        let input = fixture(&format!(
            "function Growth using v(amount: Decimal[0,1;0,0;exact]): Boolean pure {{ {condition} }}"
        ));
        let harness = harness_in_proof_envelope(&input);
        let scope = harness.identity.value_clause.as_ref().unwrap();
        let [parameter] = scope.decimal_parameters.as_slice() else {
            panic!("the original fixed-scale Decimal parameter");
        };
        assert_eq!(parameter.parameter_name, "amount");
        assert_eq!(parameter.coefficient_min, "0");
        assert_eq!(parameter.coefficient_max, "1");
        assert_eq!(parameter.scale, 0);
        let [low, high] = harness.identity.arguments.as_slice() else {
            panic!("the original coefficient uses a low and high word");
        };
        assert_eq!(
            parameter.coefficient_words,
            [low.identifier.clone(), high.identifier.clone()]
        );
        assert_fixed_scale_coefficient_source(&harness);
        harness
    };
    let healthy = prepare("(amount = 0.0) or (amount = 1.0)");
    let mutant = prepare("amount = 0.0");
    let healthy_crate = ScratchCrate::new("d0", &healthy.rust.contents, None);
    let mutant_crate = ScratchCrate::new("d1", &mutant.rust.contents, None);
    let verified = run_installed(&healthy_crate, &healthy);
    let falsified = run_installed(&mutant_crate, &mutant);
    let receipts = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir1509-evidence");
    for (case, evidence) in [
        ("healthy", &verified.evidence),
        ("mutant", &falsified.evidence),
    ] {
        fs::write(
            receipts.join(format!("fixed_scale_decimal_{case}.evidence.json")),
            serde_json::to_vec_pretty(evidence).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(
        verified.evidence.outcome,
        KaniRunOutcome::Verified,
        "the fixed-scale Decimal mutant returned {:?}",
        falsified.evidence.outcome
    );
    assert_eq!(verified.evidence.kind, Some(ObligationKind::ValueClause));
    assert_eq!(
        verified.evidence.value_clause,
        healthy.identity.value_clause
    );
    assert_eq!(
        falsified.evidence.value_clause,
        mutant.identity.value_clause
    );

    let transcript =
        assert_two_phase_structure(&falsified, &mutant, V2_VALUE_CLAUSE_ASSERTION_MESSAGE);
    let limits = WitnessDecodeLimits {
        bytes: 1 << 20,
        values: 2,
    };
    let playback = parse_assertion_playback(
        transcript,
        mutant.identity.harness_symbol.as_str(),
        mutant.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("the Decimal mutant yields a concrete witness");
    assert_eq!(
        super::decode_v2_clause_falsification_with_test_owners(&mutant, &playback, limits).unwrap(),
        [(
            "amount".to_owned(),
            WitnessValue::Decimal {
                coefficient: filament_exact::Integer::from(1_i64),
                scale: filament_exact::Integer::from(0_i64),
            },
        )]
    );
    let words = playback
        .entries
        .iter()
        .map(|(_, bytes)| format!("vec!{bytes:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let appended = format!(
        r#"
    #[test]
    #[should_panic(expected = {V2_VALUE_CLAUSE_ASSERTION_MESSAGE:?})]
    fn replay_decimal_witness() {{
        kani::concrete_playback_run(vec![{words}], prove_value_clause);
    }}
"#
    );
    assert_installed_playback(
        &mutant_crate,
        &mutant,
        "replay_decimal_witness",
        "decimal-playback",
        &appended,
    );
}

fn assert_fixed_scale_coefficient_source(harness: &KaniV2ClauseObligationHarness) {
    let rust = &harness.rust.contents;
    assert_eq!(harness.identity.oracle_symbol, "clause_holds");
    assert!(rust.contains("kani::assume(decimal_domain_0)"), "{rust}");
    assert!(rust.contains(" == 0_i128"), "{rust}");
    assert!(!rust.contains("oracle_clause"), "{rust}");
    assert!(!rust.contains("Decimal::from_coefficient"), "{rust}");
}

#[trace("FR-038-AC-4", "FR-060-AC-6")]
#[test]
fn fixed_scale_decimal_equality_checks_original_coefficient_draws() {
    let admitted = fixture(
        "function Growth using v(amount: Decimal[0,1;0,0;exact]): Boolean pure {
          (amount = 0.0) or (amount = 1.0) }",
    );
    let harness = harness_in_proof_envelope(&admitted);
    assert_fixed_scale_coefficient_source(&harness);
    assert!(harness.rust.contents.contains(" == 1_i128"));
    assert!(harness.rust.contents.contains("||"));

    let mixed = try_fixture(
        "function Growth using v(a: Decimal[0,1;0,0;exact], b: Decimal[0,10;1,1;exact]):
           Boolean pure { a = b }",
    );
    let Err(ReplayRefusal::Recompile { refusal, .. }) = mixed else {
        panic!("the checker must refuse equality across distinct Decimal types");
    };
    let fsl_replay::CompileRefusal::Check { refusals } = refusal.as_ref() else {
        panic!("expected a checked type refusal, got {refusal:?}");
    };
    assert!(matches!(
        refusals.as_slice(),
        [located] if matches!(
            located.cause.as_ref(),
            fsl_semantics::check::CheckCause::IllTyped(filament_exact::IllTypedCause::TypeMismatch)
        )
    ));
}

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1", "FR-060-AC-6")]
#[test]
fn unused_parameters_keep_their_declared_order_and_full_domains() {
    let input = fixture(
        "function Growth using v(unused: Boolean, n: Int[0, 255], spare: Int[-4, -1]): Boolean pure { n + 1 < 256 }",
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

    let [unused, n, spare] = harness.identity.arguments.as_slice() else {
        panic!("one draw per original parameter");
    };
    assert_eq!(
        harness.identity.boolean_draws.as_slice(),
        &[unused.identifier.clone()]
    );
    let path = format!(
        "{}::{}",
        harness.identity.module_symbol, harness.identity.harness_symbol
    );
    let property = format!(": \"\"{V2_VALUE_CLAUSE_ASSERTION_MESSAGE}\"\"\n");
    let integer = |value: i64| {
        (
            RenderedValue {
                boolean: None,
                integer: Some(value),
            },
            value.to_le_bytes().to_vec(),
        )
    };
    let mut playback = Playback {
        source_len: 0,
        harness: &path,
        check_text: "",
        check_clause: &property,
        entries: vec![
            (
                RenderedValue {
                    boolean: Some(true),
                    integer: None,
                },
                vec![1],
            ),
            integer(255),
            integer(-4),
        ],
    };
    let decode = |playback: &Playback<'_>| {
        super::decode_v2_clause_falsification_with_test_owners(
            &harness,
            playback,
            WitnessDecodeLimits {
                bytes: 4096,
                values: 3,
            },
        )
    };
    assert_eq!(
        decode(&playback).unwrap(),
        [
            (unused.identifier.clone(), WitnessValue::Boolean(true)),
            (n.identifier.clone(), WitnessValue::Integer(255)),
            (spare.identifier.clone(), WitnessValue::Integer(-4)),
        ]
    );
    playback.entries[0].1[0] = 2;
    assert_eq!(
        decode(&playback).unwrap_err().code,
        "kani_witness_boolean_byte_invalid"
    );
    playback.entries[0].1[0] = 1;
    playback.entries[2] = integer(0);
    assert_eq!(
        decode(&playback).unwrap_err().code,
        "cg_witness_out_of_domain"
    );
    playback.check_clause = ": \"\"different property\"\"\n";
    assert_eq!(
        decode(&playback).unwrap_err().code,
        "cg_witness_assertion_mismatch"
    );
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

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1", "FR-060-AC-6")]
#[test]
#[ignore = "kani lane: installed Kani control on titan"]
fn installed_kani_proves_and_replays_value_clause_controls() {
    assert_installed_mixed_controls(
        "g",
        "if flag then n + 1 > n else true",
        "if flag then n + 1 < 256 else true",
        |label, source| {
            assert!(source.contains("filament_exact"));
            ScratchCrate::new(label, source, None)
        },
    );
}

#[trace("TC-030", "FR-019-AC-55", "FSpec-FR-484-AC-1", "FR-060-AC-6")]
#[test]
#[ignore = "kani lane: installed Kani control on titan"]
fn installed_kani_proves_and_replays_native_value_clause_controls() {
    assert_installed_mixed_controls(
        "n",
        "flag implies (n + 1 > n)",
        "flag implies (n + 1 < 256)",
        |label, source| {
            assert!(!source.contains("filament_exact"));
            ScratchCrate::new_native(label, source)
        },
    );
}

fn assert_installed_mixed_controls(
    route: &str,
    healthy: &str,
    broken: &str,
    scratch: impl Fn(&str, &str) -> ScratchCrate,
) {
    let original = |body| {
        fixture(&format!(
            "function Growth using v(flag: Boolean, n: Int[0, 255]): Boolean pure {{ {body} }}"
        ))
    };
    let healthy = harness_in_proof_envelope(&original(healthy));
    let healthy_crate = scratch(&format!("{route}0"), &healthy.rust.contents);
    let run = run_installed(&healthy_crate, &healthy);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert_eq!(run.evidence.kind, Some(ObligationKind::ValueClause));
    assert_eq!(run.evidence.value_clause, healthy.identity.value_clause);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));

    let input = original(broken);
    let broken = harness_in_proof_envelope(&input);
    let scratch = scratch(&format!("{route}1"), &broken.rust.contents);
    let run = run_installed(&scratch, &broken);
    let scope = broken.identity.value_clause.as_ref().unwrap();
    assert_eq!(scope.declaration, input.declaration);
    assert_eq!(scope.occurrence, input.occurrence);
    let transcript = assert_two_phase_structure(&run, &broken, V2_VALUE_CLAUSE_ASSERTION_MESSAGE);
    let limits = WitnessDecodeLimits {
        bytes: 1 << 20,
        values: 2,
    };
    let mut playback = parse_assertion_playback(
        transcript,
        broken.identity.harness_symbol.as_str(),
        broken.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("Kani returned the original typed witness");
    let decode = |playback: &Playback<'_>| {
        super::decode_v2_clause_falsification_with_test_owners(&broken, playback, limits)
    };
    let [flag, n] = broken.identity.arguments.as_slice() else {
        panic!("the harness and replay use the original two input sites");
    };
    assert_eq!(
        decode(&playback).unwrap(),
        [
            (flag.identifier.clone(), WitnessValue::Boolean(true)),
            (n.identifier.clone(), WitnessValue::Integer(255)),
        ]
    );
    playback.entries.swap(0, 1);
    assert!(
        decode(&playback).is_err(),
        "reordered physical values must refuse"
    );
    let appended = format!(
        r#"
    #[test]
    #[should_panic(expected = {V2_VALUE_CLAUSE_ASSERTION_MESSAGE:?})]
    fn replay_value_clause_true_255() {{
        kani::concrete_playback_run(vec![vec![1], 255_i64.to_le_bytes().to_vec()], prove_value_clause);
    }}
"#
    );
    assert_installed_playback(
        &scratch,
        &broken,
        "replay_value_clause_true_255",
        &format!("ir1674-{route}-playback"),
        &appended,
    );
}

fn assert_installed_playback(
    scratch: &ScratchCrate,
    harness: &KaniV2ClauseObligationHarness,
    name: &str,
    target: &str,
    appended: &str,
) {
    fs::write(
        scratch.directory.path.join("src/lib.rs"),
        append_inside_module(&harness.rust.contents, appended),
    )
    .unwrap();
    let installation = KaniInstallation::discover().expect("installed cargo-kani");
    let test_name = format!("{}::{name}", harness.identity.module_symbol);
    let replay = execute_kani_concrete_playback(
        &KaniExecutionRequest {
            cancel: &filament_exact::Cancel::new(),
            installation: &installation,
            harness: harness.into(),
            crate_directory: &scratch.directory.path,
            target_directory: &PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(target),
            home_directory: None,
        },
        &KaniConcretePlayback {
            test_name: &test_name,
            appended_test: appended,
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
}
