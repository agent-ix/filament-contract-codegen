// SPDX-License-Identifier: AGPL-3.0-or-later
//! Early differential checks of the exact source fragment available to IR-1696.

use std::fmt::Debug;

use filament_checked::node::Visit;
use filament_contract_codegen::kani::generate::collection::render_native_collection_agreement_operations;
use filament_eval::collection::{drop_first, remove_one, RemovalOutcome};
use filament_eval::StorageLimits;
use filament_exact::{
    form_collection, planned_equality, Bounds, Cancel, CardinalityBound, CollectionKind,
    CollectionType, CollectionValue, Integer, Outcome, StorageBudget, StorageClass, Value,
    ValueArc, ValueType,
};
use filament_semantic_value::declaration::TypeEnvironment;
use filament_semantic_value::incomplete::OrderedMemberScan;
use fsl_eval::context::{EvalContext, StorageSettings};
use fsl_eval::value::collections::{
    self, Absorbed, Flow, Iteration, Shape, Spec, ValueCollectionHalt,
};
use ix_trace_rs::trace;

include!("../../crates/kani-gen/src/kani/generate/collection/native/operations.rs");

const KINDS: [(CgKind, CollectionKind); 4] = [
    (CgKind::Sequence, CollectionKind::Sequence),
    (CgKind::OrderedSet, CollectionKind::OrderedSet),
    (CgKind::Set, CollectionKind::Set),
    (CgKind::Bag, CollectionKind::Bag),
];

fn owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(
            filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
            Cancel::new(),
        ),
        StorageBudget::new(StorageClass::Workspace, 1 << 24),
    )
}

