// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{CollectionType, Integer, Value};

fn as_integer_value(value: Integer) -> Value {
    Value::Integer(value)
}

fn form_value(ty: CollectionType, elements: Vec<Value>) -> Option<Value> {
    match filament_exact::form_collection(&ty, elements, &mut meter()).ok()? {
        filament_exact::Outcome::Completed(value) => Some(value),
        _ => None,
    }
}

fn range_value(
    ty: CollectionType,
    low: &Integer,
    high: &Integer,
    mut body: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut index = low.clone();
    let mut elements = Vec::new();
    while &index <= high {
        elements.push(body(as_integer_value(index.clone()))?);
        index = index.add(&Integer::one());
    }
    form_value(ty, elements)
}

fn map_value(
    ty: CollectionType,
    source: &Value,
    mut body: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut output = Vec::new();
    for value in collection(source).elements() {
        output.push(body(value.clone())?);
    }
    form_value(ty, output)
}

fn filter_value(
    ty: CollectionType,
    source: &Value,
    mut predicate: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut output = Vec::new();
    for value in collection(source).elements() {
        if boolean(&predicate(value.clone())?) {
            output.push(value.clone());
        }
    }
    form_value(ty, output)
}

fn count_value(source: &Value, mut predicate: impl FnMut(Value) -> Option<Value>) -> Option<Value> {
    let mut count = 0u64;
    for value in collection(source).elements() {
        if boolean(&predicate(value.clone())?) {
            count += 1;
        }
    }
    Some(as_integer_value(Integer::from(count)))
}

fn only_value(source: &Value, mut body: impl FnMut(Value) -> Option<Value>) -> Option<Value> {
    let [value] = collection(source).elements() else {
        return None;
    };
    body(value.clone())
}

fn sum_value(source: &Value, mut body: impl FnMut(Value) -> Option<Value>) -> Option<Value> {
    let mut total = Integer::from(0_i64);
    for value in collection(source).elements() {
        total = total.add(integer(&body(value.clone())?));
    }
    Some(as_integer_value(total))
}

fn quantify_value(
    source: &Value,
    universal: bool,
    mut predicate: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    for value in collection(source).elements() {
        if boolean(&predicate(value.clone())?) != universal {
            return Some(Value::Boolean(!universal));
        }
    }
    Some(Value::Boolean(universal))
}

fn contains_value(source: &Value, probe: &Value) -> Option<Value> {
    for value in collection(source).elements() {
        if structural_equal(probe, value) {
            return Some(Value::Boolean(true));
        }
    }
    Some(Value::Boolean(false))
}

fn remove_value(ty: CollectionType, source: &Value, probe: &Value) -> Option<Value> {
    let mut removed = false;
    let mut output = Vec::new();
    for value in collection(source).elements() {
        if !removed && structural_equal(probe, value) {
            removed = true;
        } else {
            output.push(value.clone());
        }
    }
    form_value(ty, output)
}

fn fold_value(
    source: &Value,
    seed: Option<Value>,
    mut step: impl FnMut(Value, Value) -> Option<Value>,
) -> Option<Value> {
    let mut values = collection(source).elements().iter();
    let mut accumulator = match seed {
        Some(seed) => seed,
        None => values.next()?.clone(),
    };
    for value in values {
        accumulator = step(accumulator, value.clone())?;
    }
    Some(accumulator)
}

fn admitted_value(ty: filament_exact::ValueType, value: Value) -> Option<Value> {
    ty.admits(&value).then_some(value)
}
