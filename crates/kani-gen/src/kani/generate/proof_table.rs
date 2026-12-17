// SPDX-License-Identifier: AGPL-3.0-or-later
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Domain {
    Bool,
    I128,
    I128Unary,
    Narrow,
    Add,
    Sub,
    Negate,
    I64Product,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecimalDomain {
    I64Unary,
    I64Pair,
}

// Keys name the checked operation (including the division law); proof names are
// exact Kani selectors in proofs/agreement. Missing rows always decline lowering.
pub const PROOFS: &[(&str, Domain, &str)] = &[
    ("integer.add", Domain::Add, "add"),
    ("integer.sub", Domain::Sub, "sub"),
    ("integer.negate", Domain::Negate, "negate"),
    ("integer.mul", Domain::I64Product, "mul"),
    ("integer.lt", Domain::I128, "lt"),
    ("integer.le", Domain::I128, "le"),
    ("integer.gt", Domain::I128, "gt"),
    ("integer.ge", Domain::I128, "ge"),
    ("integer.eq", Domain::I128, "eq"),
    ("integer.ne", Domain::I128, "ne"),
    ("numeric.convert", Domain::I128Unary, "convert"),
    ("numeric.narrow", Domain::Narrow, "narrow"),
    ("boolean.eq", Domain::Bool, "boolean_eq"),
    ("boolean.ne", Domain::Bool, "boolean_ne"),
    ("boolean.and", Domain::Bool, "boolean_and"),
    ("boolean.or", Domain::Bool, "boolean_or"),
    ("boolean.not", Domain::Bool, "boolean_not"),
    ("boolean.implies", Domain::Bool, "boolean_implies"),
];

// Exact's fixed-scale owner proofs cover scale zero. Scale two stays out until
// its public-dispatch proofs have passed. Rows explicitly bind the generated
// operation to its Exact owner function, coefficient domain, scale, proof
// and proved Kani unwind bound.
pub const DECIMAL_PROOFS: &[(&str, &str, u32, DecimalDomain, &str, u32)] = &[
    (
        "decimal.add",
        "add",
        0,
        DecimalDomain::I64Pair,
        "decimal_add",
        2,
    ),
    (
        "decimal.sub",
        "subtract",
        0,
        DecimalDomain::I64Pair,
        "decimal_subtract",
        2,
    ),
    (
        "decimal.negate",
        "negate",
        0,
        DecimalDomain::I64Unary,
        "decimal_negate",
        2,
    ),
    (
        "decimal.compare",
        "compare",
        0,
        DecimalDomain::I64Pair,
        "decimal_compare",
        3,
    ),
];

#[allow(dead_code)]
pub const CONTROLS: &[(&str, &str)] = &[
    ("integer.add", "bad_add"),
    ("integer.lt", "bad_lt"),
    ("boolean.and", "boolean_bad_and"),
    ("numeric.convert", "bad_convert"),
    ("numeric.narrow", "bad_narrow"),
];

#[allow(dead_code)]
pub const DECIMAL_CONTROLS: &[(&str, &str)] = &[
    ("decimal.add", "bad_decimal_add"),
    ("decimal.sub", "bad_decimal_subtract"),
    ("decimal.negate", "bad_decimal_negate"),
    ("decimal.compare", "bad_decimal_compare"),
];
