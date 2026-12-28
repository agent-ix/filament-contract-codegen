// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render authored checked obligations through the ordinary Kani writer.

use std::{
    fs,
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::Duration,
};

use filament_codegen_core::core::{
    identity::HarnessPath,
    physical_layout::Word,
    proof_material::{
        draw_binding, prepare, Invocation, KaniMaterial, MemberOrigin, Occurrence, RuleKind,
        SourceNominalBindings, SourceReadTypes, SourceSelection,
    },
};
use filament_codegen_kani_gen::kani::{
    abi::{KaniSolver, KaniUnwind},
    generate::checked_program::KaniProgramEmitter,
    identity::{ObligationKind, ProofCeilings, SymbolicArgumentBounds, SymbolicBounds},
};
use filament_contract_codegen::{
    execute_kani_obligation,
    kani::{
        output::playback::{
            parse_assertion_playback, Playback, RenderedValue, WitnessDecodeLimits,
        },
        run::{
            capture::{KaniLaunchCapture, KaniLaunchObserver, KaniLaunchPhase},
            launch::LaunchOutcome,
        },
    },
    replay::witness::decode_v2_clause_falsification,
    KaniExecutionEvidence, KaniExecutionRequest, KaniInstallation, KaniRunOutcome,
    KaniV2ClauseObligationHarness,
};
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrence, CheckedOccurrenceRole, CheckedPackageV2, RequirementRecord,
    SelectedExactIdentities,
};
use filament_exact::{Bounds as ExecutionBounds, NodeKey, PopulationId, StorageBudget, ValueType};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_package::{proof::ProofJob, AnalysisView as _, BarePackage, ObligationIdentity};
use fsl_proof_ir::{
    goal::{GoalKind, GoalValue},
    law::{Law, OperationId},
    shape::{Declarations, DomainSite, Nominal, ReferenceDomain, Shape},
    term::{Bounds, CoverRole, DiagnosticCode, Emit, Eval, Op, ProofRefusal},
    visit::Edge,
};
use fsl_replay_base::witness::WitnessValue;
use ix_trace_rs::trace;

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
#[trace("FR-015-AC-196", "FR-015-AC-192")]
fn checked_union_case_prints_the_original_selected_payload_arms() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"union Flag { Empty, Present(Boolean), Invert(Boolean) }
        function inspect using proof_value(flag: Flag): Boolean pure {
            case flag { Invert(inverted): not inverted; Empty: false; Present(shown): shown; }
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
            let [_, checked_cases @ ..] = switch.checked_operands().unwrap() else {
                panic!("a checked case retains its scrutinee and arms");
            };
            let checked_names: Vec<_> = checked_cases
                .iter()
                .map(|case| match case {
                    filament_contract_model::CheckedTerm::Binding { name, .. } => name.as_ref(),
                    _ => panic!("a checked arm retains its member binding"),
                })
                .collect();
            assert_eq!(checked_names, ["Empty", "Present", "Invert"]);
            assert_eq!(arm_names, checked_names);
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
            let guard = |tag: fsl_proof_ir::shape::Tag| {
                format!(
                    "if cg_proof_{}_0 == {}_i64 {{",
                    selector.ordinal(),
                    tag.position()
                )
            };
            let first_arm = source.find(&guard(tags[0])).unwrap();
            let second_arm = source.find(&guard(tags[1])).unwrap();
            let first_else = first_arm + source[first_arm..].find("} else {").unwrap();
            assert!(
                first_else < second_arm,
                "Rust follows the admitted case order"
            );
            let final_arm = second_arm + source[second_arm..].find("} else {").unwrap();
            let final_arm_end = final_arm
                + source[final_arm..]
                    .find("\n}")
                    .expect("final arm body closes");
            let branches = [
                &source[first_arm..first_else],
                &source[second_arm..final_arm],
                &source[final_arm..final_arm_end],
            ];
            for (index, ((&tag, name), branch)) in
                tags.iter().zip(arm_names).zip(branches).enumerate()
            {
                let fields = arms[tag.position() as usize].payload();
                let (block, captures) = &switch.children()[index];
                let formals =
                    &program.blocks()[block.ordinal() as usize].params()[captures.len()..];
                if name == "Empty" {
                    assert!(fields.is_empty() && formals.is_empty());
                    assert!(branch.contains(": bool = false;"));
                    continue;
                }
                let ([field], [formal]) = (fields, formals) else {
                    panic!("each nonempty checked arm has one Boolean payload");
                };
                let (_, lane) = layout
                    .physical
                    .children(0)
                    .find(|(_, child)| child.edge == Some(Edge::Payload(tag, field.name())))
                    .expect("the original field has a physical payload lane");
                let formal = format!("cg_proof_{}", formal.0.ordinal());
                let binding = format!(
                    "let {formal}: bool = cg_proof_{}_{};",
                    selector.ordinal(),
                    lane.words.start,
                );
                assert!(
                    branch.contains(&binding),
                    "arm must bind its own payload: {binding}"
                );
                assert_eq!(source.matches(&binding).count(), 1);
                if name == "Invert" {
                    assert!(branch.contains(&format!(" = !{formal};")));
                } else {
                    assert_eq!(name, "Present");
                    assert!(branch.lines().any(|line| line.trim() == formal));
                }
            }
            assert_eq!(
                source.matches("kani::any").count(),
                material.plan().draw_count() + 1,
            );
        },
    );
}

