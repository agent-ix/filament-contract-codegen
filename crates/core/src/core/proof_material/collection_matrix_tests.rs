// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{FieldValue, Integer};

use super::{native_tests::*, *};

#[trace("FR-060-AC-1")]
#[test]
fn nominal_declarations_from_a_separately_admitted_package_refuse() {
    let bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let source = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "record R { ok: Boolean; }\n",
        "function keep using v(x: R): Boolean pure { true }\n",
    );
    let (original_package, identities) = compiled_function(source, &bounds, &storage);
    let (other_package, _) = compiled_function(source, &bounds, &storage);
    let original = original_function(&original_package, "keep");
    let foreign = original_function(&other_package, "keep");
    let bindings = SourceNominalBindings::admit(original, &identities, &bounds, &storage).unwrap();
    let views = bindings.views().unwrap();
    let declarations = views.declarations();
    let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
    let invocation = Invocation::<(), ()>::InputsOnly;
    let original_request = SourceSelection {
        original: foreign,
        origin: MemberOrigin::Function(foreign),
        rule: RuleKind::Function,
        scope: &scope,
        invocation: &invocation,
    };
    let types = SourceReadTypes::project(original_request, &declarations, &bounds, &storage)
        .expect("the independent read has equal structural keys");
    let member = types.member().unwrap();
    assert!(matches!(prepare(&member, &bounds, &storage),
        Err(MaterialError::Proof(ProofRefusal::Admission(diagnostic)))
            if diagnostic.code() == DiagnosticCode::ForeignOwner));
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn checked_enum_draw_uses_admitted_variants_and_rejects_the_spare_tag() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_reads(
        "enum Tone { BLUE, RED, GREEN }",
        "tone: Tone",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let shape = program.site(site).unwrap().shape();
            let Some(Shape::Tag(declaration)) = program.shape(shape) else {
                panic!("original enum declaration")
            };
            let variants: Vec<_> = declaration.variants().collect();
            assert_eq!(variants.len(), 3);
            for (rank, original) in variants.iter().enumerate() {
                let words = [Word::I64(rank as i64)];
                let playback = plan.validate_playback(&words).unwrap();
                let value = plan.reify_draw(program, site, playback).unwrap();
                let Value::Enum(member) = &value else {
                    panic!("original enum member")
                };
                assert_eq!(member.rank() as usize, rank);
                assert_eq!(member.variant(), *original);
                let mut packed = [Word::I64(0)];
                plan.observe(program, site, &value, &mut packed).unwrap();
                assert_eq!(packed, words);
            }
            assert!(matches!(
                plan.validate_playback(&[Word::I64(3)]),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Domain { position: 0 },
                    ..
                })
            ));
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn recursive_optional_record_accepts_exact_depth_and_refuses_one_more() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_depth(
        "record List { head: Int[0, 9]; tail: List?; }",
        "entries: List",
        1,
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = [
                Word::I64(3),
                Word::I64(0),
                Word::I64(3),
                Word::I64(1),
                Word::I64(0),
            ];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Composite(record) = &value else {
                panic!("an admitted List")
            };
            let [FieldValue::Present(Value::Integer(first)), FieldValue::Present(Value::Composite(tail))] =
                record.slots()
            else {
                panic!("the outer List retains its checked tail");
            };
            assert!(
                matches!(tail.slots(), [FieldValue::Present(Value::Integer(second)), FieldValue::Absent] if first == second)
            );
            let mut packed = [Word::I64(0); 5];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            words[3] = Word::I64(0);
            assert!(matches!(
                plan.validate_playback(&words),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Domain { position: 4 },
                    ..
                })
            ));
        },
    );
}

#[trace("FR-060-AC-4")]
#[test]
fn active_recursive_child_has_no_draw_at_depth_zero() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_depth(
        "record Cycle { next: Option<Cycle>; }",
        "cycle: Cycle",
        0,
        &bounds,
        &storage,
        |program, plan| {
            assert_eq!(plan.draw_count(), 2);
            let mut draws = String::new();
            plan.write_draws(&mut draws).unwrap();
            assert!(draws.contains("let cg_active_0: bool = true;"));
            assert!(draws.contains("kani::assume((if cg_active_1 { false }"));
            let base = [Word::I64(0), Word::I64(0)];
            let playback = plan.validate_playback(&base).unwrap();
            assert!(plan
                .reify_draw(program, program.read_site_ids()[0], playback)
                .is_ok());
            assert!(matches!(
                plan.validate_playback(&[Word::I64(1), Word::I64(0)]),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Domain { position: 1 },
                    ..
                })
            ));
        },
    );
}

