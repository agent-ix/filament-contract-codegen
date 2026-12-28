// SPDX-License-Identifier: AGPL-3.0-or-later
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Domain {
    Bool,
    I128,
    DecimalCoefficients,
    I128Unary,
    Narrow,
    Add,
    Sub,
    Negate,
    I64Product,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Proof {
    Kani(&'static str),
    Verus(&'static str),
}

impl Proof {
    pub const fn kani_selector(self) -> Option<&'static str> {
        match self {
            Self::Kani(selector) => Some(selector),
            Self::Verus(_) => None,
        }
    }
}

pub const DECIMAL_EQUALITY: Proof = Proof::Verus("filament_exact::planned_equality");

use self::Proof::Kani;

// Keys name the checked operation. Kani names select proofs/agreement harnesses.
// Verus names identify Exact's executable functions carrying the agreement contract.
pub const PROOFS: &[(&str, Domain, Proof)] = &[
    ("integer.add", Domain::Add, Kani("add")),
    ("integer.sub", Domain::Sub, Kani("sub")),
    ("integer.negate", Domain::Negate, Kani("negate")),
    ("integer.mul", Domain::I64Product, Kani("mul")),
    ("integer.lt", Domain::I128, Kani("lt")),
    ("integer.le", Domain::I128, Kani("le")),
    ("integer.gt", Domain::I128, Kani("gt")),
    ("integer.ge", Domain::I128, Kani("ge")),
    ("integer.eq", Domain::I128, Kani("eq")),
    ("integer.ne", Domain::I128, Kani("ne")),
    ("decimal.eq", Domain::DecimalCoefficients, DECIMAL_EQUALITY),
    ("decimal.ne", Domain::DecimalCoefficients, DECIMAL_EQUALITY),
    ("numeric.convert", Domain::I128Unary, Kani("convert")),
    ("numeric.narrow", Domain::Narrow, Kani("narrow")),
    ("boolean.eq", Domain::Bool, Kani("boolean_eq")),
    ("boolean.ne", Domain::Bool, Kani("boolean_ne")),
    ("boolean.and", Domain::Bool, Kani("boolean_and")),
    ("boolean.or", Domain::Bool, Kani("boolean_or")),
    ("boolean.not", Domain::Bool, Kani("boolean_not")),
    ("boolean.implies", Domain::Bool, Kani("boolean_implies")),
];

#[allow(dead_code)]
pub const CONTROLS: &[(&str, &str)] = &[
    ("integer.add", "bad_add"),
    ("integer.lt", "bad_lt"),
    ("boolean.and", "boolean_bad_and"),
    ("numeric.convert", "bad_convert"),
    ("numeric.narrow", "bad_narrow"),
];

/// Agreement proof for composing an already proved equality prefix with one
/// additional field. These proof selectors do not admit a production operator
/// row by themselves; callers must still prove every field type they emit.
#[allow(
    dead_code,
    reason = "operator-level evidence does not enable composite equality"
)]
pub const COMPOSITE_EQUALITY_STEP: &str = "composite_eq_step";

/// Deliberately wrong form for the composite equality step proof.
#[allow(
    dead_code,
    reason = "operator-level evidence does not enable composite equality"
)]
pub const COMPOSITE_EQUALITY_STEP_CONTROL: &str = "composite_eq_step_drop_last";