fn assert_statement_order(contents: &str, first: &str, second: &str) {
    let mut lines = contents.lines().skip_while(|line| !line.starts_with(first));
    assert!(lines.next().is_some(), "missing statement {first}");
    assert!(lines.next().is_some_and(|line| line.starts_with(second)));
}

fn playback_boolean(value: bool) -> (RenderedValue, Vec<u8>) {
    (
        RenderedValue {
            boolean: Some(value),
            integer: None,
        },
        vec![u8::from(value)],
    )
}

#[test]
#[trace("FR-015-AC-196", "FR-038-AC-4", "FR-060-AC-4")]
fn checked_integer_comparisons_decode_original_offset_words() {
    let minimum = i128::MIN;
    let maximum = i128::MAX;
    let declarations = format!(
        "function equal using proof_value(n: Int[0, 0], m: Int[0, 0]): Boolean pure {{ n = m }}
        function unequal using proof_value(z: Boolean, n: Int[-2, 9], m: Int[-2, 9]): Boolean pure {{ n != m }}
        function less using proof_value(n: Int[{minimum}, {maximum}]): Boolean pure {{ n < 0 }}
        function at_most using proof_value(n: Int[0, 9]): Boolean pure {{ n <= 9 }}
        function greater using proof_value(n: Int[{minimum}, {maximum}]): Boolean pure {{ n > 0 }}
        function at_least using proof_value(n: Int[-2, 9]): Boolean pure {{ n >= 0 }}"
    );
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        &declarations,
        1 << 26,
        |bare, _, _, bounds, storage| {
            for (name, operation, operator, lower, limit, words, literal) in [
                ("at_most", OperationId::IntegerLe, "<=", 0, 9, 1, 9),
                ("equal", OperationId::IntegerEq, "==", 0, 0, 0, 0),
                ("unequal", OperationId::IntegerNe, "!=", -2, 11, 1, 9),
                (
                    "less",
                    OperationId::IntegerLt,
                    "<",
                    minimum,
                    u128::MAX,
                    2,
                    0,
                ),
                (
                    "greater",
                    OperationId::IntegerGt,
                    ">",
                    minimum,
                    u128::MAX,
                    2,
                    0,
                ),
                ("at_least", OperationId::IntegerGe, ">=", -2, 11, 1, 0),
            ] {
                let (original, job, obligation) =
                    checked_function_job(bare, name, RuleKind::Value, bounds, storage);
                let bindings = SourceNominalBindings::admit(
                    original,
                    bare.identities().unwrap(),
                    bounds,
                    storage,
                )
                .expect("the checked comparison's source declarations");
                let views = bindings
                    .views()
                    .expect("the checked comparison's source views");
                let declarations = views.declarations();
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
                let prepared = prepare(&member, bounds, storage).unwrap_or_else(|error| {
                    panic!("prepare original comparison {name}: {error:?}")
                });
                let material = KaniMaterial::admit(&prepared)
                    .unwrap_or_else(|error| panic!("admit original comparison {name}: {error:?}"));
                let program = material.program();
                let goal = program.goals().next().unwrap();
                let entry = &program.blocks()[program.entry().ordinal() as usize];
                let applied = entry.body().iter().find(|instruction| {
                    matches!(instruction.operation(), Op::Apply(law)
                        if matches!(program.law(*law), Some(Law::Catalog(law)) if law.operation() == operation))
                }).unwrap();
                let [left, right] = applied.inputs() else {
                    panic!("binary checked integer comparison")
                };
                let layout = |slot| {
                    material
                        .plan()
                        .manifest()
                        .find(|(representation, _)| representation.slots() == [slot])
                        .map(|(_, site)| site)
                        .unwrap()
                };
                let site = layout(*left);
                let offset = site.physical.nodes()[0].integer_offset().unwrap();
                assert_eq!(offset.minimum(), lower);
                assert_eq!(offset.maximum_offset(), limit);
                let first_integer_draw = usize::from(name == "unequal");
                let sibling = matches!(operation, OperationId::IntegerEq | OperationId::IntegerNe);
                let draw_end = first_integer_draw + words;
                assert_eq!(site.draw, Some(first_integer_draw..draw_end));
                if name == "at_most" {
                    let constant = layout(*right);
                    let shape = program.slot_shape(*right).unwrap();
                    assert_eq!(program.shape_domain(shape), Some(&ValueType::Integer));
                    let offset = constant.physical.nodes()[0].integer_offset().unwrap();
                    assert_eq!(offset.minimum(), literal);
                    assert_eq!(offset.maximum_offset(), 0);
                    assert!(offset.words().is_empty());
                    assert!(constant.draw.is_none());
                }
                let draw_count = draw_end + if sibling { words } else { 0 };
                if sibling {
                    let site = layout(*right);
                    let offset = site.physical.nodes()[0].integer_offset().unwrap();
                    assert_eq!(offset.minimum(), lower);
                    assert_eq!(offset.maximum_offset(), limit);
                    assert_eq!(site.draw, Some(draw_end..draw_count));
                }
                let mut emitter = KaniProgramEmitter::new(
                    goal.evidence(),
                    harness_path(),
                    KaniUnwind::Explicit(1),
                    KaniSolver::Cadical,
                );
                let harness = emitter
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
                let source = &harness.rust.contents;
                let lhs = format!("cg_proof_{}", left.ordinal());
                let rhs = format!("cg_proof_{}", right.ordinal());
                let low_draw = draw_binding(first_integer_draw);
                let high_draw = draw_binding(first_integer_draw + 1);
                match words {
                    0 => assert!(source.contains(&format!("let {lhs}: i128 = {lower}_i128;"))),
                    1 => assert!(source.contains(&format!(
                        "let {lhs}: i128 = ({lower}_i128).wrapping_add_unsigned(({low_draw} as u64) as u128);"
                    ))),
                    2 => assert!(source.contains(&format!(
                        "let {lhs}: i128 = ({lower}_i128).wrapping_add_unsigned((((({high_draw}) as i128) << 64) | ((({low_draw}) as u64) as i128)) as u128);"
                    ))),
                    _ => unreachable!("integer offsets have at most two words"),
                }
                if sibling && words == 1 {
                    let right_draw = draw_binding(draw_end);
                    assert!(source.contains(&format!(
                        "let {rhs}: i128 = ({lower}_i128).wrapping_add_unsigned(({right_draw} as u64) as u128);"
                    )));
                } else {
                    assert!(source.contains(&format!("let {rhs}: i128 = {literal}_i128;")));
                }
                assert!(source.contains(&format!(" = ({lhs} {operator} {rhs});")));
                assert_eq!(source.matches("kani::any").count(), draw_count + 1);
                assert_eq!(harness.identity.arguments.len(), draw_count);
                for (position, argument) in harness.identity.arguments.iter().enumerate() {
                    assert_eq!(argument.identifier, draw_binding(position));
                    let expected = match (position < first_integer_draw, i64::try_from(limit)) {
                        (true, _) => (0, 1),
                        (false, Ok(limit)) => (0, limit),
                        (false, Err(_)) => (i64::MIN, i64::MAX),
                    };
                    assert_eq!((argument.minimum, argument.maximum), expected);
                }
                if words == 2 {
                    assert!(harness.identity.value_clause.is_none());
                } else {
                    let scope = harness.identity.value_clause.as_ref().unwrap();
                    assert_eq!(&scope.declaration, original.node());
                    assert_eq!(&scope.occurrence.node_id, job.original().node());
                    assert_eq!(scope.occurrence.role, job.original().site().role);
                    assert_eq!(scope.occurrence.ordinal, job.original().site().ordinal);
                    let mut expected = Vec::new();
                    if first_integer_draw == 1 {
                        expected.push(SymbolicArgumentBounds {
                            identifier: "z".to_owned(),
                            bounds: SymbolicBounds::Boolean,
                        });
                    }
                    let domain = SymbolicBounds::Integer {
                        minimum: i64::try_from(lower).unwrap(),
                        maximum: i64::try_from(lower.checked_add_unsigned(limit).unwrap()).unwrap(),
                    };
                    expected.push(SymbolicArgumentBounds {
                        identifier: "n".to_owned(),
                        bounds: domain.clone(),
                    });
                    if sibling {
                        expected.push(SymbolicArgumentBounds {
                            identifier: "m".to_owned(),
                            bounds: domain,
                        });
                    }
                    assert_eq!(scope.parameters, expected);
                    let record: serde_json::Value =
                        serde_json::from_str(&harness.record.contents).unwrap();
                    assert_eq!(
                        record["identity"]["valueClause"],
                        serde_json::to_value(scope).unwrap()
                    );
                }
                assert!(harness.program_checks().is_some());
                assert!(harness.has_valid_provenance());
            }
        },
    );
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
            assert_eq!(source.matches("kani::any").count(), 3);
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
#[trace("FSpec-FR-840-AC-3")]
fn checked_branch_reifies_only_the_reached_option_fault() {
    use filament_contract_model::{CheckedPackageReadLimits, CheckedPackageV2ReadResult};
    use filament_semantic_value::checking::CheckMode;
    use fsl_package_read::{source_read::identity_rows, BareSupply};
    use fsl_replay::{spine, DependencyInput, SourceIdentity, SpineLimits};

    let source = r#"language "ix:native" edition "1-draft";
        profile proof_value = "filament.value.complete/v1";
        function guarded using proof_value(input: Option<Boolean>): Boolean pure {
            if present(input) then value(input) else true
        }
        function inverted using proof_value(input: Option<Boolean>): Boolean pure {
            if present(input) then true else value(input)
        }"#;
    let bounds = &ExecutionBounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = &StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 26);
    let limits = SpineLimits::default();
    let parsed = spine::parse(
        &spine::ParseRequest {
            source: &SourceIdentity::new("agent-ix", "checked-branch"),
            path: "checked-branch.native",
            bytes: source.as_bytes(),
        },
        limits.source,
        bounds.cancel(),
    )
    .unwrap()
    .into_value();
    let models = spine::select(&parsed, &Default::default(), limits.model, bounds, storage)
        .unwrap()
        .into_value();
    let checked = spine::check(
        &parsed,
        spine::UnitCheckOptions {
            check_mode: Some(CheckMode::Kernel),
            ..spine::UnitCheckOptions::new(
                "checked-branch".to_owned(),
                &models,
                &DependencyInput::default(),
                limits,
                bounds,
                storage,
            )
        },
    )
    .unwrap()
    .into_value();
    let emitted = spine::package(&checked, limits.package, bounds.cancel())
        .unwrap()
        .into_value();
    let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
        emitted.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        emitted.evidence(),
    ) else {
        panic!("the emitted Kernel-mode branch fixture admits");
    };
    let identities = identity_rows(emitted.emission(), &package, bounds, storage).unwrap();
    let bare = BarePackage::new(&package)
        .with_supply(
            BareSupply {
                identities: &identities,
                equality: None,
            },
            bounds,
            storage,
        )
        .unwrap();
    let declarations = OriginalTypes(bare.identities().unwrap());
    let scope = Bounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    for name in ["guarded", "inverted"] {
        let rule = RuleKind::Value;
        let (original, _, _) = checked_function_job(&bare, name, rule, bounds, storage);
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
        let program = material.program();
        let goal = program.goals().next().unwrap();
        let [read] = program.read_site_ids() else {
            panic!("the original Option argument has one read");
        };
        let playback = material
            .plan()
            .validate_playback(&[Word::I64(0), Word::Boolean(false)])
            .unwrap();
        let result = goal
            .evaluate(|site, _| {
                assert_eq!(site, *read);
                Eval::Val(
                    material.plan().reify_draw(program, site, playback).unwrap(),
                    (),
                )
            })
            .unwrap();
        let (projection_site, projection_law) = program
            .site_instructions()
            .find_map(|site| {
                let Op::Apply(law) = site.operation() else {
                    return None;
                };
                let Law::Catalog(operation) = program.law(*law)? else {
                    return None;
                };
                (operation.operation() == OperationId::OptionValue).then_some((site.id(), *law))
            })
            .expect("the original payload projection has a checked site");
        if name == "guarded" {
            assert!(matches!(result, Eval::Val(GoalValue::Truth(true), ())));
        } else {
            assert!(matches!(
                result,
                Eval::Undefined(
                    site,
                    fsl_proof_ir::term::Cause::Semantic(
                        law,
                        filament_exact::SemanticStop::Undefined(
                            filament_exact::Undefined::NoneValue
                        )
                    )
                ) if site == projection_site && law == projection_law
            ));
        }
    }
}