#[trace("FR-060-AC-4")]
#[test]
fn a_required_cycle_refuses_during_original_source_assembly() {
    use fsl_replay::{AdmittedRefusal, CompileRefusal};

    let bounds = Bounds::new(limits(1 << 20), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    let exec = Exec::route_root(&bounds, StorageOwner::new(storage, "test.required-cycle"));
    let source = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "record Cycle { next: Cycle; }\n",
        "function keep using v(cycle: Cycle): Boolean pure { true }\n",
    );
    let result = compile_admitted(
        CompileRequest::new(
            CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "required-cycle.native"),
                package_name: "required-cycle".to_owned(),
                path: "required-cycle.native",
                bytes: source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    );
    let Err(AdmittedRefusal::Package(refusal)) = result else {
        panic!("the original source assembly refuses the cycle");
    };
    assert_eq!(refusal.cause(), Some("type-mismatch"));
    assert!(matches!(*refusal, CompileRefusal::Assembly { .. }));
    assert!(refusal.region().is_some());
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn a_recursive_union_can_take_its_wrapped_base_case_at_the_depth_boundary() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_depth(
        "union Chain { Stop, Step(Option<Chain>) }",
        "chain: Chain",
        1,
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = [
                Word::I64(1),
                Word::I64(1),
                Word::I64(1),
                Word::I64(0),
                Word::I64(0),
            ];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Union(outer) = &value else {
                panic!("the original Chain")
            };
            let [Value::Option(next)] = outer.payload() else {
                panic!("Step holds its original Option")
            };
            let Some(Value::Union(inner)) = next.payload() else {
                panic!("the first unfolding is live")
            };
            assert!(matches!(inner.payload(), [Value::Option(last)] if last.payload().is_none()));
            let mut packed = [Word::I64(0); 5];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            words[3] = Word::I64(1);
            assert!(matches!(
                plan.validate_playback(&words),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Domain { position: 4 },
                    ..
                })
            ));
        },
    );
}

