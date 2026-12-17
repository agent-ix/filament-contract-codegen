//! Checked machine arithmetic for Decimal values carried by user-owned signed integers.
//!
//! The integer remains the symbolic/user carrier. The Decimal view supplies each value's scale;
//! this module never infers a Decimal from a Rust type name and never constructs `NativeDecimal`.
//! Operations use checked `i128` intermediates and preserve the selected representation scale.

use std::cmp::Ordering;

/// A signed integer coefficient and the scale supplied by its admitted Decimal view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ScaledInteger {
    pub(crate) coefficient: i64,
    pub(crate) scale: u32,
}

/// A result represented in the checked arithmetic width, before the caller checks its result view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DecimalResult {
    pub(crate) coefficient: i128,
    pub(crate) scale: u32,
}

/// The rounding policy explicitly carried by a Decimal view or operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DecimalRounding {
    Exact,
    TowardZero,
    TowardPositive,
    TowardNegative,
    NearestEven,
    NearestAway,
}

/// A machine-width refusal. Generation must settle the item as unsupported and emit no harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DecimalArithmeticRefusal {
    /// The exact decimal power needed for scale alignment does not fit `i128`.
    ScaleFactorNotRepresentable { exponent: u32 },
    /// An aligned coefficient or arithmetic result does not fit `i128`.
    IntermediateNotRepresentable,
    /// Scale addition or the requested scale conversion is outside the supported scale domain.
    ScaleNotRepresentable,
    /// Exact rounding would discard a nonzero digit.
    InexactRounding,
}

fn power_of_ten(exponent: u32) -> Result<i128, DecimalArithmeticRefusal> {
    let mut power = 1_i128;
    for _ in 0..exponent {
        power = power
            .checked_mul(10)
            .ok_or(DecimalArithmeticRefusal::ScaleFactorNotRepresentable { exponent })?;
    }
    Ok(power)
}

fn align(value: ScaledInteger, scale: u32) -> Result<i128, DecimalArithmeticRefusal> {
    let exponent = scale
        .checked_sub(value.scale)
        .ok_or(DecimalArithmeticRefusal::ScaleNotRepresentable)?;
    i128::from(value.coefficient)
        .checked_mul(power_of_ten(exponent)?)
        .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)
}

/// Compare mathematical values, aligning both coefficients to the larger retained scale.
pub(crate) fn compare(
    left: ScaledInteger,
    right: ScaledInteger,
) -> Result<Ordering, DecimalArithmeticRefusal> {
    let scale = left.scale.max(right.scale);
    Ok(align(left, scale)?.cmp(&align(right, scale)?))
}

/// Add two values at the larger input scale, with no implicit rounding.
pub(crate) fn add(
    left: ScaledInteger,
    right: ScaledInteger,
) -> Result<DecimalResult, DecimalArithmeticRefusal> {
    let scale = left.scale.max(right.scale);
    let coefficient = align(left, scale)?
        .checked_add(align(right, scale)?)
        .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)?;
    Ok(DecimalResult { coefficient, scale })
}

/// Subtract two values at the larger input scale, with no implicit rounding.
pub(crate) fn subtract(
    left: ScaledInteger,
    right: ScaledInteger,
) -> Result<DecimalResult, DecimalArithmeticRefusal> {
    let scale = left.scale.max(right.scale);
    let coefficient = align(left, scale)?
        .checked_sub(align(right, scale)?)
        .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)?;
    Ok(DecimalResult { coefficient, scale })
}

/// Multiply by an integer constant without changing the value's scale.
pub(crate) fn multiply_constant(
    value: ScaledInteger,
    constant: i64,
) -> Result<DecimalResult, DecimalArithmeticRefusal> {
    let coefficient = i128::from(value.coefficient)
        .checked_mul(i128::from(constant))
        .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)?;
    Ok(DecimalResult {
        coefficient,
        scale: value.scale,
    })
}

/// Multiply two values. Their scales add; an explicit rule can then call [`round_to_scale`].
pub(crate) fn multiply(
    left: ScaledInteger,
    right: ScaledInteger,
) -> Result<DecimalResult, DecimalArithmeticRefusal> {
    let coefficient = i128::from(left.coefficient)
        .checked_mul(i128::from(right.coefficient))
        .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)?;
    let scale = left
        .scale
        .checked_add(right.scale)
        .ok_or(DecimalArithmeticRefusal::ScaleNotRepresentable)?;
    Ok(DecimalResult { coefficient, scale })
}