#[test]
#[trace("FR-015-AC-196", "FR-015-AC-192")]
fn checked_nested_union_case_uses_its_original_inner_tag_lane() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"union Inner { No, Yes(Boolean) }
        union Outer { Empty, Nested(Inner) }
        function inspect using proof_value(input: Outer): Boolean pure {
            case input {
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
                material.plan().draw_count() + 1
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
                assert_eq!(source.matches("kani::any").count(), 5);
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
                                .chain([playback_boolean(true)])
                                .collect(),
                        };
                        let decoded = decode_v2_clause_falsification(
                            &executable,
                            &playback,
                            WitnessDecodeLimits {
                                bytes: 1024,
                                values: 5,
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
                assert_eq!(source.matches("kani::any()").count(), 7);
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
                                .chain([playback_boolean(true)])
                                .collect(),
                        };
                        let values = decode_v2_clause_falsification(
                            &executable,
                            &playback,
                            WitnessDecodeLimits {
                                bytes: 1024,
                                values: 7,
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

#[test]
#[trace("FR-015-AC-196", "FR-060-AC-6")]
fn checked_option_string_inequality_reads_only_the_guarded_original_payload() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"function distinct using proof_value(input: Option<String>, other: String): Boolean pure {
            if present(input) then value(input) != other else false
        }"#,
        1 << 26,
        |bare, _, _, original_bounds, storage| {
            let mut limits = *original_bounds.limits();
            limits.text_input_bytes = 64;
            limits.text_scalars = 3;
            let bounds = ExecutionBounds::new(limits, original_bounds.cancel().clone());
            let (original, job, obligation) =
                checked_function_job(bare, "distinct", RuleKind::Value, &bounds, storage);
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
            let [option, plain] = program.read_site_ids() else {
                panic!("two original draws")
            };
            let layout = |site| {
                material
                    .plan()
                    .manifest()
                    .find(|(representation, _)| representation.site() == site)
                    .unwrap()
            };
            let (option_rep, option_layout) = layout(*option);
            let (plain_rep, plain_layout) = layout(*plain);
            let option_range = option_layout.draw.as_ref().unwrap();
            let plain_range = plain_layout.draw.as_ref().unwrap();
            let (_, payload) = option_layout.physical.children(0).next().unwrap();
            assert_eq!(payload.words, 1..4);
            let mut emitter = KaniProgramEmitter::new(
                goal.evidence(),
                harness_path(),
                KaniUnwind::Explicit(1),
                KaniSolver::Cadical,
            );
            let harness = emitter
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
            let rust = &harness.rust.contents;
            syn::parse_file(rust).unwrap();
            let branch = rust.find(" = if cg_proof_").unwrap();
            let alternate = branch + rust[branch..].find("} else {").unwrap();
            for (left, right) in payload.words.clone().zip(0..3) {
                let comparison = format!(
                    "cg_proof_{}_{left} == cg_proof_{}_{right}",
                    option_rep.slots()[0].ordinal(),
                    plain_rep.slots()[0].ordinal()
                );
                assert!(rust[branch..alternate].contains(&comparison));
                assert_eq!(rust.matches(&comparison).count(), 1);
            }
            let arguments = &harness.identity.arguments;
            let length = &arguments[option_range.start + payload.words.start];
            assert_eq!((length.minimum, length.maximum), (0, 12));
            let bytes = &arguments[option_range.start + payload.words.start + 1];
            assert_eq!((bytes.minimum, bytes.maximum), (i64::MIN, i64::MAX));
            for (present, left, right, expected) in
                [(0, 0, 1, false), (1, 1, 1, false), (1, 1, 2, true)]
            {
                let mut words = vec![Word::I64(0); material.plan().draw_count()];
                words[option_range.start] = Word::I64(present);
                words[option_range.start + payload.words.start] = Word::I64(present);
                words[option_range.start + payload.words.start + 1] = Word::I64(left);
                words[plain_range.start] = Word::I64(1);
                words[plain_range.start + 1] = Word::I64(right);
                let playback = material.plan().validate_playback(&words).unwrap();
                let actual = goal
                    .evaluate(|site, _| {
                        Eval::Val(
                            material.plan().reify_draw(program, site, playback).unwrap(),
                            (),
                        )
                    })
                    .unwrap();
                assert!(
                    matches!(actual, Eval::Val(GoalValue::Truth(value), ()) if value == expected)
                );
            }
        },
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-060-AC-6")]
fn constructor_copies_boolean_payload_after_a_multiword_sibling() {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        r#"union Mixed { Empty, Item(String, Option<Boolean>) }
        union Wrapper { Empty, Item(Option<Boolean>) }
        function inspect using proof_value(input: Mixed): Boolean pure {
            case input {
                Empty: false;
                Item(text, flag): let wrapped = Wrapper::Item(flag) in
                    case wrapped { Empty: false; Item(inner): if present(inner) then value(inner) else false; };
            }
        }"#,
        1 << 26,
        |bare, _, _, original_bounds, storage| {
            let mut limits = *original_bounds.limits();
            limits.text_input_bytes = 64;
            limits.text_scalars = 8;
            let bounds = ExecutionBounds::new(limits, original_bounds.cancel().clone());
            let (original, job, obligation) =
                checked_function_job(bare, "inspect", RuleKind::Value, &bounds, storage);
            let bindings = SourceNominalBindings::admit(
                original,
                bare.identities().unwrap(),
                &bounds,
                storage,
            )
            .unwrap();
            let views = bindings.views().unwrap();
            let package = original.package();
            let wrapper = package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.declaration
                        .as_ref()
                        .and_then(|declaration| declaration.qualified_name.last())
                        .is_some_and(|name| name.as_ref() == "Wrapper")
                })
                .expect("the authored Wrapper declaration");
            let wrapper_type = package
                .project_exact_type_bounded(
                    &wrapper.node_id,
                    bare.identities().unwrap(),
                    &bounds,
                    storage,
                )
                .unwrap();
            let declarations = ConstructorTypeLoan {
                package,
                declaration: &wrapper.node_id,
                domain: wrapper_type.value_type(),
                declarations: views.declarations(),
            };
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
            let [site] = program.read_site_ids() else {
                panic!("one original mixed union draw")
            };
            let (input, layout) = material
                .plan()
                .manifest()
                .find(|(representation, _)| representation.site() == *site)
                .unwrap();
            let mut children = layout.physical.children(0);
            let (_, text) = children.next().unwrap();
            let (flag_index, flag) = children.next().unwrap();
            assert!(text.words.len() > 1);
            assert!(
                flag.words.start > flag.subtree_end,
                "old node/word coordinates give a reversed range"
            );
            let (_, inner) = layout.physical.children(flag_index).next().unwrap();
            let ctor = program
                .blocks()
                .iter()
                .flat_map(|block| block.body())
                .find(|instruction| matches!(instruction.operation(), Op::Construct(_)))
                .unwrap();
            let [(output, _)] = ctor.outputs() else {
                panic!("one original constructor result")
            };
            let [payload] = ctor.inputs() else {
                panic!("Wrapper::Item takes the original Option payload")
            };
            assert!(matches!(
                program
                    .slot_shape(*payload)
                    .and_then(|shape| program.shape(shape)),
                Some(Shape::Sum {
                    declaration: fsl_proof_ir::shape::SumDeclaration::Option,
                    ..
                })
            ));
            let (_, built) = material
                .plan()
                .manifest()
                .find(|(representation, _)| representation.slots() == [*output])
                .unwrap();
            let (destination, dest_flag) = built.physical.children(0).next().unwrap();
            let (_, dest_inner) = built.physical.children(destination).next().unwrap();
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
            syn::parse_file(source).unwrap();
            for (from, to, primitive) in [
                (flag.words.start, dest_flag.words.start, "i64"),
                (inner.words.start, dest_inner.words.start, "bool"),
            ] {
                assert!(source.contains(&format!(
                    "let cg_proof_{}_{to}: {primitive} = cg_proof_{}_{from};",
                    output.ordinal(),
                    input.slots()[0].ordinal()
                )));
            }
        },
    );
}

