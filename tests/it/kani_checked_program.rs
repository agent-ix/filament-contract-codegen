// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render authored checked obligations through the ordinary Kani writer.

use std::{fs, num::NonZeroU64, time::Duration};

use filament_codegen_core::core::{
    identity::HarnessPath,
    physical_layout::{Signed128, Word},
    proof_material::{
        draw_binding, prepare, Invocation, KaniMaterial, MemberOrigin, Occurrence, RuleKind,
        SourceNominalBindings, SourceReadTypes, SourceSelection,
    },
};
use filament_codegen_kani_gen::kani::{
    abi::{KaniSolver, KaniUnwind},
    generate::checked_program::KaniProgramEmitter,
    identity::{ObligationKind, ProofCeilings, SymbolicBounds},
};
use filament_contract_codegen::{
    execute_kani_obligation,
    kani::output::playback::{
        parse_assertion_playback, Playback, RenderedValue, WitnessDecodeLimits,
    },
    replay::witness::decode_v2_clause_falsification,
    KaniExecutionEvidence, KaniExecutionRequest, KaniInstallation, KaniRunOutcome,
    KaniV2ClauseObligationHarness,
};
use filament_contract_model::{CheckedOccurrence, CheckedOccurrenceRole, RequirementRecord};
use filament_exact::{Bounds as ExecutionBounds, StorageBudget};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_package::{proof::ProofJob, AnalysisView as _, BarePackage, ObligationIdentity};
use fsl_proof_ir::{
    goal::{GoalKind, GoalValue},
    law::{Law, OperationId},
    shape::Shape,
    term::{Bounds, CoverRole, DiagnosticCode, Emit, Eval, Op, ProofRefusal, Slot},
    visit::Edge,
};
use fsl_replay_base::witness::WitnessValue;
use ix_trace_rs::trace;
use quote::ToTokens;
use syn::visit::Visit;

use super::kani_population_material::{
    model, with_imported_model, with_proof_observation, OriginalTypes,
};

fn harness_path() -> HarnessPath {
    HarnessPath {
        module: "checked_program".try_into().unwrap(),
        harness: "check".try_into().unwrap(),
    }
}

#[test]
#[trace("FR-038-AC-4", "FR-060-AC-6")]
fn checked_decimal_equality_uses_the_original_program_coefficient() {
    checked_decimal_programs(false);
}

#[test]
#[trace("FR-038-AC-4", "FR-060-AC-6")]
#[ignore = "requires the installed Kani backend"]
fn checked_decimal_program_runs_fixed_scale_proof_and_native_replay() {
    checked_decimal_programs(true);
}

