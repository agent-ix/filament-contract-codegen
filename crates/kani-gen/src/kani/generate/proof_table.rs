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

/// Exact agreement proof for the linked-rule enum rank comparator.
#[allow(dead_code, reason = "the standalone proof supports FR-049-AC-12")]
pub const ENUM_RANK_AGREEMENT: &str = "enum_rank_comparison_agrees_with_exact";

/// The same proof with the two inputs swapped only on the generated side.
#[allow(
    dead_code,
    reason = "negative control for the standalone agreement proof"
)]
pub const ENUM_RANK_AGREEMENT_CONTROL: &str = "enum_rank_comparison_swapped_order";

/// Exact's common charge path examines two request slots, then exits the loop.
#[allow(dead_code, reason = "used by the installed agreement runner")]
pub const ENUM_RANK_AGREEMENT_UNWIND: &str = "3";
