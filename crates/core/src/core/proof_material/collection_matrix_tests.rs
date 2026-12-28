// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::Integer;

use super::{native_tests::*, *};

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
                let words = [Word::I64(2), Word::I64(legal[0]), Word::I64(legal[1])];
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
                    let invalid = [Word::I64(2), Word::I64(first), Word::I64(second)];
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
        "entries: Map<Int[1, 3], Boolean>[0, 2]",
        &bounds,
        &storage,
        |program, plan| {
            let site = program.read_site_ids()[0];
            let mut words = [
                Word::I64(2),
                Word::I64(3),
                Word::Boolean(false),
                Word::I64(1),
                Word::Boolean(true),
            ];
            let playback = plan.validate_playback(&words).unwrap();
            let value = plan.reify_draw(program, site, playback).unwrap();
            let Value::Map(entries) = &value else {
                panic!("an original map")
            };
            let [(Value::Integer(first), Value::Boolean(false)), (Value::Integer(second), Value::Boolean(true))] =
                entries.entries()
            else {
                panic!("the original two ordered key/value pairs");
            };
            assert_eq!((first.to_u64(), second.to_u64()), (Some(3), Some(1)));
            let mut packed = [Word::I64(0); 5];
            plan.observe(program, site, &value, &mut packed).unwrap();
            assert_eq!(packed, words);
            words[3] = Word::I64(3);
            let playback = plan.validate_playback(&words).unwrap();
            assert!(matches!(
                plan.reify_draw(program, site, playback),
                Err(MaterialError::Transport(TransportError::Stopped(
                    Stop::Semantic(_)
                )))
            ));
        },
    );
}