fn checked_decimal_programs(run_backend: bool) {
    const WIDE_COEFFICIENT: i128 = 1_i128 << 64;
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function equal using proof_value(amount: Decimal[0,18446744073709551616;0,0;exact]): Boolean pure {
            amount = 18446744073709551616.0
        }
        function unequal using proof_value(amount: Decimal[0,1;0,0;exact]): Boolean pure {
            amount != 1.0
        }
        function healthy using proof_value(amount: Decimal[0,1;0,0;exact]): Boolean pure {
            (not (amount != 0.0)) or (amount = 1.0)
        }
        function mutant using proof_value(amount: Decimal[0,1;0,0;exact]): Boolean pure {
            amount = 0.0
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let cases: [(&str, &[_], _); 2] = if run_backend {
                [
                    (
                        "healthy",
                        &[(OperationId::DecimalNe, 0), (OperationId::DecimalEq, 1)],
                        [(0, true), (1, true)],
                    ),
                    (
                        "mutant",
                        &[(OperationId::DecimalEq, 0)],
                        [(0, true), (1, false)],
                    ),
                ]
            } else {
                [
                    (
                        "equal",
                        &[(OperationId::DecimalEq, WIDE_COEFFICIENT)],
                        [(0, false), (WIDE_COEFFICIENT, true)],
                    ),
                    (
                        "unequal",
                        &[(OperationId::DecimalNe, 1)],
                        [(0, true), (1, false)],
                    ),
                ]
            };
            for (name, expected_comparisons, samples) in cases {
                let rule = RuleKind::Value;
                let (original, job, obligation) =
                    checked_function_job(bare, name, rule, bounds, storage);
                let declarations = OriginalTypes(bare.identities().unwrap());
                let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
                let invocation = Invocation::<(), ()>::InputsOnly;
                let types = SourceReadTypes::project(
                    SourceSelection {
                        origin: MemberOrigin::Function(original),
                        original,
                        rule,
                        scope: &scope,
                        invocation: &invocation,
                    },
                    &declarations,
                    bounds,
                    storage,
                )
                .unwrap();
                let member = types.member().unwrap();
                let prepared = prepare(&member, bounds, storage).unwrap();
                let material = KaniMaterial::admit_fixed_scale_value_clause(&prepared).unwrap();
                let program = material.program();
                let comparisons: Vec<_> = program
                    .site_instructions()
                    .filter_map(|instruction| {
                        let Op::Apply(id) = instruction.operation() else {
                            return None;
                        };
                        let Some(Law::Catalog(law)) = program.law(*id) else {
                            return None;
                        };
                        let operation = law.operation();
                        matches!(operation, OperationId::DecimalEq | OperationId::DecimalNe)
                            .then_some((instruction, operation))
                    })
                    .collect();
                assert_eq!(comparisons.len(), expected_comparisons.len());
                let [input, literal] = comparisons[0].0.inputs() else {
                    panic!("expected the original Decimal operands");
                };
                let (_, layout) = material
                    .plan()
                    .manifest()
                    .find(|(representation, _)| representation.slots() == [*input])
                    .expect("original Decimal input");
                let draw_range = layout
                    .draw
                    .clone()
                    .expect("original coefficient draw range");
                assert_eq!(draw_range, 0..2);
                assert_eq!(layout.physical.nodes()[0].fixed_decimal_scale(), Some(0));
                assert!(program.site_instructions().any(|instruction| {
                    matches!(instruction.operation(), Op::Const(_))
                        && matches!(instruction.outputs(), [(slot, _)] if slot == literal)
                }));
                let goal = program.goals().next().unwrap();
                let mut emitter = KaniProgramEmitter::new(
                    goal.evidence(),
                    harness_path(),
                    KaniUnwind::Explicit(4),
                    KaniSolver::Cadical,
                );
                let harness = emitter
                    .emit_harness(
                        &material,
                        &job,
                        obligation,
                        ProofCeilings {
                            memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
                            wall_clock: Duration::from_secs(300),
                        },
                    )
                    .unwrap();
                assert_eq!(harness.identity.arguments.len(), 2);
                let rust = syn::parse_file(&harness.rust.contents).unwrap();
                let lanes = [0, 1].map(|index| format!("cg_proof_{}_{index}", input.ordinal()));
                for (name, position) in lanes.iter().zip(draw_range) {
                    let initializer = emitted_local_initializer(&rust, name);
                    let draw = draw_binding(position);
                    assert!(matches!(
                        initializer,
                        syn::Expr::Path(path) if path.path.is_ident(draw.as_str())
                    ));
                }
                for ((instruction, operation), &(expected_operation, coefficient)) in
                    comparisons.into_iter().zip(expected_comparisons)
                {
                    assert_eq!(operation, expected_operation);
                    let [(output, _)] = instruction.outputs() else {
                        panic!("a Decimal comparison defines one Boolean slot");
                    };
                    assert_decimal_emitted_operator(&rust, *output, operation, coefficient, &lanes);
                }
                assert!(!harness.rust.contents.contains("Decimal::from_coefficient"));

                let native_truth = |words: [Word; 2]| {
                    let candidate = material.plan().validate_playback(&words).unwrap();
                    let native = goal.evaluate(|site, _| {
                        let value = material
                            .plan()
                            .reify_draw(program, site, candidate)
                            .expect("the original Decimal input");
                        Eval::Val(value, ())
                    });
                    let Eval::Val(GoalValue::Truth(observed), ()) = native.unwrap() else {
                        panic!("the original Decimal comparison returns Boolean");
                    };
                    observed
                };
                for (coefficient, expected) in samples {
                    let Signed128 { low, high } = Signed128::split(coefficient);
                    assert_eq!(native_truth([Word::I64(low), Word::I64(high)]), expected);
                }
                if run_backend {
                    let evidence = run_installed_checked_harness(&harness, bounds);
                    let receipts = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                        .join("ir259-decimal-program");
                    fs::create_dir_all(&receipts).unwrap();
                    fs::write(
                        receipts.join(format!("{name}.evidence.json")),
                        serde_json::to_vec_pretty(&evidence).unwrap(),
                    )
                    .unwrap();
                    if name == "healthy" {
                        assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
                    } else {
                        let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
                            panic!("the authored Decimal mutant must fail: {evidence:?}");
                        };
                        let limits = WitnessDecodeLimits {
                            bytes: 8192,
                            values: 2,
                        };
                        let playback = parse_assertion_playback(
                            counterexample,
                            harness.identity.harness_symbol.as_str(),
                            harness.identity.module_symbol.as_str(),
                            limits.bytes,
                            limits.values,
                        )
                        .unwrap();
                        let exec = Exec::route_root(
                            bounds,
                            StorageOwner::new(storage.clone(), "test.decimal_program"),
                        );
                        let witness =
                            decode_v2_clause_falsification(&harness, &playback, limits, &exec)
                                .unwrap();
                        let [(_, WitnessValue::Integer(low)), (_, WitnessValue::Integer(high))] =
                            witness.as_slice()
                        else {
                            panic!("the original two Decimal coefficient words");
                        };
                        let words = [
                            Word::I64(i64::try_from(*low).unwrap()),
                            Word::I64(i64::try_from(*high).unwrap()),
                        ];
                        assert_eq!(words, [Word::I64(1), Word::I64(0)]);
                        assert!(!native_truth(words));
                    }
                }
            }
        },
    );
}

fn emitted_local_initializer<'ast>(rust: &'ast syn::File, name: &str) -> &'ast syn::Expr {
    struct Binding<'ast, 'name> {
        name: &'name str,
        initializer: Option<&'ast syn::Expr>,
    }

    impl<'ast> Visit<'ast> for Binding<'ast, '_> {
        fn visit_local(&mut self, local: &'ast syn::Local) {
            if matches!(&local.pat, syn::Pat::Type(typed) if matches!(
                typed.pat.as_ref(),
                syn::Pat::Ident(binding) if binding.ident == self.name
            )) {
                let initializer = &local.init.as_ref().expect("the result is assigned").expr;
                assert!(self.initializer.replace(initializer).is_none());
            }
            syn::visit::visit_local(self, local);
        }
    }

    let mut binding = Binding {
        name,
        initializer: None,
    };
    binding.visit_file(rust);
    binding
        .initializer
        .unwrap_or_else(|| panic!("expected the emitted binding {name}"))
}

