// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{CollectionType, Integer, ValueType};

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

fn form_value(
    execution: &Execution,
    ty: CollectionType,
    elements: Vec<Value>,
) -> Result<Value, Stop> {
    for element in &elements {
        execution.bounds.poll()?;
        if !admits_sum_value(execution, ty.element(), element)? {
            return Err(invalid_value());
        }
    }
    completed(filament_exact::form(
        &ty,
        elements,
        &execution.bounds,
        &execution.storage,
    ))
}

fn same_collection(left: &Value, right: &Value) -> bool {
    // Collection payloads are immutable. A retained allocation has the checked prestate's
    // schema and elements, including any nested contents.
    matches!((left, right), (Value::Collection(left), Value::Collection(right)) if std::ptr::eq(&**left, &**right))
}

fn ordered_set_poststate(
    execution: &Execution,
    ty: &CollectionType,
    value: &Value,
    admits: impl Fn(&Value) -> bool,
    equal: impl Fn(&Value, &Value) -> bool,
) -> Result<bool, Stop> {
    let Value::Collection(value) = value else {
        return Ok(false);
    };
    let elements = value.elements();
    if value.collection_type() != ty
        || ty
            .bound()
            .is_some_and(|bound| bound.violation(elements.len() as u64).is_some())
    {
        return Ok(false);
    }
    for (index, candidate) in elements.iter().enumerate() {
        execution.bounds.poll()?;
        if !admits(candidate) {
            return Ok(false);
        }
        for prior in &elements[..index] {
            execution.bounds.poll()?;
            if equal(prior, candidate) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn range_value(
    execution: &Execution,
    ty: CollectionType,
    low: &Integer,
    high: &Integer,
    mut body: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let mut index = low.checked_copy(&execution.bounds, &execution.storage)?;
    let maximum = ty.bound().ok_or_else(invalid_value)?.maximum();
    let mut elements = ValueBuffer::new(
        execution,
        usize::try_from(maximum).map_err(|_| capacity_stop())?,
    )?;
    for _ in 0..maximum {
        execution.bounds.poll()?;
        if &index > high {
            break;
        }
        elements.values.push(body(as_integer_value(
            index.checked_copy(&execution.bounds, &execution.storage)?,
        ))?);
        index = completed(filament_exact::evaluate_integer_arithmetic(
            filament_exact::IntegerArithmetic::Add(&index, &Integer::one()),
            None,
            &execution.bounds,
            &execution.storage,
        ))?;
    }
    if &index <= high {
        return Err(invalid_value());
    }
    form_value(execution, ty, elements.values)
}

fn map_value(
    execution: &Execution,
    ty: CollectionType,
    source: &Value,
    mut body: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let source = collection(source).elements();
    let mut output = ValueBuffer::new(execution, source.len())?;
    for value in source {
        execution.bounds.poll()?;
        output.values.push(body(
            value.checked_copy(&execution.bounds, &execution.storage)?,
        )?);
    }
    form_value(execution, ty, output.values)
}

fn filter_value(
    execution: &Execution,
    ty: CollectionType,
    source: &Value,
    mut predicate: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let source = collection(source).elements();
    let mut output = ValueBuffer::new(execution, source.len())?;
    for value in source {
        execution.bounds.poll()?;
        if boolean(&predicate(
            value.checked_copy(&execution.bounds, &execution.storage)?,
        )?) {
            output
                .values
                .push(value.checked_copy(&execution.bounds, &execution.storage)?);
        }
    }
    form_value(execution, ty, output.values)
}

fn count_value(
    execution: &Execution,
    source: &Value,
    mut predicate: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let mut count = 0u64;
    for value in collection(source).elements() {
        execution.bounds.poll()?;
        if boolean(&predicate(
            value.checked_copy(&execution.bounds, &execution.storage)?,
        )?) {
            count += 1;
        }
    }
    Ok(as_integer_value(Integer::from(count)))
}

fn only_value(
    execution: &Execution,
    source: &Value,
    mut body: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    execution.bounds.poll()?;
    let [value] = collection(source).elements() else {
        return Err(Stop::Semantic(filament_exact::SemanticStop::Undefined(
            filament_exact::Undefined::NoElement,
        )));
    };
    body(value.checked_copy(&execution.bounds, &execution.storage)?)
}

fn sum_value(
    execution: &Execution,
    ty: ValueType,
    source: &Value,
    mut body: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let mut total = None;
    for value in collection(source).elements() {
        execution.bounds.poll()?;
        let next = body(value.checked_copy(&execution.bounds, &execution.storage)?)?;
        let next = match total {
            Some(previous) => sum_pair(execution, &ty, previous, next)?,
            None => next,
        };
        if !admits_sum_value(execution, &ty, &next)? {
            return Err(Stop::Semantic(filament_exact::SemanticStop::Undefined(
                filament_exact::Undefined::SumOutOfDomain,
            )));
        }
        total = Some(next);
    }
    let value = match total {
        Some(total) => total,
        None => sum_zero(execution, &ty)?,
    };
    admitted_value(execution, ty, value)
}

fn sum_zero(execution: &Execution, ty: &ValueType) -> Result<Value, Stop> {
    match ty {
        ValueType::Integer | ValueType::Int(_) => Ok(as_integer_value(Integer::zero())),
        ValueType::Rational(_) => Ok(Value::Rational(filament_exact::Rational::from_parts(
            &Integer::zero(),
            &Integer::one(),
            &execution.bounds,
            &execution.storage,
        )?)),
        ValueType::Decimal(_) => Ok(Value::Decimal(filament_exact::Decimal::from_coefficient(
            Integer::zero(),
            0,
            &execution.bounds,
            &execution.storage,
        )?)),
        ValueType::Float(ty) => Ok(Value::Float(match ty.width() {
            filament_exact::IeeeWidth::Binary32 => filament_exact::IeeeValue::binary32(0),
            filament_exact::IeeeWidth::Binary64 => filament_exact::IeeeValue::binary64(0),
        })),
        ValueType::Quantity(unit) => quantity_zero(execution, unit),
        ValueType::CarriedQuantity(ty) => quantity_zero(execution, ty.unit()),
        _ => Err(invalid_value()),
    }
}

fn quantity_zero(execution: &Execution, unit: &filament_exact::UnitId) -> Result<Value, Stop> {
    execution.bounds.poll()?;
    Ok(Value::Quantity(filament_exact::Quantity::new(
        filament_exact::Rational::from_parts(
            &Integer::zero(),
            &Integer::one(),
            &execution.bounds,
            &execution.storage,
        )?,
        unit.clone(),
    )))
}

fn ieee_equal(execution: &Execution, left: &Value, right: &Value) -> Result<bool, Stop> {
    let (Value::Float(left), Value::Float(right)) = (left, right) else {
        return Err(invalid_value());
    };
    completed(
        filament_exact::compare_ieee(
            filament_exact::IeeeComparison::NumericEqual,
            *left,
            *right,
            &execution.bounds,
            &execution.storage,
        )
        .map_err(|_| invalid_value())?,
    )
}

fn quantity_equal(execution: &Execution, left: &Value, right: &Value) -> Result<bool, Stop> {
    let (Value::Quantity(left), Value::Quantity(right)) = (left, right) else {
        return Err(invalid_value());
    };
    completed(
        filament_exact::compare_quantity(
            filament_exact::ComparisonOperator::Equal,
            left,
            right,
            &execution.bounds,
            &execution.storage,
        )
        .map_err(|_| invalid_value())?,
    )
}

fn integer_operation(
    execution: &Execution,
    operation: filament_exact::IntegerArithmetic<'_>,
) -> Result<Value, Stop> {
    Ok(as_integer_value(completed(
        filament_exact::evaluate_integer_arithmetic(
            operation,
            None,
            &execution.bounds,
            &execution.storage,
        ),
    )?))
}

fn sum_pair(
    execution: &Execution,
    ty: &ValueType,
    left: Value,
    right: Value,
) -> Result<Value, Stop> {
    match (ty, left, right) {
        (ValueType::Integer | ValueType::Int(_), Value::Integer(left), Value::Integer(right)) => {
            integer_operation(
                execution,
                filament_exact::IntegerArithmetic::Add(&left, &right),
            )
        }
        (ValueType::Rational(domain), Value::Rational(left), Value::Rational(right)) => Ok(
            Value::Rational(completed(filament_exact::evaluate_rational_arithmetic(
                filament_exact::RationalArithmetic::Add(&left, &right),
                Some(domain),
                &execution.bounds,
                &execution.storage,
            ))?),
        ),
        (ValueType::Decimal(domain), Value::Decimal(left), Value::Decimal(right)) => {
            let result = completed(filament_exact::evaluate_decimal(
                filament_exact::DecimalOperation::Add(&left, &right),
                domain,
                &execution.bounds,
                &execution.storage,
            ))?;
            Ok(Value::Decimal(
                result
                    .value()
                    .checked_copy(&execution.bounds, &execution.storage)?,
            ))
        }
        (ValueType::Float(domain), Value::Float(left), Value::Float(right)) => {
            let result = completed(
                filament_exact::evaluate_ieee(
                    filament_exact::IeeeOperation::Add(left, right),
                    domain.rounding(),
                    &execution.bounds,
                    &execution.storage,
                )
                .map_err(|_| invalid_value())?,
            )?;
            Ok(Value::Float(result.value()))
        }
        (
            ValueType::Quantity(_) | ValueType::CarriedQuantity(_),
            Value::Quantity(left),
            Value::Quantity(right),
        ) => Ok(Value::Quantity(completed(
            filament_exact::evaluate_quantity_arithmetic(
                filament_exact::QuantityArithmetic::Add(&left, &right),
                &execution.bounds,
                &execution.storage,
            )
            .map_err(|_| invalid_value())?,
        )?)),
        _ => Err(invalid_value()),
    }
}

fn quantify_value(
    execution: &Execution,
    source: &Value,
    universal: bool,
    mut predicate: impl FnMut(Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    for value in collection(source).elements() {
        execution.bounds.poll()?;
        if boolean(&predicate(
            value.checked_copy(&execution.bounds, &execution.storage)?,
        )?) != universal
        {
            return Ok(Value::Boolean(!universal));
        }
    }
    Ok(Value::Boolean(universal))
}

fn contains_value(execution: &Execution, source: &Value, probe: &Value) -> Result<Value, Stop> {
    for value in collection(source).elements() {
        execution.bounds.poll()?;
        if membership_equal(execution, probe, value)? {
            return Ok(Value::Boolean(true));
        }
    }
    Ok(Value::Boolean(false))
}

fn remove_value(
    execution: &Execution,
    ty: CollectionType,
    source: &Value,
    probe: &Value,
) -> Result<Value, Stop> {
    let source = collection(source).elements();
    let mut removed = false;
    let mut output = ValueBuffer::new(execution, source.len())?;
    for value in source {
        execution.bounds.poll()?;
        if !removed && membership_equal(execution, probe, value)? {
            removed = true;
        } else {
            output
                .values
                .push(value.checked_copy(&execution.bounds, &execution.storage)?);
        }
    }
    form_value(execution, ty, output.values)
}

fn copy_tail(
    execution: &Execution,
    ty: CollectionType,
    source: &Value,
    skip: usize,
) -> Result<Value, Stop> {
    let source = collection(source).elements();
    let mut output = ValueBuffer::new(execution, source.len().saturating_sub(skip))?;
    for value in source.iter().skip(skip) {
        execution.bounds.poll()?;
        output
            .values
            .push(value.checked_copy(&execution.bounds, &execution.storage)?);
    }
    form_value(execution, ty, output.values)
}

fn fold_value(
    execution: &Execution,
    source: &Value,
    seed: Option<Value>,
    mut step: impl FnMut(Value, Value) -> Result<Value, Stop>,
) -> Result<Value, Stop> {
    let mut values = collection(source).elements().iter();
    let mut accumulator = match seed {
        Some(seed) => seed,
        None => values
            .next()
            .ok_or_else(|| {
                Stop::Semantic(filament_exact::SemanticStop::Undefined(
                    filament_exact::Undefined::EmptyReduction,
                ))
            })?
            .checked_copy(&execution.bounds, &execution.storage)?,
    };
    for value in values {
        execution.bounds.poll()?;
        accumulator = step(
            accumulator,
            value.checked_copy(&execution.bounds, &execution.storage)?,
        )?;
    }
    Ok(accumulator)
}

fn admitted_value(execution: &Execution, ty: ValueType, value: Value) -> Result<Value, Stop> {
    if admits_sum_value(execution, &ty, &value)? {
        Ok(value)
    } else {
        Err(invalid_value())
    }
}

fn admits_sum_value(execution: &Execution, ty: &ValueType, value: &Value) -> Result<bool, Stop> {
    use filament_semantic_value::declaration::{EnvironmentError, TypeEnvironment};
    TypeEnvironment::default()
        .admits(ty, value, &execution.bounds, &execution.storage)
        .map_err(|error| match error {
            EnvironmentError::Stopped(stop) => stop,
            EnvironmentError::Failure(_) => invalid_value(),
        })
}