#[trace("FR-060-AC-1", "FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn authored_nominals_keep_presence_field_order_and_union_payloads() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_reads(
        "record R { amount: Int[0, 7]; flag: Boolean?; }\n\
         tuple Pair(Boolean, Int[0, 7]);\n\
         union Pick { Left(Int[0, 7]), Right(Boolean), Empty }",
        "r: R, p: Pair, u: Pick",
        &bounds,
        &storage,
        |program, plan| {
            let [record, tuple, union, _] = program.read_site_ids() else {
                panic!("three typed original inputs")
            };
            let layouts: Vec<_> = plan
                .manifest()
                .filter_map(|(_, layout)| layout.draw.clone())
                .collect();
            assert_eq!(layouts, [0..3, 3..5, 5..8]);
            let mut words = [
                Word::I64(5),
                Word::I64(0),
                Word::Boolean(false),
                Word::Boolean(true),
                Word::I64(7),
                Word::I64(0),
                Word::I64(6),
                Word::Boolean(false),
            ];
            for (presence, flag, tag, integer, boolean) in [
                (0, true, 0, 6, false),
                (1, false, 1, 0, true),
                (2, false, 2, 0, false),
            ] {
                words[1] = Word::I64(presence);
                words[2] = Word::Boolean(flag);
                words[5] = Word::I64(tag);
                words[6] = Word::I64(integer);
                words[7] = Word::Boolean(boolean);
                let playback = plan.validate_playback(&words).unwrap();
                let record_value = plan.reify_draw(program, *record, playback).unwrap();
                let Value::Composite(value) = &record_value else {
                    panic!("the original record")
                };
                let [FieldValue::Present(Value::Integer(amount)), field] = value.slots() else {
                    panic!("original declaration field order")
                };
                assert_eq!(amount.to_u64(), Some(5));
                assert!(matches!(
                    (presence, field),
                    (0, FieldValue::Present(Value::Boolean(true)))
                        | (1, FieldValue::Absent)
                        | (2, FieldValue::Null)
                ));
                let tuple_value = plan.reify_draw(program, *tuple, playback).unwrap();
                let Value::Composite(value) = &tuple_value else {
                    panic!("the original tuple")
                };
                assert!(
                    matches!(value.slots(), [FieldValue::Present(Value::Boolean(true)), FieldValue::Present(Value::Integer(n))] if n.to_u64() == Some(7))
                );
                let union_value = plan.reify_draw(program, *union, playback).unwrap();
                let Value::Union(value) = &union_value else {
                    panic!("the original union")
                };
                assert!(match (tag, value.payload()) {
                    (0, [Value::Integer(n)]) => n.to_u64() == Some(6),
                    (1, [Value::Boolean(true)]) | (2, []) => true,
                    _ => false,
                });
                let mut packed = [Word::I64(0); 8];
                for ((site, value), range) in [
                    (*record, &record_value),
                    (*tuple, &tuple_value),
                    (*union, &union_value),
                ]
                .into_iter()
                .zip(&layouts)
                {
                    plan.observe(program, site, value, &mut packed[range.clone()])
                        .unwrap();
                }
                assert_eq!(packed, words);
            }
            words[7] = Word::Boolean(true);
            assert!(
                matches!(plan.validate_playback(&words), Err(MaterialError::SiteLayout { site, cause: LayoutError::Padding { position: 2 } }) if site == *union)
            );
            words[7] = Word::Boolean(false);
            words[5] = Word::I64(3);
            assert!(
                matches!(plan.validate_playback(&words), Err(MaterialError::SiteLayout { site, cause: LayoutError::Domain { position: 0 } }) if site == *union)
            );
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn nested_options_keep_none_some_none_and_some_some_distinct() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        "nested: Option<Option<Boolean>>",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            for (outer, inner, value) in [(0, 0, false), (1, 0, false), (1, 1, false), (1, 1, true)]
            {
                let words = [Word::I64(outer), Word::I64(inner), Word::Boolean(value)];
                let playback = plan.validate_playback(&words).unwrap();
                let reified = plan.reify_draw(program, site, playback).unwrap();
                let Value::Option(option) = &reified else {
                    panic!("an original Option")
                };
                match option.payload() {
                    None => assert_eq!(outer, 0),
                    Some(Value::Option(option)) => {
                        assert_eq!(outer, 1);
                        match option.payload() {
                            None => assert_eq!(inner, 0),
                            Some(Value::Boolean(actual)) => {
                                assert_eq!((inner, *actual), (1, value))
                            }
                            Some(_) => panic!("the original Boolean payload"),
                        }
                    }
                    Some(_) => panic!("the original nested Option"),
                }
                let mut packed = [Word::I64(0); 3];
                plan.observe(program, site, &reified, &mut packed).unwrap();
                assert_eq!(packed, words);
            }
            assert!(matches!(
                plan.validate_playback(&[Word::I64(0), Word::I64(1), Word::Boolean(false)]),
                Err(MaterialError::SiteLayout {
                    cause: LayoutError::Padding { position: 1 },
                    ..
                })
            ));
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn tuple_positions_retain_an_absent_option_without_its_payload() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_authored_reads(
        "tuple Pair(Option<Boolean>, Int[1, 3]);",
        "pair: Pair",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let absent = [Word::I64(0), Word::Boolean(false), Word::I64(1)];
            let present = [Word::I64(1), Word::Boolean(true), Word::I64(1)];
            for (words, expected) in [(absent, None), (present, Some(true))] {
                let playback = plan.validate_playback(&words).unwrap();
                let value = plan.reify_draw(program, site, playback).unwrap();
                let Value::Composite(tuple) = &value else {
                    panic!("the original tuple");
                };
                let [FieldValue::Present(Value::Option(option)), FieldValue::Present(Value::Integer(integer))] =
                    tuple.slots()
                else {
                    panic!("the option and integer stay in their declared positions");
                };
                assert_eq!(integer.to_u64(), Some(2));
                match expected {
                    None => assert!(option.payload().is_none()),
                    Some(expected) => assert!(matches!(
                        option.payload(),
                        Some(Value::Boolean(actual)) if *actual == expected
                    )),
                }
                let mut packed = [Word::I64(0); 3];
                plan.observe(program, site, &value, &mut packed).unwrap();
                assert_eq!(packed, words);
            }
            let inactive_payload = [Word::I64(0), Word::Boolean(true), Word::I64(1)];
            assert!(matches!(
                plan.validate_playback(&inactive_payload),
                Err(MaterialError::SiteLayout {
                    site: refused,
                    cause: LayoutError::Padding { position: 1 },
                }) if refused == site
            ));
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn grouped_collections_keep_their_own_order_and_duplicate_laws() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    for (kind, legal, refused) in [
        ("Set", [1, 3], [[1, 1], [3, 1]]),
        ("Bag", [1, 1], [[3, 1], [3, 2]]),
        ("OrderedSet", [3, 1], [[1, 1], [3, 3]]),
    ] {
        with_native_reads(
            &format!("values: {kind}<Int[1, 3]>[0, 2]"),
            &bounds,
            &storage,
            |program, plan| {
                let site = program.read_site_ids()[0];
                let words = [
                    Word::I64(2),
                    Word::I64(legal[0] - 1),
                    Word::I64(legal[1] - 1),
                ];
                let playback = plan.validate_playback(&words).unwrap();
                let reified = plan.reify_draw(program, site, playback).unwrap();
                let Value::Collection(values) = &reified else {
                    panic!("an original collection")
                };
                for (value, expected) in values.elements().iter().zip(legal) {
                    assert!(
                        matches!(value, Value::Integer(integer) if integer == &Integer::from(expected))
                    );
                }
                let mut packed = [Word::I64(0); 3];
                plan.observe(program, site, &reified, &mut packed).unwrap();
                assert_eq!(packed, words);
                for [first, second] in refused {
                    let invalid = [Word::I64(2), Word::I64(first - 1), Word::I64(second - 1)];
                    let playback = plan.validate_playback(&invalid).unwrap();
                    assert!(
                        matches!(
                            plan.reify_draw(program, site, playback),
                            Err(MaterialError::Transport(
                                TransportError::DuplicateMember(_)
                                    | TransportError::TraversalOrder(_)
                            ))
                        ),
                        "{kind} accepted {invalid:?}"
                    );
                }
            },
        );
    }
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn map_keys_reject_collisions_and_replay_original_physical_order() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        "entries: Map<Boolean, Int[1, 3]>[0, 2]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = [
                Word::I64(2),
                Word::Boolean(true),
                Word::I64(2),
                Word::Boolean(false),
                Word::I64(0),
            ];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Map(entries) = &value else {
                panic!("an original map")
            };
            let [(Value::Boolean(true), Value::Integer(first)), (Value::Boolean(false), Value::Integer(second))] =
                entries.entries()
            else {
                panic!("the original two ordered key/value pairs");
            };
            assert_eq!((first.to_u64(), second.to_u64()), (Some(3), Some(1)));
            let mut packed = [Word::I64(0); 5];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            words[3] = Word::Boolean(true);
            let playback = plan.validate_playback(&words).unwrap();
            assert!(matches!(
                plan.reify_draw(program, site, playback),
                Err(MaterialError::Transport(TransportError::DuplicateMember(shape)))
                    if shape == program.site(site).unwrap().shape()
            ));
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-4")]
#[test]
fn a_bounded_integer_map_key_uses_its_original_interval() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        "entries: Map<Int[1, 3], Boolean>[0, 2]",
        &bounds,
        &storage,
        |program, plan| {
            let mut words = [
                Word::I64(2),
                Word::I64(2),
                Word::Boolean(false),
                Word::I64(0),
                Word::Boolean(true),
            ];
            let site = program.read_site_ids()[0];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Map(map) = &value else {
                panic!("the checked bounded Map")
            };
            let [(Value::Integer(first), _), (Value::Integer(second), _)] = map.entries() else {
                panic!("both originally ordered map keys");
            };
            assert_eq!((first.to_u64(), second.to_u64()), (Some(3), Some(1)));
            let mut packed = [Word::I64(0); 5];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            words[1] = Word::I64(3);
            assert!(
                matches!(plan.validate_playback(&words), Err(MaterialError::SiteLayout {
                site: refused, cause: LayoutError::Domain { position: 1 },
            }) if refused == site)
            );
        },
    );
}