fn assert_decimal_emitted_operator(
    rust: &syn::File,
    result: Slot,
    operation: OperationId,
    coefficient: i128,
    lanes: &[String; 2],
) {
    let name = format!("cg_proof_{}", result.ordinal());
    let mut expression = emitted_local_initializer(rust, &name);
    while let syn::Expr::Paren(paren) = expression {
        expression = &paren.expr;
    }
    let syn::Expr::Binary(binary) = expression else {
        panic!("expected a direct comparison at {name}");
    };
    let [low, high] = lanes;
    let expected_join = syn::parse_str::<syn::Expr>(&format!(
        "(((({high}) as i128) << 64) | ((({low}) as u64) as i128))"
    ))
    .unwrap()
    .to_token_stream()
    .to_string();
    let matches_catalog = |binary: &syn::ExprBinary| {
        binary.left.to_token_stream().to_string() == expected_join
            && matches!(
                (operation, &binary.op),
                (OperationId::DecimalEq, syn::BinOp::Eq(_))
                    | (OperationId::DecimalNe, syn::BinOp::Ne(_))
            )
            && matches!(
                binary.right.as_ref(),
                syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(value), .. })
                    if value.suffix() == "i128" && value.base10_parse::<i128>().ok() == Some(coefficient)
            )
    };
    assert!(
        matches_catalog(binary),
        "wrong emitted comparison or coefficient join at {name}"
    );

    // Test each emitted result slot independently. Swapping both operators
    // can leave the composed Boolean property true.
    let mut swapped = binary.clone();
    swapped.op = match operation {
        OperationId::DecimalEq => syn::parse_quote!(!=),
        OperationId::DecimalNe => syn::parse_quote!(==),
        _ => panic!("expected checked Decimal equality or inequality"),
    };
    assert!(
        !matches_catalog(&swapped),
        "the swapped operator must be detected"
    );

    let mut without_high = binary.clone();
    let original_join = binary.left.to_token_stream().to_string();
    assert_eq!(original_join.matches(high.as_str()).count(), 1);
    without_high.left =
        Box::new(syn::parse_str(&original_join.replacen(high.as_str(), "0_i64", 1)).unwrap());
    assert!(
        !matches_catalog(&without_high),
        "dropping the original high lane must be detected"
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192")]
fn checked_union_case_prints_the_original_selected_payload_arms() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"union Flag { Empty, Present(Boolean), Invert(Boolean) }
        function inspect using proof_value(flag: Flag): Boolean pure {
            case flag { Invert(value): not value; Empty: false; Present(value): value; }
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let (original, job, obligation) =
                checked_function_job(bare, "inspect", RuleKind::Function, bounds, storage);
            let binding =
                SourceNominalBindings::admit(original, bare.identities().unwrap(), bounds, storage)
                    .unwrap();
            let views = binding.views().unwrap();
            let declarations = views.declarations();
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Function(original),
                    original,
                    rule: RuleKind::Function,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let prepared = prepare(&member, bounds, storage).unwrap();
            let material = KaniMaterial::admit(&prepared).unwrap();
            let program = material.program();
            let goal = program.goals().next().unwrap();
            let entry = &program.blocks()[program.entry().ordinal() as usize];
            let switch = entry
                .body()
                .iter()
                .find(|instruction| matches!(instruction.operation(), Op::Switch(_)))
                .expect("the authored case retains its typed switch");
            assert_eq!(switch.children().len(), 3);
            let Op::Switch(tags) = switch.operation() else {
                unreachable!("the original checked switch selected above");
            };
            let [selector] = switch.inputs() else {
                panic!("case has a single checked selector");
            };
            let Some(Shape::Sum { arms, .. }) = program
                .slot_shape(*selector)
                .and_then(|shape| program.shape(shape))
            else {
                panic!("case selector retains the declared nominal sum");
            };
            let arm_names: Vec<_> = tags
                .iter()
                .map(|tag| arms[tag.position() as usize].member().unwrap().identifier())
                .collect();
            assert_eq!(arm_names, ["Invert", "Empty", "Present"]);
            let (_, layout) = material
                .plan()
                .manifest()
                .find(|(representation, _)| representation.slots() == [*selector])
                .expect("case selector borrows its original layout");
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let artifact = emitter
                .emit_harness(
                    &material,
                    &job,
                    obligation,
                    ProofCeilings {
                        memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                        wall_clock: Duration::from_secs(120),
                    },
                )
                .unwrap();
            let source = &artifact.rust.contents;
            syn::parse_file(source).expect("the embedded arms are valid Rust");
            assert!(source.contains("} else {"));
            assert!(source.contains(" = !cg_proof_"));
            let first_arm = source
                .find(&format!(" == {}_i64", tags[0].position()))
                .unwrap();
            let second_arm = source
                .find(&format!(" == {}_i64", tags[1].position()))
                .unwrap();
            assert!(
                first_arm < second_arm,
                "case arms follow their authored order"
            );
            let final_arm = second_arm + source[second_arm..].find("} else {").unwrap();
            let final_arm_end = final_arm
                + source[final_arm..]
                    .find("\n}")
                    .expect("final arm body closes");
            for (index, branch) in [
                (0, &source[first_arm..second_arm]),
                (2, &source[final_arm..final_arm_end]),
            ] {
                let tag = tags[index];
                let [field] = arms[tag.position() as usize].payload() else {
                    panic!("the nonempty arms each have one Boolean field");
                };
                let (_, lane) = layout
                    .physical
                    .children(0)
                    .find(|(_, child)| child.edge == Some(Edge::Payload(tag, field.name())))
                    .expect("the original field has a physical payload lane");
                let (block, captures) = &switch.children()[index];
                let [formal] =
                    &program.blocks()[block.ordinal() as usize].params()[captures.len()..]
                else {
                    panic!("the checked arm has one payload parameter");
                };
                let binding = format!(
                    "let cg_proof_{}: bool = cg_proof_{}_{};",
                    formal.0.ordinal(),
                    selector.ordinal(),
                    lane.words.start,
                );
                assert!(
                    branch.contains(&binding),
                    "arm must bind its own payload: {binding}"
                );
                assert_eq!(source.matches(&binding).count(), 1);
            }
            assert_eq!(
                source.matches("kani::any").count(),
                material.plan().draw_count(),
            );
        },
    );
}