struct ConstructorTypeLoan<'a, D> {
    package: &'a CheckedPackageV2,
    declaration: &'a CheckedNodeId,
    domain: &'a ValueType,
    declarations: D,
}

impl<'a, D: Declarations<'a>> Declarations<'a> for ConstructorTypeLoan<'a, D> {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        self.declarations.exact_identities()
    }

    fn inferred_type(
        &self,
        package: &'a CheckedPackageV2,
        subject: &CheckedNodeId,
    ) -> Option<&'a ValueType> {
        if !std::ptr::eq(self.package, package) {
            return None;
        }
        let key = package.structural_key(subject)?;
        std::ptr::eq(key, package.structural_key(self.declaration)?).then_some(self.domain)
    }

    fn nominal(&self, key: &NodeKey) -> Option<Nominal<'a>> {
        self.declarations.nominal(key)
    }

    fn reference(
        &self,
        site: DomainSite<'_, 'a>,
    ) -> Result<Option<ReferenceDomain<'a>>, ProofRefusal<'a>> {
        self.declarations.reference(site)
    }

    fn population(
        &self,
        site: DomainSite<'_, 'a>,
    ) -> Result<Option<(&'a ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        self.declarations.population(site)
    }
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
#[trace("FR-015-AC-196", "FR-015-AC-192", "FR-015-AC-193", "TC-025")]
#[ignore = "requires the installed Kani backend"]
fn checked_program_runs_both_original_proof_roles_serially() {
    checked_false_value_control(RuleKind::Function, true);
    checked_false_value_control(RuleKind::Value, true);
    checked_rule_runs_original_and_mutant(
        "String equality",
        r#"function healthy using proof_value(left: String, right: String): Boolean pure {
            (left = right) = not (right != left)
        }
        function mutant using proof_value(left: String, right: String): Boolean pure {
            (left = right) = (right != left)
        }"#,
        Some(3),
    );
    checked_rule_runs_original_and_mutant(
        "union case",
        r#"union Flag { Empty, Present(Boolean), Invert(Boolean) }
        function healthy using proof_value(flag: Flag): Boolean pure {
            case flag { Invert(inverted): not inverted or inverted; Empty: true;
                        Present(shown): shown or not shown; }
        }
        function mutant using proof_value(flag: Flag): Boolean pure {
            case flag { Invert(inverted): not inverted or inverted; Empty: true;
                        Present(shown): shown; }
        }"#,
        None,
    );
}