/// Convert a result to an explicitly requested scale under the supplied rounding rule.
///
/// Increasing scale is exact multiplication by a power of ten. Decreasing scale performs
/// division and applies `rounding`; this function is called only when the checked rule requests
/// that rounding step.
pub(crate) fn round_to_scale(
    value: DecimalResult,
    target_scale: u32,
    rounding: DecimalRounding,
) -> Result<DecimalResult, DecimalArithmeticRefusal> {
    match target_scale.cmp(&value.scale) {
        Ordering::Equal => Ok(value),
        Ordering::Greater => {
            let exponent = target_scale - value.scale;
            let coefficient = value
                .coefficient
                .checked_mul(power_of_ten(exponent)?)
                .ok_or(DecimalArithmeticRefusal::IntermediateNotRepresentable)?;
            Ok(DecimalResult {
                coefficient,
                scale: target_scale,
            })
        }
        Ordering::Less => {
            let exponent = value.scale - target_scale;
            let divisor = power_of_ten(exponent)?;
            let quotient = value.coefficient / divisor;
            let remainder = value.coefficient % divisor;
            if remainder == 0 {
                return Ok(DecimalResult {
                    coefficient: quotient,
                    scale: target_scale,
                });
            }
            let sign = value.coefficient.signum();
            let rounded = match rounding {
                DecimalRounding::Exact => return Err(DecimalArithmeticRefusal::InexactRounding),
                DecimalRounding::TowardZero => quotient,
                DecimalRounding::TowardPositive => {
                    if sign > 0 {
                        quotient + 1
                    } else {
                        quotient
                    }
                }
                DecimalRounding::TowardNegative => {
                    if sign < 0 {
                        quotient - 1
                    } else {
                        quotient
                    }
                }
                DecimalRounding::NearestEven | DecimalRounding::NearestAway => {
                    let twice_remainder = remainder.unsigned_abs().checked_mul(2);
                    let divisor_magnitude = divisor as u128;
                    match twice_remainder.cmp(&Some(divisor_magnitude)) {
                        Ordering::Less => quotient,
                        Ordering::Greater => quotient + sign,
                        Ordering::Equal => match rounding {
                            DecimalRounding::NearestEven if quotient % 2 == 0 => quotient,
                            DecimalRounding::NearestEven | DecimalRounding::NearestAway => {
                                quotient + sign
                            }
                            _ => unreachable!("matched nearest rounding mode"),
                        },
                    }
                }
            };
            Ok(DecimalResult {
                coefficient: rounded,
                scale: target_scale,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-051-AC-3", "TC-065")]
    #[test]
    fn checked_decimal_arithmetic_uses_the_view_scale_for_full_width_money() {
        let cents = |coefficient| ScaledInteger {
            coefficient,
            scale: 2,
        };
        let billion = 100_000_000_000_i64;
        let trillion = 100_000_000_000_000_i64;

        assert_eq!(
            compare(cents(billion), cents(billion - 1)),
            Ok(Ordering::Greater)
        );
        assert_eq!(
            add(cents(trillion), cents(-trillion + 1)),
            Ok(DecimalResult {
                coefficient: 1,
                scale: 2
            })
        );
        assert_eq!(
            subtract(cents(trillion), cents(-trillion)),
            Ok(DecimalResult {
                coefficient: 200_000_000_000_000,
                scale: 2
            })
        );
        assert_eq!(
            multiply_constant(cents(billion), 3),
            Ok(DecimalResult {
                coefficient: 300_000_000_000,
                scale: 2
            })
        );
        assert_eq!(
            multiply(cents(trillion), cents(trillion)),
            Ok(DecimalResult {
                coefficient: 10_000_000_000_000_000_000_000_000_000_i128,
                scale: 4,
            })
        );
    }

    #[trace("FR-051-AC-3", "TC-065")]
    #[test]
    fn scale_alignment_is_exact_and_view_scale_is_retained() {
        let dollars = ScaledInteger {
            coefficient: 1_000_000_000_000,
            scale: 0,
        };
        let cents = ScaledInteger {
            coefficient: -100_000_000_000_000,
            scale: 2,
        };
        assert_eq!(
            add(dollars, cents),
            Ok(DecimalResult {
                coefficient: 0,
                scale: 2
            })
        );
        assert_eq!(compare(dollars, cents), Ok(Ordering::Greater));
    }

    #[trace("FR-051-AC-4", "TC-065")]
    #[test]
    fn decimal_rounding_occurs_only_at_an_explicit_scale_conversion() {
        let value = DecimalResult {
            coefficient: 125,
            scale: 3,
        };
        assert_eq!(
            round_to_scale(value, 2, DecimalRounding::NearestEven),
            Ok(DecimalResult {
                coefficient: 12,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(
                DecimalResult {
                    coefficient: 135,
                    scale: 3
                },
                2,
                DecimalRounding::NearestEven,
            ),
            Ok(DecimalResult {
                coefficient: 14,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(
                DecimalResult {
                    coefficient: -125,
                    scale: 3
                },
                2,
                DecimalRounding::NearestAway,
            ),
            Ok(DecimalResult {
                coefficient: -13,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(value, 2, DecimalRounding::TowardZero),
            Ok(DecimalResult {
                coefficient: 12,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(value, 2, DecimalRounding::TowardPositive),
            Ok(DecimalResult {
                coefficient: 13,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(
                DecimalResult {
                    coefficient: -125,
                    scale: 3
                },
                2,
                DecimalRounding::TowardNegative,
            ),
            Ok(DecimalResult {
                coefficient: -13,
                scale: 2
            })
        );
        assert_eq!(
            round_to_scale(value, 2, DecimalRounding::Exact),
            Err(DecimalArithmeticRefusal::InexactRounding)
        );
    }

    #[trace("FR-051-AC-5", "TC-065")]
    #[test]
    fn decimal_machine_refuses_unrepresentable_scale_or_intermediate() {
        let maximum = ScaledInteger {
            coefficient: i64::MAX,
            scale: 0,
        };
        assert_eq!(
            align(maximum, u32::MAX),
            Err(DecimalArithmeticRefusal::ScaleFactorNotRepresentable { exponent: u32::MAX })
        );
        assert_eq!(
            align(maximum, 20),
            Err(DecimalArithmeticRefusal::IntermediateNotRepresentable)
        );
        assert_eq!(
            multiply(
                ScaledInteger {
                    coefficient: 1,
                    scale: u32::MAX
                },
                ScaledInteger {
                    coefficient: 1,
                    scale: 1
                },
            ),
            Err(DecimalArithmeticRefusal::ScaleNotRepresentable)
        );
    }
}