fn assert_statement_order(contents: &str, first: &str, second: &str) {
    let mut lines = contents.lines().skip_while(|line| !line.starts_with(first));
    assert!(lines.next().is_some(), "missing statement {first}");
    assert!(lines.next().is_some_and(|line| line.starts_with(second)));
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192")]
fn checked_option_guard_keeps_payload_demand_in_its_present_arm() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function guarded using proof_value(input: Option<Boolean>): Boolean pure {
            if present(input) then value(input) else false
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let (original, job, obligation) =
                checked_function_job(bare, "guarded", RuleKind::Function, bounds, storage);
            let declarations = OriginalTypes(bare.identities().unwrap());
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Function(original),
                    original,
                    rule: RuleKind::Function,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let prepared = prepare(&member, bounds, storage).unwrap();
            let material = KaniMaterial::admit(&prepared).unwrap();
            let program = material.program();
            let goal = program.goals().next().unwrap();
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let artifact = emitter
                .emit_harness(
                    &material,
                    &job,
                    obligation,
                    ProofCeilings {
                        memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                        wall_clock: Duration::from_secs(120),
                    },
                )
                .unwrap();
            let source = &artifact.rust.contents;
            syn::parse_file(source).expect("the original presence branch is valid Rust");
            assert_eq!(source.matches("kani::any").count(), 2);
            let [site] = program.read_site_ids() else {
                panic!("guarded function has one original Option input");
            };
            let (input, _) = material
                .plan()
                .manifest()
                .find(|(representation, _)| representation.site() == *site)
                .unwrap();
            let [slot] = input.slots() else {
                panic!("input site owns the original Option slot");
            };
            let payload = format!(" = cg_proof_{}_1;", slot.ordinal());
            let conditional = source.find(" = if cg_proof_").unwrap();
            let alternative = conditional + source[conditional..].find("} else {").unwrap();
            assert!(source[..conditional].contains(" == 1_i64"));
            assert!(source[conditional..alternative].contains(&payload));
            assert_eq!(source.matches(&payload).count(), 1);
        },
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192")]
fn checked_nested_union_case_uses_its_original_inner_tag_lane() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"union Inner { No, Yes(Boolean) }
        union Outer { Empty, Nested(Inner) }
        function inspect using proof_value(value: Outer): Boolean pure {
            case value {
                Nested(child): case child { Yes(bit): bit; No: false; };
                Empty: true;
            }
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let (original, job, obligation) =
                checked_function_job(bare, "inspect", RuleKind::Function, bounds, storage);
            let layouts =
                SourceNominalBindings::admit(original, bare.identities().unwrap(), bounds, storage)
                    .unwrap();
            let views = layouts.views().unwrap();
            let declarations = views.declarations();
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Function(original),
                    original,
                    rule: RuleKind::Function,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let prepared = prepare(&member, bounds, storage).unwrap();
            let material = KaniMaterial::admit(&prepared).unwrap();
            let program = material.program();
            let [site] = program.read_site_ids() else {
                panic!("source function has one original input site");
            };
            let (representation, physical) = material
                .plan()
                .manifest()
                .find(|(representation, _)| representation.site() == *site)
                .unwrap();
            let [selector] = representation.slots() else {
                panic!("source site owns its packed selector");
            };
            let mut children = physical.physical.children(0);
            let (_, nested) = children.next().expect("Nested carries an inner sum");
            assert!(children.next().is_none());
            let inner_rank = nested.words.start;
            let goal = program.goals().next().unwrap();
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let artifact = emitter
                .emit_harness(
                    &material,
                    &job,
                    obligation,
                    ProofCeilings {
                        memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                        wall_clock: Duration::from_secs(120),
                    },
                )
                .unwrap();
            let source = &artifact.rust.contents;
            syn::parse_file(source).expect("nested value regions are valid Rust");
            let outer = source
                .find(&format!("if cg_proof_{}_0 == ", selector.ordinal()))
                .unwrap();
            let inner = source
                .find(&format!(
                    "if cg_proof_{}_{inner_rank} == ",
                    selector.ordinal()
                ))
                .unwrap();
            assert!(
                outer < inner,
                "the nested discriminator is used inside the outer arm"
            );
            assert_eq!(
                source.matches("kani::any").count(),
                material.plan().draw_count()
            );
        },
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-060-AC-4")]
fn checked_uuid_and_timestamp_equality_uses_both_original_raw_words() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function uuid_equal using proof_value(left: UUID, right: UUID): Boolean pure { left = right }
        function uuid_unequal using proof_value(left: UUID, right: UUID): Boolean pure { left != right }
        function time_equal using proof_value(left: Timestamp, right: Timestamp): Boolean pure { left = right }
        function time_unequal using proof_value(left: Timestamp, right: Timestamp): Boolean pure { left != right }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            for (name, operation, negate) in [
                ("uuid_equal", OperationId::UuidEq, false),
                ("uuid_unequal", OperationId::UuidNe, true),
                ("time_equal", OperationId::TimestampEq, false),
                ("time_unequal", OperationId::TimestampNe, true),
            ] {
                let (original, job, obligation) =
                    checked_function_job(bare, name, RuleKind::Value, bounds, storage);
                let declarations = OriginalTypes(bare.identities().unwrap());
                let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
                let invocation = Invocation::<(), ()>::InputsOnly;
                let types = SourceReadTypes::project(
                    SourceSelection {
                        origin: MemberOrigin::Function(original),
                        original,
                        rule: RuleKind::Value,
                        scope: &scope,
                        invocation: &invocation,
                    },
                    &declarations,
                    bounds,
                    storage,
                )
                .unwrap();
                let member = types.member().unwrap();
                let prepared = prepare(&member, bounds, storage).unwrap();
                let material = KaniMaterial::admit(&prepared).unwrap();
                let program = material.program();
                let goal = program.goals().next().unwrap();
                let entry = &program.blocks()[program.entry().ordinal() as usize];
                let applied = entry.body().iter().find(|instruction| {
                    matches!(instruction.operation(), Op::Apply(law)
                        if matches!(program.law(*law), Some(Law::Catalog(law)) if law.operation() == operation))
                }).unwrap();
                let [left, right] = applied.inputs() else {
                    panic!("binary checked operation")
                };
                let mut emitter = KaniProgramEmitter::new(
                    goal.evidence(),
                    harness_path(),
                    KaniUnwind::Explicit(1),
                    KaniSolver::Cadical,
                );
                let executable = emitter
                    .emit_harness(
                        &material,
                        &job,
                        obligation,
                        ProofCeilings {
                            memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                            wall_clock: Duration::from_secs(120),
                        },
                    )
                    .unwrap();
                assert!(executable.has_valid_provenance());
                let source = &executable.rust.contents;
                syn::parse_file(source).expect("word comparison is valid Rust");
                assert_eq!(source.matches("kani::any").count(), 4);
                let equality = format!(
                    "cg_proof_{l}_0 == cg_proof_{r}_0 && cg_proof_{l}_1 == cg_proof_{r}_1",
                    l = left.ordinal(),
                    r = right.ordinal()
                );
                let expected = if negate {
                    format!("!({equality})")
                } else {
                    equality
                };
                assert!(source.contains(&format!(" = {expected};")), "{source}");
                for slot in [left, right] {
                    let (_, site) = material
                        .plan()
                        .manifest()
                        .find(|(representation, _)| representation.slots() == [*slot])
                        .unwrap();
                    for (word, draw) in site.draw.clone().unwrap().enumerate() {
                        assert!(source.contains(&format!(
                            "let cg_proof_{}_{word}: i64 = {};",
                            slot.ordinal(),
                            draw_binding(draw)
                        )));
                    }
                }
                assert_eq!(executable.identity.arguments.len(), 4);
                for (position, argument) in executable.identity.arguments.iter().enumerate() {
                    assert_eq!(argument.identifier, draw_binding(position));
                    assert_eq!((argument.minimum, argument.maximum), (i64::MIN, i64::MAX));
                }
                let exec = Exec::route_root(
                    bounds,
                    StorageOwner::new(storage.clone(), "test.checked_raw_identity"),
                );
                let assertion = executable.program_checks().unwrap().assertion_message();
                let check = format!(": \"\"{assertion}\"\"\n");
                for (words, equal) in [
                    ([i64::MIN, -1, i64::MIN, -1], true),
                    ([i64::MIN, -1, i64::MAX, -1], false),
                    ([i64::MIN, -1, i64::MIN, i64::MIN], false),
                ] {
                    if equal == negate {
                        let playback = Playback {
                            source_len: check.len() + 32,
                            harness: "checked_program::check",
                            check_text: "",
                            check_clause: &check,
                            entries: words
                                .iter()
                                .map(|&word| {
                                    (
                                        RenderedValue {
                                            boolean: None,
                                            integer: Some(word),
                                        },
                                        word.to_le_bytes().to_vec(),
                                    )
                                })
                                .collect(),
                        };
                        let decoded = decode_v2_clause_falsification(
                            &executable,
                            &playback,
                            WitnessDecodeLimits {
                                bytes: 1024,
                                values: 4,
                            },
                            &exec,
                        )
                        .unwrap();
                        assert_eq!(decoded.len(), words.len());
                        for ((name, value), (index, word)) in
                            decoded.iter().zip(words.iter().enumerate())
                        {
                            assert_eq!(name, &draw_binding(index));
                            assert_eq!(value, &WitnessValue::Integer(i128::from(*word)));
                        }
                    }
                    let words = words.map(Word::I64);
                    let playback = material.plan().validate_playback(&words).unwrap();
                    let native = goal
                        .evaluate(|site, _| {
                            Eval::Val(
                                material.plan().reify_draw(program, site, playback).unwrap(),
                                (),
                            )
                        })
                        .unwrap();
                    assert!(
                        matches!(native, Eval::Val(GoalValue::Truth(value), ()) if value == (equal != negate))
                    );
                }
            }
        },
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-060-AC-4", "FR-060-AC-6")]
fn checked_string_equality_compares_the_original_length_and_each_packed_word() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function equal using proof_value(left: String, right: String): Boolean pure { left = right }
        function unequal using proof_value(left: String, right: String): Boolean pure { left != right }"#,
        1 << 26,
        |bare, _, _, original_bounds, storage| {
            let mut limits = *original_bounds.limits();
            limits.text_input_bytes = 64;
            limits.text_scalars = 3;
            let bounds = ExecutionBounds::new(limits, original_bounds.cancel().clone());
            let exec = Exec::route_root(
                &bounds,
                StorageOwner::new(storage.clone(), "test.checked_string"),
            );
            for (name, operation, negate) in [
                ("equal", OperationId::StringEq, false),
                ("unequal", OperationId::StringNe, true),
            ] {
                let (original, job, obligation) =
                    checked_function_job(bare, name, RuleKind::Value, &bounds, storage);
                let declarations = OriginalTypes(bare.identities().unwrap());
                let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
                let invocation = Invocation::<(), ()>::InputsOnly;
                let types = SourceReadTypes::project(
                    SourceSelection {
                        origin: MemberOrigin::Function(original),
                        original,
                        rule: RuleKind::Value,
                        scope: &scope,
                        invocation: &invocation,
                    },
                    &declarations,
                    &bounds,
                    storage,
                )
                .unwrap();
                let member = types.member().unwrap();
                let prepared = prepare(&member, &bounds, storage).unwrap();
                let material = KaniMaterial::admit(&prepared).unwrap();
                let program = material.program();
                let goal = program.goals().next().unwrap();
                let entry = &program.blocks()[program.entry().ordinal() as usize];
                let applied = entry.body().iter().find(|instruction| {
                    matches!(instruction.operation(), Op::Apply(law)
                        if matches!(program.law(*law), Some(Law::Catalog(law)) if law.operation() == operation))
                }).unwrap();
                let [left, right] = applied.inputs() else {
                    panic!("binary checked String law")
                };
                let [(output, _)] = applied.outputs() else {
                    panic!("checked Boolean result")
                };
                let mut emitter = KaniProgramEmitter::new(
                    goal.evidence(),
                    harness_path(),
                    KaniUnwind::Explicit(1),
                    KaniSolver::Cadical,
                );
                let executable = emitter
                    .emit_harness(
                        &material,
                        &job,
                        obligation,
                        ProofCeilings {
                            memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                            wall_clock: Duration::from_secs(120),
                        },
                    )
                    .unwrap();
                assert!(executable.has_valid_provenance());
                let source = &executable.rust.contents;
                syn::parse_file(source).expect("the shared String writer emits valid Rust");
                assert_eq!(source.matches("kani::any()").count(), 6);
                assert_eq!(source.matches("cg_string_utf8.admits(3_u64)").count(), 2);
                let accumulator = format!("cg_proof_{}_equal", output.ordinal());
                for word in 0..3 {
                    let prefix = if word == 0 {
                        String::new()
                    } else {
                        format!("{accumulator} && ")
                    };
                    assert!(source.contains(&format!("let {accumulator}: bool = {prefix}cg_proof_{}_{word} == cg_proof_{}_{word};", left.ordinal(), right.ordinal())));
                }
                let result = if negate {
                    format!("!({accumulator})")
                } else {
                    accumulator
                };
                assert!(source.contains(&format!(
                    "let cg_proof_{}: bool = {result};",
                    output.ordinal()
                )));
                let arguments = &executable.identity.arguments;
                assert_eq!(arguments.len(), 6);
                for (index, arg) in arguments.iter().enumerate() {
                    assert_eq!(arg.identifier, draw_binding(index));
                    let expected = if index % 3 == 0 {
                        (0, 12)
                    } else {
                        (i64::MIN, i64::MAX)
                    };
                    assert_eq!((arg.minimum, arg.maximum), expected);
                }
                let read = [left.site().unwrap(), right.site().unwrap()];
                let ranges = [left, right].map(|slot| {
                    material
                        .plan()
                        .manifest()
                        .find_map(|(representation, layout)| {
                            (representation.slots() == [*slot])
                                .then(|| layout.draw.clone().unwrap())
                        })
                        .unwrap()
                });
                let assertion = executable.program_checks().unwrap().assertion_message();
                let check = format!(": \"\"{assertion}\"\"\n");
                for (texts, equal) in [
                    (["", ""], true),
                    (["", "\0"], false),
                    (["a", "b"], false),
                    (["é€𐀀", "é€𐀀"], true),
                    (["é€𐀀", "é€𐀁"], false),
                    (["é", "e\u{301}"], false),
                ] {
                    let mut words = [Word::I64(0); 6];
                    for (index, text) in texts.into_iter().enumerate() {
                        let value = filament_exact::Value::string(text, &bounds, storage).unwrap();
                        material
                            .plan()
                            .observe(
                                program,
                                read[index],
                                &value,
                                &mut words[ranges[index].clone()],
                            )
                            .unwrap();
                    }
                    if equal == negate {
                        let playback = Playback {
                            source_len: check.len() + 48,
                            harness: "checked_program::check",
                            check_text: "",
                            check_clause: &check,
                            entries: words
                                .iter()
                                .map(|&word| {
                                    let Word::I64(raw) = word else { unreachable!() };
                                    (
                                        RenderedValue {
                                            boolean: None,
                                            integer: Some(raw),
                                        },
                                        raw.to_le_bytes().to_vec(),
                                    )
                                })
                                .collect(),
                        };
                        let values = decode_v2_clause_falsification(
                            &executable,
                            &playback,
                            WitnessDecodeLimits {
                                bytes: 1024,
                                values: 6,
                            },
                            &exec,
                        )
                        .unwrap();
                        assert_eq!(values.len(), 6);
                        for (index, (identifier, value)) in values.into_iter().enumerate() {
                            let WitnessValue::Integer(raw) = value else {
                                panic!("packed String is raw i64")
                            };
                            assert_eq!(identifier, draw_binding(index));
                            assert_eq!(Word::I64(i64::try_from(raw).unwrap()), words[index]);
                        }
                    }
                    let candidate = material.plan().validate_playback(&words).unwrap();
                    let native = goal
                        .evaluate(|site, _| {
                            Eval::Val(
                                material
                                    .plan()
                                    .reify_draw(program, site, candidate)
                                    .unwrap(),
                                (),
                            )
                        })
                        .unwrap();
                    assert!(
                        matches!(native, Eval::Val(GoalValue::Truth(value), ()) if value == (equal != negate))
                    );
                }
            }
        },
    );
}

