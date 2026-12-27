// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_exact::{
    compare_ieee, compare_native_enum, compare_quantity, compare_text, order_numbers, Bounds,
    ComparisonOperator, IeeeComparison, NativeEnum, OrderedOperands, OrderingOperator,
    StorageBudget, Value,
};

use super::{codec::complete, AdmittedShape, Refusal, Scalar, Sequence, Shape};

impl<'a> AdmittedShape<'a> {
    /// Evaluate an admitted ordered relation over its original exact value shape.
    pub fn order(
        &self,
        operator: OrderingOperator,
        left: &Value,
        right: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<bool, Refusal<'a>> {
        self.encode(left, bounds, storage)?;
        self.encode(right, bounds, storage)?;
        let comparison = match operator {
            OrderingOperator::Less => ComparisonOperator::Less,
            OrderingOperator::LessOrEqual => ComparisonOperator::LessOrEqual,
            OrderingOperator::Greater => ComparisonOperator::Greater,
            OrderingOperator::GreaterOrEqual => ComparisonOperator::GreaterOrEqual,
        };
        let operands = match (self.shape(), left, right) {
            (Shape::Scalar(Scalar::Integer(_)), Value::Integer(left), Value::Integer(right)) => {
                OrderedOperands::Integers(left, right)
            }
            (
                Shape::Scalar(Scalar::Rational { .. }),
                Value::Rational(left),
                Value::Rational(right),
            ) => OrderedOperands::Rationals(left, right),
            (
                Shape::Scalar(Scalar::Decimal { .. }),
                Value::Decimal(left),
                Value::Decimal(right),
            ) => OrderedOperands::Decimals(left, right),
            (
                Shape::Scalar(Scalar::Quantity { .. }),
                Value::Quantity(left),
                Value::Quantity(right),
            ) => {
                return complete(
                    compare_quantity(comparison, left, right, bounds, storage)
                        .map_err(|_| unordered("quantity-order"))?,
                );
            }
            (Shape::Tag(shape), Value::Enum(left), Value::Enum(right)) => {
                // Both members come from this same admitted declaration. The
                // native table key is local to the comparison of those ranks.
                let left = NativeEnum::from_member(0, shape, left, bounds, storage)
                    .map_err(Refusal::Stopped)?;
                let right = NativeEnum::from_member(0, shape, right, bounds, storage)
                    .map_err(Refusal::Stopped)?;
                return complete(
                    compare_native_enum(comparison, &left, &right, bounds)
                        .map_err(|_| unordered("enum-order"))?,
                );
            }
            (
                Shape::Seq {
                    kind: Sequence::Text(_),
                    ..
                },
                Value::Text(left),
                Value::Text(right),
            ) => {
                return complete(
                    compare_text(comparison, left, right, bounds, storage)
                        .map_err(|_| unordered("text-order"))?,
                );
            }
            (
                Shape::Bool
                | Shape::Scalar(_)
                | Shape::Tag(_)
                | Shape::Product { .. }
                | Shape::Sum { .. }
                | Shape::Seq { .. }
                | Shape::Map { .. }
                | Shape::Ref { .. },
                _,
                _,
            ) => return Err(unordered("shape-order")),
        };
        complete(order_numbers(operator, operands, bounds, storage))
    }

    /// Evaluate the selected IEEE equality, bit identity, or total-order law.
    pub fn ieee_relation(
        &self,
        comparison: IeeeComparison,
        left: &Value,
        right: &Value,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<bool, Refusal<'a>> {
        self.encode(left, bounds, storage)?;
        self.encode(right, bounds, storage)?;
        if let (Shape::Scalar(Scalar::Float(_)), Value::Float(left), Value::Float(right)) =
            (self.shape(), left, right)
        {
            return complete(
                compare_ieee(comparison, *left, *right, bounds, storage)
                    .map_err(|_| unordered("ieee-comparison"))?,
            );
        }
        Err(unordered("ieee-shape"))
    }
}

fn unordered<'a>(kind: &'static str) -> Refusal<'a> {
    Refusal::Unsupported {
        path: Vec::new(),
        kind,
    }
}
