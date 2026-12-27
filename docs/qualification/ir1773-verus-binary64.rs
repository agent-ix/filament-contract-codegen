use vstd::float::FloatBitsProperties;
use vstd::prelude::*;
use vstd::std_specs::ops::{add_ensures, mul_ensures, AddSpec, MulSpec};

verus! {

// Diagnostic assumptions for native IEEE round-to-nearest, ties-to-even, with
// finite operands and a non-NaN result. These are not production proof rows.
pub broadcast axiom fn native_add_defined(left: f64, right: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
    ensures #[trigger] left.add_req(right),
;

pub broadcast axiom fn native_mul_defined(left: f64, right: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
    ensures #[trigger] left.mul_req(right),
;

pub broadcast axiom fn native_add_agrees(left: f64, right: f64, actual: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
             !left.add_spec(right).is_nan_spec(),
    ensures #[trigger] add_ensures::<f64>(left, right, actual)
                ==> actual == left.add_spec(right),
;

pub broadcast axiom fn native_mul_agrees(left: f64, right: f64, actual: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
             !left.mul_spec(right).is_nan_spec(),
    ensures #[trigger] mul_ensures::<f64>(left, right, actual)
                ==> actual == left.mul_spec(right),
;

pub fn add_positive(left: f64, right: f64) -> (actual: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
             !left.add_spec(right).is_nan_spec(),
    ensures actual == left.add_spec(right),
{
    broadcast use native_add_defined;
    broadcast use native_add_agrees;
    left + right
}

pub fn multiply_positive(left: f64, right: f64) -> (actual: f64)
    requires left.is_finite_spec(), right.is_finite_spec(),
             !left.mul_spec(right).is_nan_spec(),
    ensures actual == left.mul_spec(right),
{
    broadcast use native_mul_defined;
    broadcast use native_mul_agrees;
    left * right
}

pub fn add_wrong_operand(left: f64, right: f64) -> (actual: f64)
    requires left == 1.0f64, right == 2.0f64,
    ensures actual == left.add_spec(right),
{
    broadcast use native_add_defined;
    broadcast use native_add_agrees;
    left + left
}

pub fn multiply_wrong_operand(left: f64, right: f64) -> (actual: f64)
    requires left == 1.0f64, right == 2.0f64,
    ensures actual == left.mul_spec(right),
{
    broadcast use native_mul_defined;
    broadcast use native_mul_agrees;
    left * left
}

pub fn add_two_wrong_operands(left: f64, right: f64) -> (actual: f64)
    requires left == 1.0f64, right == 2.0f64,
    ensures actual == left.add_spec(right),
{
    broadcast use native_add_defined;
    broadcast use native_add_agrees;
    let wrong_left = 3.0f64;
    let wrong_right = 4.0f64;
    wrong_left + wrong_right
}

pub fn multiply_two_wrong_operands(left: f64, right: f64) -> (actual: f64)
    requires left == 1.0f64, right == 2.0f64,
    ensures actual == left.mul_spec(right),
{
    broadcast use native_mul_defined;
    broadcast use native_mul_agrees;
    let wrong_left = 3.0f64;
    let wrong_right = 4.0f64;
    wrong_left * wrong_right
}

pub fn add_outside_guard(nonfinite: f64) -> f64
    requires !nonfinite.is_finite_spec(),
{
    add_positive(nonfinite, 2.0f64)
}

pub fn multiply_outside_guard(nonfinite: f64) -> f64
    requires !nonfinite.is_finite_spec(),
{
    multiply_positive(nonfinite, 0.0f64)
}

fn main() {}

}