fn checked_function_job<'a>(
    bare: &BarePackage<'a>,
    name: &str,
    rule: RuleKind,
    bounds: &ExecutionBounds,
    storage: &StorageBudget,
) -> (Occurrence<'a>, ProofJob<'a>, ObligationIdentity) {
    let package = bare.package();
    let function = bare.value_function(name).unwrap();
    let original =
        Occurrence::from_checked(package, &function.node, &function.declaration).unwrap();
    let body = bare
        .value_function_clause(&function, bounds, storage)
        .unwrap()
        .unwrap();
    let claim = body.named_value_occurrence(bounds).unwrap().unwrap();
    let key =
        fsl_package::wire_id::try_structural_id_bounded(claim.node(), bounds, storage).unwrap();
    let selected = Occurrence::from_checked(
        package,
        &key,
        &CheckedOccurrence {
            role: CheckedOccurrenceRole::from_wire(claim.origin().role().as_str()).unwrap(),
            ordinal: claim.origin().ordinal(),
        },
    )
    .unwrap();
    let job = match rule {
        RuleKind::Function => ProofJob::for_function(selected, &function, bounds, storage),
        RuleKind::Value => {
            ProofJob::for_function_value_validity(selected, &function, bounds, storage)
        }
        _ => panic!("fixture imports the two checked function proof roles"),
    }
    .unwrap();
    let obligation = ObligationIdentity::from_claim_occurrence(claim).unwrap();
    (original, job, obligation)
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192", "FR-015-AC-193")]
fn checked_false_value_keeps_assertion_reachability_independent_of_truth() {
    checked_false_value_control(RuleKind::Function, false);
    checked_false_value_control(RuleKind::Value, false);
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-193", "TC-025")]
#[ignore = "requires the installed Kani backend"]
fn checked_program_runs_both_original_proof_roles_serially() {
    checked_false_value_control(RuleKind::Function, true);
    checked_false_value_control(RuleKind::Value, true);
    checked_string_runs_original_equality_and_mutant();
}

fn run_installed_checked_harness(
    executable: &KaniV2ClauseObligationHarness,
    bounds: &ExecutionBounds,
) -> KaniExecutionEvidence {
    let scratch = super::scratch_crate::TemporaryDirectory::new("checked-program");
    let directory = &scratch.path;
    fs::write(
        directory.join("Cargo.toml"),
        concat!(
            "[package]\nname = \"checked-proof-program\"\nversion = \"0.0.0\"\n",
            "edition = \"2021\"\n[workspace]\n",
        ),
    )
    .unwrap();
    fs::write(directory.join("src/lib.rs"), &executable.rust.contents).unwrap();
    let installation = KaniInstallation::discover().expect("installed Kani");
    execute_kani_obligation(&KaniExecutionRequest {
        cancel: bounds.cancel(),
        installation: &installation,
        harness: executable.into(),
        crate_directory: directory,
        target_directory: &directory.join("target"),
        home_directory: None,
    })
    .unwrap()
}

fn checked_string_runs_original_equality_and_mutant() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function healthy using proof_value(left: String, right: String): Boolean pure {
            (left = right) = not (right != left)
        }
        function mutant using proof_value(left: String, right: String): Boolean pure {
            (left = right) = (right != left)
        }"#,
        1 << 26,
        |bare, _, _, original_bounds, storage| {
            let mut limits = *original_bounds.limits();
            limits.text_input_bytes = 64;
            limits.text_scalars = 3;
            let bounds = ExecutionBounds::new(limits, original_bounds.cancel().clone());
            let exec = Exec::route_root(
                &bounds,
                StorageOwner::new(storage.clone(), "test.checked_string_execution"),
            );
            for (name, should_verify) in [("healthy", true), ("mutant", false)] {
                let rule = RuleKind::Value;
                let (original, job, obligation) =
                    checked_function_job(bare, name, rule, &bounds, storage);
                let declarations = OriginalTypes(bare.identities().unwrap());
                let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
                let invocation = Invocation::<(), ()>::InputsOnly;
                let types = SourceReadTypes::project(
                    SourceSelection {
                        origin: MemberOrigin::Function(original),
                        original,
                        rule,
                        scope: &scope,
                        invocation: &invocation,
                    },
                    &declarations,
                    &bounds,
                    storage,
                )
                .unwrap();
                let member = types.member().unwrap();
                let prepared = prepare(&member, &bounds, storage).unwrap();
                let material = KaniMaterial::admit(&prepared).unwrap();
                let goal = material.program().goals().next().unwrap();
                let mut emitter = KaniProgramEmitter::new(
                    goal.evidence(),
                    harness_path(),
                    KaniUnwind::Explicit(1),
                    KaniSolver::Cadical,
                );
                let executable = emitter
                    .emit_harness(
                        &material,
                        &job,
                        obligation,
                        ProofCeilings {
                            memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                            wall_clock: Duration::from_secs(120),
                        },
                    )
                    .unwrap();
                let evidence = run_installed_checked_harness(&executable, &bounds);
                if should_verify {
                    assert_eq!(evidence.outcome, KaniRunOutcome::Verified, "{evidence:?}");
                    continue;
                }
                let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
                    panic!("the authored String mutant must fail: {evidence:?}");
                };
                let limits = WitnessDecodeLimits {
                    bytes: 8192,
                    values: material.plan().draw_count(),
                };
                let playback = parse_assertion_playback(
                    counterexample,
                    executable.identity.harness_symbol.as_str(),
                    executable.identity.module_symbol.as_str(),
                    limits.bytes,
                    limits.values,
                )
                .unwrap();
                let values =
                    decode_v2_clause_falsification(&executable, &playback, limits, &exec).unwrap();
                let words: Vec<_> = values
                    .into_iter()
                    .map(|(_, value)| {
                        let WitnessValue::Integer(raw) = value else {
                            panic!("the checked String encoding draws only raw i64s");
                        };
                        Word::I64(i64::try_from(raw).unwrap())
                    })
                    .collect();
                let candidate = material.plan().validate_playback(&words).unwrap();
                let native = goal.evaluate(|site, _| {
                    let value = material
                        .plan()
                        .reify_draw(material.program(), site, candidate)
                        .expect("the original admitted String input");
                    Eval::Val(value, ())
                });
                assert!(matches!(
                    native.unwrap(),
                    Eval::Val(GoalValue::Truth(false), ())
                ));
            }
        },
    );
}

