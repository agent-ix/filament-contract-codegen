// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admission of plain operations. The proof crate includes the private renderer directly,
//! so an unproved candidate can be checked without making it available to user proofs.

#[path = "machine.rs"]
mod renderer;

use filament_exact::{Bounds, Decimal, Integer, Stop, StorageBudget};
use ix_trace_rs::implements;

use crate::core::rust_literal::i128_literal;

type Interval = (i128, i128);
#[path = "proof_table.rs"]
mod proof_table;
use proof_table::{Domain, DECIMAL_EQUALITY, PROOFS};

impl Domain {
    fn admits(self, operands: &[Interval]) -> bool {
        if operands.iter().any(|(lo, hi)| lo > hi) {
            return false;
        }
        match (self, operands) {
            (Self::Bool, []) => true,
            (Self::I128, [_, _]) => true,
            (Self::I128Unary, [_]) => true,
            (Self::Narrow, [_, _]) => true,
            (Self::Negate, [(lo, _)]) => *lo != i128::MIN,
            (Self::Add, [(al, ah), (bl, bh)]) => {
                al.checked_add(*bl).is_some() && ah.checked_add(*bh).is_some()
            }
            (Self::Sub, [(al, ah), (bl, bh)]) => {
                al.checked_sub(*bh).is_some() && ah.checked_sub(*bl).is_some()
            }
            // The agreement proof covers products that fit in i64. A bilinear
            // product reaches both extrema at corners of the operand intervals.
            (Self::I64Product, [(al, ah), (bl, bh)]) => {
                let signed =
                    |lower, upper| i64::try_from(lower).ok().zip(i64::try_from(upper).ok());
                let Some(((al, ah), (bl, bh))) = signed(*al, *ah).zip(signed(*bl, *bh)) else {
                    return false;
                };
                [al, ah]
                    .into_iter()
                    .all(|a| [bl, bh].into_iter().all(|b| a.checked_mul(b).is_some()))
            }
            _ => false,
        }
    }
}

fn admitted(op: &str, operands: &[Interval]) -> bool {
    PROOFS.iter().any(|&(key, domain, proof)| {
        key == op && proof.kani_selector().is_some() && domain.admits(operands)
    })
}

#[implements("FR-038-AC-4")]
pub(super) fn expression(op: &str, operands: &[Interval], a: &str, b: &str) -> Option<String> {
    let key = op.strip_prefix("filament.op.").unwrap_or(op);
    if !admitted(key, operands) {
        return None;
    }
    renderer::expression(key, a, b)
}

/// A checked coefficient at one statically determined scale.
pub(super) struct DecimalCoefficient {
    pub interval: Interval,
    pub scale: u32,
    pub expression: String,
}

impl DecimalCoefficient {
    pub(super) fn literal(coefficient: i128, scale: u32) -> Self {
        Self {
            interval: (coefficient, coefficient),
            scale,
            expression: i128_literal(coefficient),
        }
    }