#[test]
#[trace("FR-015-AC-196", "FR-060-AC-4", "TC-025")]
#[ignore = "requires the installed Kani backend"]
fn checked_identity_comparisons_replay_an_authored_operand_mutation() {
    for domain in ["UUID", "Timestamp"] {
        let declarations = format!(
            r#"function healthy using proof_value(left: {domain}, right: {domain}): Boolean pure {{
                (left = right) = not (right != left)
            }}
            function mutant using proof_value(left: {domain}, right: {domain}): Boolean pure {{
                (left = right) = not (left != left)
            }}"#,
        );
        checked_rule_runs_original_and_mutant(domain, &declarations, None);
    }
}

fn run_installed_checked_harness(
    executable: &KaniV2ClauseObligationHarness,
    bounds: &ExecutionBounds,
    observer: Option<Arc<dyn KaniLaunchObserver>>,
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
    let installation = match observer {
        Some(observer) => installation.with_launch_observer(observer),
        None => installation,
    };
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

#[derive(Debug, Default)]
struct WitnessExcerpt(Mutex<Option<(Vec<u8>, Vec<u8>)>>);

impl KaniLaunchObserver for WitnessExcerpt {
    fn observe(&self, launch: KaniLaunchCapture<'_>) -> std::io::Result<()> {
        if launch.phase != KaniLaunchPhase::Witness {
            return Ok(());
        }
        if let LaunchOutcome::Completed { streams, .. } = launch.outcome {
            *self.0.lock().unwrap() = Some((
                playback_excerpt(&streams.stdout),
                playback_excerpt(&streams.stderr),
            ));
        }
        Ok(())
    }
}

fn playback_excerpt(output: &[u8]) -> Vec<u8> {
    const START: &[u8] = b"Concrete playback unit test";
    const MAX_BYTES: usize = 4_096;
    const MAX_LINES: usize = 64;
    let start = output
        .windows(START.len())
        .position(|window| window == START)
        .unwrap_or_else(|| output.len().saturating_sub(MAX_BYTES));
    let available = &output[start..];
    let available = &available[..available.len().min(MAX_BYTES)];
    let len: usize = available
        .split_inclusive(|byte| *byte == b'\n')
        .take(MAX_LINES)
        .map(<[u8]>::len)
        .sum();
    available[..len].to_vec()
}

fn checked_rule_runs_original_and_mutant(
    label: &str,
    declarations: &str,
    text_scalars: Option<u64>,
) {
    with_imported_model(
        model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        declarations,
        1 << 26,
        |bare, _, _, original_bounds, storage| {
            let mut limits = *original_bounds.limits();
            if let Some(text_scalars) = text_scalars {
                limits.text_input_bytes = 64;
                limits.text_scalars = text_scalars;
            }
            let bounds = ExecutionBounds::new(limits, original_bounds.cancel().clone());
            let exec = Exec::route_root(
                &bounds,
                StorageOwner::new(storage.clone(), "test.checked_rule_execution"),
            );
            for (name, should_verify) in [("healthy", true), ("mutant", false)] {
                let rule = RuleKind::Value;
                let (original, job, obligation) =
                    checked_function_job(bare, name, rule, &bounds, storage);
                let bindings = SourceNominalBindings::admit(
                    original,
                    bare.identities().unwrap(),
                    &bounds,
                    storage,
                )
                .unwrap();
                let views = bindings.views().unwrap();
                let declarations = views.declarations();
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
                let excerpt = Arc::new(WitnessExcerpt::default());
                let observer =
                    (!should_verify).then(|| Arc::clone(&excerpt) as Arc<dyn KaniLaunchObserver>);
                let evidence = run_installed_checked_harness(&executable, &bounds, observer);
                if should_verify {
                    assert_eq!(
                        evidence.outcome,
                        KaniRunOutcome::Verified,
                        "{label}: {evidence:?}"
                    );
                    continue;
                }
                let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
                    let capture = excerpt.0.lock().unwrap();
                    let Some((stdout, stderr)) = capture.as_ref() else {
                        panic!("the authored {label} mutant must fail: {:?}. No completed witness streams.", evidence.outcome);
                    };
                    let stdout = String::from_utf8_lossy(stdout);
                    let stderr = String::from_utf8_lossy(stderr);
                    panic!(
                        "the authored {label} mutant must fail: {:?}\nWitness stdout excerpt:\n{stdout}\nWitness stderr excerpt:\n{stderr}",
                        evidence.outcome,
                    );
                };
                let limits = WitnessDecodeLimits {
                    bytes: 8192,
                    values: material.plan().draw_count() + 1,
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
                    .map(|(_, value)| match value {
                        WitnessValue::Integer(raw) => Word::I64(i64::try_from(raw).unwrap()),
                        WitnessValue::Boolean(raw) => Word::Boolean(raw),
                        _ => panic!("the checked {label} encoding draws words and Booleans"),
                    })
                    .collect();
                let candidate = material.plan().validate_playback(&words).unwrap();
                let native = goal.evaluate(|site, _| {
                    let value = material
                        .plan()
                        .reify_draw(material.program(), site, candidate)
                        .expect("the original admitted input");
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
            if input then (let input = not input in input) else input = false
        }
        function sibling using proof_value(input: Boolean): Boolean pure {
            if input then (let input = not input in input) else input = false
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
            let selector = checks.assertion_selector();
            match goal_kind {
                GoalKind::Definedness => assert_statement_order(
                    contents,
                    &format!("kani::cover!(!{selector} && (Some(cg_proof_{condition}).is_some())"),
                    &format!("assert!(!{selector} || (Some(cg_proof_{condition}).is_some())"),
                ),
                GoalKind::Truth => assert_statement_order(
                    contents,
                    &format!("kani::cover!(!{selector} && (Some(cg_proof_{condition}).is_some())"),
                    &format!("assert!(!{selector} || (cg_proof_{condition}),"),
                ),
            }
            assert_eq!(contents.matches("kani::any").count(), 2);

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
                entries: vec![playback_boolean(true), playback_boolean(true)],
            };
            let limits = WitnessDecodeLimits {
                bytes: 1024,
                values: 2,
            };
            assert_eq!(
                decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                    .unwrap()
                    .len(),
                1,
            );
            playback.entries[1] = playback_boolean(false);
            assert_eq!(
                decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                    .unwrap_err()
                    .code,
                "cg_witness_assertion_mismatch",
            );
            playback.entries[1] = playback_boolean(true);
            playback.check_clause = ": \"\"another assertion\"\"\n";
            assert_eq!(
                decode_v2_clause_falsification(&executable, &playback, limits, &exec)
                    .unwrap_err()
                    .code,
                "cg_witness_assertion_mismatch",
            );
            if run_backend {
                let evidence = run_installed_checked_harness(&executable, bounds, None);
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
                            values: 2,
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
        |bare, observation, _, original_bounds, storage| {
            // Use the existing proof owner's text limits to bound observed key draws.
            let mut limits = *original_bounds.limits();
            limits.text_input_bytes = 128;
            limits.text_scalars = 128;
            let bounds = &ExecutionBounds::new(limits, original_bounds.cancel().clone());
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
            let selector = checks.assertion_selector();
            assert!(contents.contains(&format!("let cg_proof_{condition}: bool = false;")));
            assert_statement_order(
                contents,
                &format!("assert!(!{selector} || (Some(cg_proof_{condition}).is_some())"),
                &format!("kani::cover!(!{selector} && (cg_proof_{condition}),"),
            );
        },
    );
}