fn checked_false_value_control(rule: RuleKind, run_backend: bool) {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function completed using proof_value(input: Boolean): Boolean pure {
            if input then (let inverse = not input in inverse) else input = false
        }
        function sibling using proof_value(input: Boolean): Boolean pure {
            if input then (let inverse = not input in inverse) else input = false
        }"#,
        1 << 26,
        |bare, _, _, bounds, storage| {
            let (original, job, obligation) =
                checked_function_job(bare, "completed", rule, bounds, storage);
            let declarations = OriginalTypes(bare.identities().unwrap());
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Function(original),
                    original,
                    rule,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let prepared = prepare(&member, bounds, storage).unwrap();
            let material = KaniMaterial::admit(&prepared).unwrap();
            let goal = material.program().goals().next().unwrap();
            let (goal_kind, obligation_kind) = match rule {
                RuleKind::Function => (GoalKind::Definedness, ObligationKind::Definedness),
                RuleKind::Value => (GoalKind::Truth, ObligationKind::ValueClause),
                _ => unreachable!(),
            };
            assert_eq!(goal.kind(), goal_kind);
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let emitted = emitter.emit(&material).unwrap();
            assert_eq!(emitted.goal(), goal.evidence());
            let checks = emitted.checks();
            assert_eq!(
                checks.cover_role(),
                CoverRole::AssertionReached(goal.evidence().goal())
            );
            assert_eq!(checks.cover_line() + 1, checks.assertion_line());
            let contents = &emitted.rust().contents;
            syn::parse_file(contents).expect("the existing writer emits valid Rust");
            let condition = goal.condition().ordinal();
            assert!(contents.contains(&format!("let cg_proof_{condition}: bool = if cg_proof_")));
            assert!(contents.contains("} else {"));
            assert!(contents.contains(" = !cg_proof_"));
            assert!(contents.contains(" == cg_proof_"));
            match goal_kind {
                GoalKind::Definedness => assert_statement_order(
                    contents,
                    &format!("kani::cover!(Some(cg_proof_{condition}).is_some()"),
                    &format!("assert!(Some(cg_proof_{condition}).is_some()"),
                ),
                GoalKind::Truth => assert_statement_order(
                    contents,
                    &format!("kani::cover!(Some(cg_proof_{condition}).is_some()"),
                    &format!("assert!(cg_proof_{condition},"),
                ),
            }
            assert_eq!(contents.matches("kani::any").count(), 1);

            let ceilings = ProofCeilings {
                memory_bytes: NonZeroU64::new(1_000_000_000).unwrap(),
                wall_clock: Duration::from_secs(120),
            };
            let (_, sibling_job, sibling_obligation) =
                checked_function_job(bare, "sibling", rule, bounds, storage);
            assert!(matches!(
                emitter.emit_harness(&material, &sibling_job, sibling_obligation, ceilings),
                Err(ProofRefusal::Admission(refusal)) if refusal.code() == DiagnosticCode::ForeignOwner
            ));
            let other_rule = match rule {
                RuleKind::Function => RuleKind::Value,
                RuleKind::Value => RuleKind::Function,
                _ => unreachable!(),
            };
            let (_, other_job, other_obligation) =
                checked_function_job(bare, "completed", other_rule, bounds, storage);
            assert!(matches!(
                emitter.emit_harness(&material, &other_job, other_obligation, ceilings),
                Err(ProofRefusal::Admission(refusal)) if refusal.code() == DiagnosticCode::ForeignOwner
            ));
            let executable = emitter
                .emit_harness(&material, &job, obligation, ceilings)
                .unwrap();
            assert_eq!(executable.identity.kind, obligation_kind);
            assert_eq!(&executable.identity.clause, job.original().node());
            assert_eq!(executable.program_checks(), Some(checks));
            assert!(executable.has_valid_provenance());
            assert_eq!(executable.rust, *emitted.rust());

            let exec = Exec::route_root(
                bounds,
                StorageOwner::new(storage.clone(), "test.checked_program"),
            );
            let message = format!(": \"\"{}\"\"\n", checks.assertion_message());
            let mut playback = Playback {
                source_len: message.len(),
                harness: "checked_program::check",
                check_text: "",
                check_clause: &message,
                entries: vec![(
                    RenderedValue {
                        boolean: Some(true),
                        integer: None,
                    },
                    vec![1],
                )],
            };
            let limits = WitnessDecodeLimits {
                bytes: 1024,
                values: 1,
            };
            assert_eq!(
                decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                    .unwrap()
                    .len(),
                1,
            );
            playback.check_clause = ": \"\"another assertion\"\"\n";
            assert_eq!(
                decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                    .unwrap_err()
                    .code,
                "cg_witness_assertion_mismatch",
            );
            if run_backend {
                let evidence = run_installed_checked_harness(&executable, bounds);
                match goal_kind {
                    GoalKind::Definedness => {
                        assert_eq!(evidence.outcome, KaniRunOutcome::Verified, "{evidence:?}");
                    }
                    GoalKind::Truth => {
                        let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
                            panic!("the original truth assertion must fail: {evidence:?}");
                        };
                        let limits = WitnessDecodeLimits {
                            bytes: 8192,
                            values: 1,
                        };
                        let playback = parse_assertion_playback(
                            counterexample,
                            executable.identity.harness_symbol.as_str(),
                            executable.identity.module_symbol.as_str(),
                            limits.bytes,
                            limits.values,
                        )
                        .unwrap();
                        let values =
                            decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                                .unwrap();
                        let [(_, WitnessValue::Boolean(input))] = values.as_slice() else {
                            panic!("the selected Program draws one Boolean");
                        };
                        let words = [Word::Boolean(*input)];
                        let candidate = material.plan().validate_playback(&words).unwrap();
                        let native = goal.evaluate(|site, _| {
                            let value = material
                                .plan()
                                .reify_draw(material.program(), site, candidate)
                                .expect("the original typed input");
                            Eval::Val(value, ())
                        });
                        assert!(matches!(
                            native.unwrap(),
                            Eval::Val(GoalValue::Truth(false), ())
                        ));
                    }
                }
                assert!(matches!(
                    evidence.symbolic_arguments.as_slice(),
                    [argument] if argument.bounds == SymbolicBounds::Boolean
                ));
            }

            let fresh = prepare(&member, bounds, storage).unwrap();
            let fresh_material = KaniMaterial::admit(&fresh).unwrap();
            assert!(matches!(
                emitter.emit(&fresh_material),
                Err(ProofRefusal::Admission(refusal)) if refusal.code() == DiagnosticCode::ForeignOwner
            ));
        },
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192", "FR-015-AC-193")]
fn checked_false_precondition_keeps_its_vacuous_premise_cover() {
    with_proof_observation(
        "pre Impossible using v on M::Node::visit { false }",
        |bare, observation, _, bounds, storage| {
            let package = bare.package();
            let requirement = package
                .requirement_items()
                .iter()
                .find(|row| {
                    row.occurrence.role == CheckedOccurrenceRole::Claim
                        && matches!(&row.record, Some(RequirementRecord::OperationContract(_)))
                })
                .unwrap();
            let original =
                Occurrence::from_checked(package, &requirement.claim, &requirement.occurrence)
                    .unwrap();
            let declarations = OriginalTypes(bare.identities().unwrap());
            let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Requirement(requirement),
                    original,
                    rule: RuleKind::Precondition,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let observed = observation.member(&member, bounds, storage).unwrap();
            let prepared = prepare(&observed, bounds, storage).unwrap();
            let material =
                KaniMaterial::admit_observed(&prepared, observed.population_scope()).unwrap();
            let program = material.program();
            let goal = program.goals().next().unwrap();
            let entry = &program.blocks()[program.entry().ordinal() as usize];
            let cover = entry
                .body()
                .iter()
                .find(|instruction| {
                    matches!(instruction.operation(), Op::Cover(CoverRole::PremiseTruth))
                })
                .unwrap();
            assert_eq!(cover.inputs(), &[goal.condition()]);
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let emitted = emitter.emit(&material).unwrap();
            let checks = emitted.checks();
            assert_eq!(checks.cover_role(), CoverRole::PremiseTruth);
            assert_eq!(checks.assertion_line() + 1, checks.cover_line());
            let contents = &emitted.rust().contents;
            let condition = goal.condition().ordinal();
            assert!(contents.contains(&format!("let cg_proof_{condition}: bool = false;")));
            assert_statement_order(
                contents,
                &format!("assert!(Some(cg_proof_{condition}).is_some()"),
                &format!("kani::cover!(cg_proof_{condition},"),
            );
        },
    );
}