fn with_context<R>(operation: impl FnOnce(&mut EvalContext<'_>) -> R) -> R {
    let (bounds, _) = owners();
    let mut context = EvalContext::route_root(
        &bounds,
        StorageLimits::default(),
        StorageSettings {
            builder: "test.builder_bytes",
            pending: "test.pending_bytes",
        },
    );
    operation(&mut context)
}

fn exact_type<T: SmallElement, const N: usize>(
    kind: CollectionKind,
    minimum: usize,
) -> CollectionType {
    CollectionType::new(
        kind,
        T::exact_type(),
        Some(CardinalityBound::new(minimum as u64, N as u64).unwrap()),
    )
}

fn completed<T: Debug>(outcome: Outcome<T>) -> T {
    match outcome {
        Outcome::Completed(value) => value,
        other => panic!("unexpected Exact result: {other:?}"),
    }
}

fn exact_formed<T: SmallElement>(ty: &CollectionType, items: &[T]) -> ValueArc<CollectionValue> {
    let occurrences = items.iter().copied().map(T::exact).collect();
    let (bounds, storage) = owners();
    match completed(form_collection(ty, occurrences, &bounds, &storage)) {
        Value::Collection(collection) => collection,
        other => panic!("expected a collection: {other:?}"),
    }
}

fn exact_items<T: SmallElement>(
    collection: &CollectionValue,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Vec<T> {
    collection
        .elements()
        .iter()
        .map(|value| T::decode(value, bounds, storage))
        .collect()
}

fn exact_query(
    source: &ValueArc<CollectionValue>,
    ty: &ValueType,
    shape: Shape,
    seed: Option<Value>,
    reduce: bool,
    mut body: impl FnMut(Option<&Value>, Value) -> Value,
) -> Result<Value, ValueCollectionHalt> {
    let spec = Spec::new(shape, ty);
    with_context(|context| {
        let mut iteration = Iteration::start(&spec, source.clone(), seed, reduce, context)?;
        while let Flow::Visit { element, .. } = iteration.next(context)? {
            let result = body(iteration.accumulator(), element);
            let absorbed = iteration.absorb(&spec, result, |total, summand| {
                collections::sum_exact(ty, total, summand, context)
                    .expect("Exact integer sum")
                    .map(|(value, _)| value)
            })?;
            if let Absorbed::Exit { found } = absorbed {
                return Ok(Value::Boolean(found));
            }
        }
        Ok(iteration.finish(&spec, false, context)?.value)
    })
}

trait SmallElement: Copy + Default + Ord + Debug + 'static {
    const DOMAIN: &'static [Self];
    fn exact_type() -> ValueType;
    fn exact(self) -> Value;
    fn decode(value: &Value, bounds: &Bounds, storage: &StorageBudget) -> Self;

    fn rank(self) -> usize {
        Self::DOMAIN.iter().position(|item| *item == self).unwrap()
    }
}

fn decode_integer(value: &Integer, bounds: &Bounds, storage: &StorageBudget) -> i64 {
    value
        .to_decimal_text(bounds, storage)
        .expect("bounded fixture integer converts to decimal")
        .as_str()
        .parse()
        .expect("small fixture integer fits i64")
}

impl SmallElement for i64 {
    const DOMAIN: &'static [Self] = &[0, 1, 2, 3];

    fn exact_type() -> ValueType {
        ValueType::Integer
    }

    fn exact(self) -> Value {
        Value::Integer(Integer::from(self))
    }

    fn decode(value: &Value, bounds: &Bounds, storage: &StorageBudget) -> Self {
        match value {
            Value::Integer(value) => decode_integer(value, bounds, storage),
            other => panic!("expected Exact integer: {other:?}"),
        }
    }
}

impl SmallElement for bool {
    const DOMAIN: &'static [Self] = &[false, true];

    fn exact_type() -> ValueType {
        ValueType::Boolean
    }

    fn exact(self) -> Value {
        Value::Boolean(self)
    }

    fn decode(value: &Value, _bounds: &Bounds, _storage: &StorageBudget) -> Self {
        match value {
            Value::Boolean(value) => *value,
            other => panic!("expected Exact Boolean: {other:?}"),
        }
    }
}

fn words<T: SmallElement, const N: usize>() -> Vec<Vec<T>> {
    let mut words = vec![Vec::new()];
    for length in 1..=N {
        let extensions: Vec<_> = words
            .iter()
            .filter(|word| word.len() == length - 1)
            .flat_map(|word| {
                T::DOMAIN.iter().map(move |item| {
                    let mut word = word.clone();
                    word.push(*item);
                    word
                })
            })
            .collect();
        words.extend(extensions);
    }
    words
}

fn assert_collection<T: SmallElement, const N: usize>(machine: CgCollection<T, N>, exact: Value) {
    let Value::Collection(exact) = exact else {
        panic!("expected Exact collection: {exact:?}");
    };
    let (bounds, storage) = owners();
    assert_eq!(
        machine.active(),
        exact_items::<T>(&exact, &bounds, &storage)
    );
}

fn check_members<T: SmallElement, const N: usize>(
    kind: CgKind,
    native: &CgCollection<T, N>,
    exact: &ValueArc<CollectionValue>,
) {
    let (bounds, storage) = owners();
    let items = exact_items::<T>(exact, &bounds, &storage);
    assert_eq!(native.active(), items);
    assert!(valid_collection(native.active(), kind, |item| T::DOMAIN.contains(&item)));
    let read = read_collection::<T, N>(items.iter().copied(), 0, kind, |item| {
        T::DOMAIN.contains(&item)
    })
    .unwrap();
    assert_eq!(read.active(), items);

    assert_eq!(
        size_value(native),
        i128::from(i64::decode(
            &with_context(|context| collections::size(exact, context).unwrap()),
            &bounds,
            &storage,
        ))
    );
    let only = exact_query(
        exact,
        &T::exact_type(),
        Shape::Query(Visit::Only),
        None,
        false,
        |_, item| item,
    );
    assert_eq!(
        only_value(native.active(), Some),
        only.ok()
            .as_ref()
            .map(|value| T::decode(value, &bounds, &storage))
    );
    if exact.collection_type().kind().is_ordered() {
        for index in -1..=N as i128 {
            let expected = usize::try_from(index)
                .ok()
                .and_then(|index| items.get(index))
                .copied();
            assert_eq!(index_value(native, index), expected);
        }
        assert_eq!(first_value(native), items.first().copied());
        assert_eq!(last_value(native), items.last().copied());
        let dropped = drop_first_value::<T, N, N>(kind, 0, native).unwrap();
        assert_collection(
            dropped,
            completed(with_context(|context| {
                drop_first(exact, context.exec_mut()).unwrap()
            })),
        );
    }
    for &probe in T::DOMAIN {
        let exact_probe = probe.exact();
        let membership =
            with_context(|context| collections::contains(&exact_probe, exact, context).unwrap());
        let OrderedMemberScan::Complete(index) = membership else {
            panic!("the test uses only available occurrences: {membership:?}");
        };
        assert_eq!(contains_value(native, probe), index.is_some());
        let RemovalOutcome::Kernel(expected) = with_context(|context| {
            remove_one(
                exact,
                &exact_probe,
                &TypeEnvironment::default(),
                context.exec_mut(),
            )
            .unwrap()
        }) else {
            panic!("the test uses only available occurrences")
        };
        let found = remove_value::<T, N, N>(kind, 0, native, |item| item == probe).unwrap();
        assert_collection(found, completed(expected));
    }
}

fn check_traversals<T: SmallElement, const N: usize>(
    kind: CgKind,
    native: &CgCollection<T, N>,
    exact: &ValueArc<CollectionValue>,
) {
    let (bounds, storage) = owners();
    let collection_type = exact
        .collection_type()
        .checked_copy(&bounds, &storage)
        .expect("bounded collection type copy");
    let target =
        ValueType::collection(collection_type, &bounds, &storage).expect("bounded collection type");
    for mask in 0..1 << T::DOMAIN.len() {
        let predicate = |item: T| mask & (1 << item.rank()) != 0;
        let query = |visit, result_type: &ValueType| {
            exact_query(
                exact,
                result_type,
                Shape::Query(visit),
                None,
                false,
                |_, item| Value::Boolean(predicate(T::decode(&item, &bounds, &storage))),
            )
            .unwrap()
        };
        assert_eq!(
            forall_value(native.active(), |item| Some(predicate(item))),
            Some(bool::decode(
                &query(Visit::Forall, &ValueType::Boolean),
                &bounds,
                &storage,
            ))
        );
        assert_eq!(
            exists_value(native.active(), |item| Some(predicate(item))),
            Some(bool::decode(
                &query(Visit::Exists, &ValueType::Boolean),
                &bounds,
                &storage,
            ))
        );
        assert_eq!(
            count_value(native.active(), |item| Some(predicate(item))),
            Some(i128::from(i64::decode(
                &query(Visit::Count, &ValueType::Integer),
                &bounds,
                &storage,
            )))
        );
        let filtered =
            filter_value::<T, N, N>(kind, 0, native, |item| Some(predicate(item))).unwrap();
        assert_collection(filtered, query(Visit::Filter, &target));
    }

    let reverse = |item: T| T::DOMAIN[T::DOMAIN.len() - 1 - item.rank()];
    let collapse = |_: T| T::DOMAIN[0];
    for map in [reverse as fn(T) -> T, collapse] {
        let expected = exact_query(
            exact,
            &target,
            Shape::Query(Visit::Map),
            None,
            false,
            |_, item| map(T::decode(&item, &bounds, &storage)).exact(),
        )
        .unwrap();
        let found = map_value::<T, T, N, N>(kind, 0, native, |item| Some(map(item))).unwrap();
        assert_collection(found, expected);
    }
}

fn check_small_collections<T: SmallElement, const N: usize>() {
    let words = words::<T, N>();
    for (kind, exact_kind) in KINDS {
        let ty = exact_type::<T, N>(exact_kind, 0);
        let formed = words
            .iter()
            .map(|items| {
                let native = form_value::<T, N>(kind, 0, items).unwrap();
                let exact = exact_formed(&ty, items);
                (native, exact)
            })
            .collect::<Vec<_>>();

        for (native, exact) in &formed {
            check_members(kind, native, exact);
            check_traversals(kind, native, exact);
            for (target_kind, target_exact) in KINDS {
                let target = exact_type::<T, N>(target_exact, 0);
                let (expected, _) = with_context(|context| {
                    collections::convert(&target, exact, false, context).unwrap()
                });
                let found = convert_value::<T, N, N>(target_kind, 0, native).unwrap();
                assert_collection(found, expected);
            }
            for (other_native, other_exact) in &formed {
                let (bounds, storage) = owners();
                let expected = completed(planned_equality(
                    &Value::Collection(exact.clone()),
                    &Value::Collection(other_exact.clone()),
                    &bounds,
                    &storage,
                ));
                assert_eq!(structural_equal(native, other_native), expected);
            }
        }
    }
}

fn check_integer_accumulators<const N: usize>() {
    for input in words::<i64, N>() {
        let kind = CgKind::Sequence;
        let (bounds, storage) = owners();
        let native = form_value::<i64, N>(kind, 0, &input).unwrap();
        let exact = exact_formed(&exact_type::<i64, N>(CollectionKind::Sequence, 0), &input);
        let integer = &ValueType::Integer;
        let expected = exact_query(
            &exact,
            integer,
            Shape::Query(Visit::Sum),
            None,
            false,
            |_, item| item,
        )
        .unwrap();
        assert_eq!(
            sum_value(native.active(), |item| Some(i128::from(item)), Some),
            Some(i128::from(i64::decode(&expected, &bounds, &storage)))
        );
        for seed in [Some(0_i64), None] {
            let expected = exact_query(
                &exact,
                integer,
                Shape::Fold,
                seed.map(SmallElement::exact),
                seed.is_none(),
                |acc, item| {
                    // Exact addition and subtraction are used here to keep the fold order observable.
                    let (Some(Value::Integer(acc)), Value::Integer(item)) = (acc, item) else {
                        panic!("the Integer fold has an Integer accumulator");
                    };
                    let left = decode_integer(acc, &bounds, &storage);
                    let right = decode_integer(&item, &bounds, &storage);
                    Value::Integer(Integer::from(left - right))
                },
            );
            let found = fold_value(
                native.active(),
                seed.map(i128::from),
                i128::from,
                |acc, item| Some(acc - i128::from(item)),
            );
            assert_eq!(
                found,
                expected
                    .ok()
                    .as_ref()
                    .map(|value| i128::from(i64::decode(value, &bounds, &storage)))
            );
        }
    }
    for low in 0_i64..=3 {
        for high in 0_i64..=3 {
            let expected = (low..=high).collect::<Vec<_>>();
            let found = range_value::<i64, N>(
                CgKind::Sequence,
                0,
                i128::from(low),
                i128::from(high),
                |item| i64::try_from(item).ok(),
            );
            if expected.len() > N {
                assert!(found.is_none());
            } else {
                let ty = exact_type::<i64, N>(CollectionKind::Sequence, 0);
                let formed = exact_formed(&ty, &expected);
                assert_collection(found.unwrap(), Value::Collection(formed));
            }
        }
    }
}

#[test]
#[trace("TC-025", "FR-015-AC-186", "FR-015-AC-187", "FR-015-AC-184")]
fn native_collection_definitions_match_small_exact_cases() {
    assert_eq!(
        render_native_collection_agreement_operations(),
        include_str!("../../crates/kani-gen/src/kani/generate/collection/native/operations.rs"),
    );
    check_small_collections::<i64, 0>();
    check_small_collections::<i64, 1>();
    check_small_collections::<i64, 2>();
    check_small_collections::<i64, 3>();
    check_small_collections::<bool, 0>();
    check_small_collections::<bool, 1>();
    check_small_collections::<bool, 2>();
    check_small_collections::<bool, 3>();
    check_integer_accumulators::<0>();
    check_integer_accumulators::<1>();
    check_integer_accumulators::<2>();
    check_integer_accumulators::<3>();
}

#[test]
#[trace("TC-025", "FR-015-AC-186", "FR-015-AC-187", "FR-015-AC-184")]
fn native_collection_readback_and_traversal_reject_invalid_values_in_order() {
    for (kind, values) in [
        (CgKind::OrderedSet, vec![1, 2, 1]),
        (CgKind::Set, vec![1, 0, 2]),
        (CgKind::Set, vec![1, 1]),
        (CgKind::Bag, vec![2, 1]),
        (CgKind::Sequence, vec![0, 1, 4]),
        (CgKind::Sequence, vec![0, 1, 2, 3]),
    ] {
        assert!(
            read_collection::<i64, 3>(values.into_iter(), 0, kind, |value| (0..=3)
                .contains(&value))
            .is_none()
        );
    }
    assert!(read_collection::<i64, 3>([0].into_iter(), 2, CgKind::Sequence, |_| true).is_none());
    assert!(form_value::<i64, 3>(CgKind::OrderedSet, 2, &[1, 1]).is_none());

    let collection = form_value::<i64, 3>(CgKind::Sequence, 0, &[2, 1, 0]).unwrap();
    let mut visits = Vec::new();
    assert_eq!(
        forall_value(collection.active(), |item| {
            visits.push(item);
            Some(false)
        }),
        Some(false)
    );
    assert_eq!(visits, [2]);
    visits.clear();
    assert_eq!(
        exists_value(collection.active(), |item| {
            visits.push(item);
            (item != 1).then_some(false)
        }),
        None
    );
    assert_eq!(visits, [2, 1]);
    visits.clear();
    assert!(
        map_value::<_, _, 3, 1>(CgKind::Sequence, 0, &collection, |item| {
            visits.push(item);
            Some(item)
        })
        .is_none()
    );
    assert_eq!(visits, [2, 1, 0]);
}
