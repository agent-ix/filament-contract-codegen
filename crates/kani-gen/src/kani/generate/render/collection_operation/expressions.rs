// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{CollectionType, Integer, Outcome, Value, ValueType};

fn retained<T>(value: T) -> std::mem::ManuallyDrop<T> {
    // A generated proof runs once. Retain exact temporaries so Kani can avoid
    // exploring recursive deallocation after the proof observations.
    std::mem::ManuallyDrop::new(value)
}

fn size_value(value: &Value) -> Value {
    as_integer_value(Integer::from(collection(value).elements().len() as u64))
}

fn as_integer_value(value: Integer) -> Value {
    Value::Integer(value)
}

fn form_small_integers(ty: CollectionType, values: &[i64]) -> Option<Value> {
    match filament_exact::from_admitted_small_ints(ty, values, &mut meter()).ok()? {
        Outcome::Completed(value) => Some(value),
        _ => None,
    }
}

fn form_value(ty: CollectionType, elements: Vec<Value>) -> Option<Value> {
    if elements
        .iter()
        .any(|element| !admits_sum_value(ty.element(), element))
    {
        return None;
    }
    if ty.kind() == filament_exact::CollectionKind::Sequence {
        if ty
            .bound()
            .is_some_and(|bound| bound.violation(elements.len() as u64).is_some())
        {
            return None;
        }
        return Some(filament_exact::from_admitted(ty, elements));
    }
    match filament_exact::form(&ty, elements, &mut meter()) {
        filament_exact::Outcome::Completed(value) => Some(value),
        _ => None,
    }
}

fn same_collection(left: &Value, right: &Value) -> bool {
    // Collection payloads are immutable. A retained allocation has the checked prestate's
    // schema and elements, including any nested contents.
    matches!((left, right), (Value::Collection(left), Value::Collection(right)) if std::ptr::eq(&**left, &**right))
}

fn ordered_set_poststate(
    ty: &CollectionType,
    value: &Value,
    admits: impl Fn(&Value) -> bool,
    equal: impl Fn(&Value, &Value) -> bool,
) -> bool {
    let Value::Collection(value) = value else {
        return false;
    };
    let elements = value.elements();
    if value.collection_type() != ty
        || ty
            .bound()
            .is_some_and(|bound| bound.violation(elements.len() as u64).is_some())
    {
        return false;
    }
    for (index, candidate) in elements.iter().enumerate() {
        if !admits(candidate)
            || elements[..index]
                .iter()
                .any(|prior| equal(prior, candidate))
        {
            return false;
        }
    }
    true
}