    /// Read the retained pair or Exact's normalized literal for a scale-zero draw.
    /// The mixed-scale agreement covers signed i128 coefficients in both pairs.
    pub(super) fn from_literal(
        value: &Decimal,
        scale: u32,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Option<Self>, Stop> {
        let coefficient = |integer: &Integer| {
            let text = integer.to_decimal_text(bounds, storage)?;
            Ok::<_, Stop>(text.as_str().parse::<i128>().ok())
        };
        let retained = value.representation();
        let pair = if retained.scale() == scale {
            retained
        } else if scale == 0
            && value.normalized().scale() == 0
            && coefficient(retained.coefficient())?.is_some()
        {
            value.normalized()
        } else {
            return Ok(None);
        };
        Ok(coefficient(pair.coefficient())?.map(|coefficient| Self::literal(coefficient, scale)))
    }
}

#[implements("FR-038-AC-4")]
pub(super) fn decimal_comparison(
    operation: &str,
    left: DecimalCoefficient,
    right: DecimalCoefficient,
) -> Option<String> {
    let operation = operation.strip_prefix("filament.op.").unwrap_or(operation);
    if left.scale != right.scale
        || [left.interval, right.interval]
            .into_iter()
            .any(|(lower, upper)| lower > upper)
        || !PROOFS.contains(&(operation, Domain::DecimalCoefficients, DECIMAL_EQUALITY))
    {
        return None;
    }
    renderer::expression(operation, &left.expression, &right.expression)
}

#[implements("FR-015-AC-182")]
pub(super) fn inclusive_membership(value: &str, minimum: &str, maximum: &str) -> String {
    renderer::inclusive_membership(value, minimum, maximum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use std::collections::BTreeSet;
    use syn::visit::Visit;

    #[derive(Default)]
    struct Keys(BTreeSet<String>);

    impl<'ast> Visit<'ast> for Keys {
        fn visit_pat(&mut self, pat: &'ast syn::Pat) {
            if let syn::Pat::Lit(syn::PatLit {
                lit: syn::Lit::Str(key),
                ..
            }) = pat
            {
                self.0.insert(key.value());
            }
            syn::visit::visit_pat(self, pat);
        }
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn every_plain_rendering_has_one_proved_domain() {
        let mut keys = Keys::default();
        keys.visit_file(
            &syn::parse_file(include_str!("../../../../core/src/core/machine.rs")).unwrap(),
        );
        assert!(!keys.0.is_empty());
        let mut selectors = BTreeSet::new();
        for &(key, domain, proof) in PROOFS {
            assert!(keys.0.remove(key), "duplicate or unused row {key}");
            match proof {
                proof_table::Proof::Kani(selector) => {
                    assert!(!matches!(key, "decimal.eq" | "decimal.ne"));
                    assert!(selectors.insert(selector), "reused selector {selector}");
                }
                proof_table::Proof::Verus(function) => {
                    assert!(matches!(key, "decimal.eq" | "decimal.ne"));
                    assert_eq!(domain, Domain::DecimalCoefficients);
                    assert_eq!(function, "filament_exact::planned_equality");
                }
            }
        }
        assert!(keys.0.is_empty(), "unproved renderings: {:?}", keys.0);
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn missing_rows_and_partial_intervals_decline_plain_lowering() {
        let d = (i128::MIN, i128::MAX);
        let zero = (0, 0);
        let one = (1, 1);
        assert!(expression("integer.add", &[d, zero], "x", "y").is_some());
        assert!(expression("integer.add", &[d, one], "x", "y").is_none());
        assert!(expression("integer.sub", &[d, one], "x", "y").is_none());
        assert!(expression("integer.negate", &[d], "x", "").is_none());
        let wide = (i128::from(i64::MIN), i128::from(i64::MAX));
        assert!(expression("integer.mul", &[wide, one], "x", "y").is_some());
        assert!(expression("integer.mul", &[wide, wide], "x", "y").is_none());
        assert!(expression("integer.mul", &[d, zero], "x", "y").is_none());
        for key in [
            "integer.div",
            "integer.rem",
            "integer.mod",
            "integer.unknown",
        ] {
            assert!(expression(key, &[one, one], "x", "y").is_none());
        }
        assert!(expression("numeric.convert", &[d], "x", "").is_some());
        assert!(expression("numeric.narrow", &[d, (0, 0)], "x", "").is_some());
        assert!(expression("numeric.narrow", &[(1, 0), (0, 0)], "x", "").is_none());
        assert!(expression("numeric.unknown", &[d], "x", "").is_none());
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn decimal_comparison_requires_matching_coefficient_scales() {
        for (operation, symbol) in [("decimal.eq", "=="), ("decimal.ne", "!=")] {
            assert_eq!(
                decimal_comparison(
                    operation,
                    DecimalCoefficient::literal(1, 0),
                    DecimalCoefficient::literal(10, 0),
                ),
                Some(format!("(1_i128 {symbol} 10_i128)"))
            );
            assert!(decimal_comparison(
                operation,
                DecimalCoefficient::literal(1, 0),
                DecimalCoefficient::literal(10, 1),
            )
            .is_none());
            assert!(expression(operation, &[(1, 1), (10, 10)], "a", "b").is_none());
        }
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn decimal_literal_fold_requires_the_retained_signed_width() {
        let bounds = Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage = StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
        let read = |text: &str, scale| {
            let coefficient = Integer::parse_canonical(text, &bounds, &storage).unwrap();
            Decimal::from_coefficient(coefficient, scale, &bounds, &storage).unwrap()
        };
        let fold = |value: &Decimal| {
            DecimalCoefficient::from_literal(value, 0, &bounds, &storage).unwrap()
        };

        let minimum =
            Decimal::from_coefficient(Integer::from(i128::MIN), 0, &bounds, &storage).unwrap();
        assert_eq!(fold(&minimum).unwrap().interval, (i128::MIN, i128::MIN));

        let in_range = read("170141183460469231731687303715884105720", 1);
        let expected = 17014118346046923173168730371588410572_i128;
        assert_eq!(fold(&in_range).unwrap().interval, (expected, expected));

        let wider = read("170141183460469231731687303715884105730", 1);
        assert_eq!(wider.normalized().scale(), 0);
        assert_eq!(
            wider.normalized().coefficient(),
            &Integer::from(17014118346046923173168730371588410573_i128)
        );
        assert!(fold(&wider).is_none());
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn multiplication_requires_every_corner_to_fit_the_proved_signed_domain() {
        let min = i128::from(i64::MIN);
        let max = i128::from(i64::MAX);
        let admitted = |left, right| expression("integer.mul", &[left, right], "x", "y").is_some();
        assert!(!admitted((max, max), (2, 2)), "MAX * 2");
        assert!(!admitted((min, min), (-1, -1)), "MIN * -1");
        assert!(
            !admitted((min, 0), (-1, 1)),
            "only the lower-left corner overflows"
        );
        assert!(
            !admitted((min, 0), (0, 2)),
            "only the lower-right corner overflows"
        );
        assert!(admitted((max, max), (1, 1)), "MAX * 1");
        assert!(
            admitted((min, max), (0, 0)),
            "the full signed interval times zero"
        );
    }
}