#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
#[test]
fn a_nested_map_preserves_bag_multiplicity_and_validates_ordered_set_members() {
    let bounds = Bounds::new(limits(64), Cancel::default());
    let storage = StorageBudget::new(StorageClass::Workspace, 1 << 24);
    with_native_reads(
        "entries: Map<Int[1, 3], Bag<OrderedSet<Int[1, 3]>[0, 2]>[0, 2]>[0, 2]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let words = [
                2, // Two map entries.
                2, 2, 2, 2, 0, 2, 2, 0, // Key 3 and two copies of ordered set [3, 1].
                0, 0, 0, 0, 0, 0, 0, 0, // Key 1 and its empty bag.
            ]
            .map(Word::I64);
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Map(map) = &value else {
                panic!("the original nested Map");
            };
            let [(Value::Integer(first), Value::Collection(bag)), (Value::Integer(second), Value::Collection(empty))] =
                map.entries()
            else {
                panic!("two integer keys and their bags");
            };
            assert_eq!((first.to_u64(), second.to_u64()), (Some(3), Some(1)));
            assert!(empty.elements().is_empty());
            let [Value::Collection(left), Value::Collection(right)] = bag.elements() else {
                panic!("bag multiplicity must retain both copies");
            };
            for set in [left, right] {
                assert!(
                    matches!(set.elements(), [Value::Integer(a), Value::Integer(b)]
                    if a.to_u64() == Some(3) && b.to_u64() == Some(1))
                );
            }
            let mut packed = [Word::I64(0); 17];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);

            for position in [5, 9] {
                let mut mutated = words;
                mutated[position] = Word::I64(2);
                let playback = plan.validate_playback(&mutated).unwrap();
                assert!(matches!(
                    plan.reify_draw(program, site, playback),
                    Err(MaterialError::Transport(TransportError::DuplicateMember(_)))
                ));
            }
        },
    );
}