fn range_value(
    ty: CollectionType,
    low: &Integer,
    high: &Integer,
    mut body: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut index = low.clone();
    let mut elements = Vec::new();
    for _ in 0..ty.bound()?.maximum() {
        if &index > high {
            break;
        }
        elements.push(body(as_integer_value(index.clone()))?);
        index = index.add(&Integer::one());
    }
    if &index <= high {
        return None;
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

fn sum_value(
    ty: ValueType,
    source: &Value,
    mut body: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut total = None;
    for value in collection(source).elements() {
        let next = body(value.clone())?;
        let next = match total {
            Some(previous) => sum_pair(&ty, previous, next)?,
            None => next,
        };
        total = Some(admitted_value(ty.clone(), next)?);
    }
    let value = match total {
        Some(total) => total,
        None => sum_zero(&ty)?,
    };
    admitted_value(ty, value)
}

fn sum_zero(ty: &ValueType) -> Option<Value> {
    match ty {
        ValueType::Integer | ValueType::Int(_) => Some(as_integer_value(Integer::zero())),
        ValueType::Rational(_) => Some(Value::Rational(filament_exact::Rational::from_integer(
            Integer::zero(),
        ))),
        ValueType::Decimal(_) => Some(Value::Decimal(filament_exact::Decimal::new(
            Integer::zero(),
            0,
        ))),
        ValueType::Float(ty) => Some(Value::Float(match ty.width() {
            filament_exact::IeeeWidth::Binary32 => filament_exact::IeeeValue::binary32(0),
            filament_exact::IeeeWidth::Binary64 => filament_exact::IeeeValue::binary64(0),
        })),
        ValueType::Quantity(unit) => Some(quantity_zero(unit)),
        ValueType::CarriedQuantity(ty) => Some(quantity_zero(ty.unit())),
        _ => None,
    }
}

fn quantity_zero(unit: &filament_exact::UnitId) -> Value {
    Value::Quantity(filament_exact::Quantity::new(
        filament_exact::Rational::from_integer(Integer::zero()),
        unit.clone(),
    ))
}

fn ieee_equal(left: &Value, right: &Value) -> Option<bool> {
    let (Value::Float(left), Value::Float(right)) = (left, right) else {
        return None;
    };
    match filament_exact::compare_ieee(
        filament_exact::IeeeComparison::NumericEqual,
        *left,
        *right,
        &mut meter(),
    )
    .ok()?
    {
        Outcome::Completed(value) => Some(value),
        _ => None,
    }
}

fn quantity_equal(left: &Value, right: &Value) -> Option<bool> {
    let (Value::Quantity(left), Value::Quantity(right)) = (left, right) else {
        return None;
    };
    (left.unit() == right.unit()).then(|| left.magnitude() == right.magnitude())
}

fn sum_pair(ty: &ValueType, left: Value, right: Value) -> Option<Value> {
    match (ty, left, right) {
        (ValueType::Integer | ValueType::Int(_), Value::Integer(left), Value::Integer(right)) => {
            Some(as_integer_value(left.add(&right)))
        }
        (ValueType::Rational(domain), Value::Rational(left), Value::Rational(right)) => {
            match filament_exact::evaluate_rational_arithmetic(
                filament_exact::RationalArithmetic::Add(&left, &right),
                Some(domain),
                &mut meter(),
            ) {
                Outcome::Completed(value) => Some(Value::Rational(value)),
                _ => None,
            }
        }
        (ValueType::Decimal(domain), Value::Decimal(left), Value::Decimal(right)) => {
            match filament_exact::evaluate_decimal(
                filament_exact::DecimalOperation::Add(&left, &right),
                domain,
                &mut meter(),
            ) {
                Outcome::Completed(result) => Some(Value::Decimal(result.value().clone())),
                _ => None,
            }
        }
        (ValueType::Float(domain), Value::Float(left), Value::Float(right)) => {
            match filament_exact::evaluate_ieee(
                filament_exact::IeeeOperation::Add(left, right),
                domain.rounding(),
                &mut meter(),
            )
            .ok()?
            {
                Outcome::Completed(result) => Some(Value::Float(result.value())),
                _ => None,
            }
        }
        (
            ValueType::Quantity(_) | ValueType::CarriedQuantity(_),
            Value::Quantity(left),
            Value::Quantity(right),
        ) => {
            match filament_exact::evaluate_quantity_arithmetic(
                filament_exact::QuantityArithmetic::Add(&left, &right),
                &mut meter(),
            )
            .ok()?
            {
                Outcome::Completed(value) => Some(Value::Quantity(value)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn flat_map_value(
    ty: CollectionType,
    source: &Value,
    mut body: impl FnMut(Value) -> Option<Value>,
) -> Option<Value> {
    let mut output = Vec::new();
    for value in collection(source).elements() {
        let inner = body(value.clone())?;
        output.extend(collection(&inner).elements().iter().cloned());
    }
    form_value(ty, output)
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
    admits_sum_value(&ty, &value).then_some(value)
}

fn admits_sum_value(ty: &ValueType, value: &Value) -> bool {
    let (ValueType::CarriedQuantity(ty), Value::Quantity(value)) = (ty, value) else {
        return ty.admits(value);
    };
    if value.unit() != ty.unit() {
        return false;
    }
    let magnitude = value.magnitude();
    match ty.carrier() {
        filament_exact::QuantityCarrier::Integer { domain, .. } => {
            magnitude.is_integer() && domain.contains(magnitude.numerator())
        }
        filament_exact::QuantityCarrier::Decimal(domain) => domain
            .placement(magnitude)
            .and_then(|placement| placement.materialize())
            .and_then(|placed| placed.admit())
            .is_ok_and(|admitted| admitted.retain().loss().is_none()),
        filament_exact::QuantityCarrier::Rational(domain) => domain.contains(magnitude),
    }
}
