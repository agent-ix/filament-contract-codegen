// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admission of plain operations. The proof crate includes the private renderer directly,
//! so an unproved candidate can be checked without making it available to user proofs.

#[path = "machine.rs"]
mod renderer;

use ix_trace_rs::implements;

type Interval = (i128, i128);
#[path = "proof_table.rs"]
mod proof_table;
use proof_table::{DecimalDomain, Domain, DECIMAL_PROOFS, PROOFS};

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
            // Products attain their extrema at corners. Check operand width even for 0*x.
            (Self::I64Product, [(al, ah), (bl, bh)]) => {
                operands
                    .iter()
                    .all(|&(l, h)| i64::try_from(l).is_ok() && i64::try_from(h).is_ok())
                    && [*al, *ah]
                        .iter()
                        .all(|a| [*bl, *bh].iter().all(|b| i64::try_from(a * b).is_ok()))
            }
            _ => false,
        }
    }
}

fn admitted(op: &str, operands: &[Interval]) -> bool {
    PROOFS
        .iter()
        .any(|&(key, domain, _)| key == op && domain.admits(operands))
}

#[implements("FR-038-AC-4")]
pub(super) fn expression(op: &str, operands: &[Interval], a: &str, b: &str) -> Option<String> {
    let key = op.strip_prefix("filament.op.").unwrap_or(op);
    if !admitted(key, operands) {
        return None;
    }
    renderer::expression(key, a, b)
}

/// Render a fixed-scale Decimal operation only when the complete coefficient
/// intervals fit an Exact-backed Decimal proof row.
#[implements("FR-038-AC-4")]
#[allow(dead_code)]
pub(super) fn decimal_expression(
    op: &str,
    scales: &[u32],
    operands: &[Interval],
    a: &str,
    b: &str,
) -> Option<String> {
    let key = op.strip_prefix("filament.op.").unwrap_or(op);
    let (_, _, row_scale, domain, _, _) = DECIMAL_PROOFS
        .iter()
        .find(|&&(row_key, _, _, _, _, _)| row_key == key)?;
    let expected_scales = match key {
        "decimal.add" | "decimal.sub" => 3,
        "decimal.negate" | "decimal.compare" => 2,
        _ => return None,
    };
    if scales.len() != expected_scales
        || scales.iter().any(|scale| scale != row_scale)
        || operands.iter().any(|(lo, hi)| lo > hi)
    {
        return None;
    }
    let arity_matches = match (domain, operands) {
        (DecimalDomain::I64Unary, [_]) | (DecimalDomain::I64Pair, [_, _]) => true,
        _ => false,
    };
    let coefficients_fit = operands
        .iter()
        .all(|&(lo, hi)| i64::try_from(lo).is_ok() && i64::try_from(hi).is_ok());
    if !arity_matches || !coefficients_fit {
        return None;
    }
    renderer::expression(key, a, b)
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
        keys.visit_file(&syn::parse_file(include_str!("machine.rs")).unwrap());
        assert!(!keys.0.is_empty());
        let mut selectors = BTreeSet::new();
        for &(key, _, proof) in PROOFS {
            assert!(keys.0.remove(key), "duplicate or unused row {key}");
            assert!(selectors.insert(proof), "reused selector {proof}");
        }
        for &(key, _, _, _, proof, _) in DECIMAL_PROOFS {
            assert!(keys.0.remove(key), "duplicate or unused Decimal row {key}");
            assert!(selectors.insert(proof), "reused selector {proof}");
        }
        assert!(keys.0.is_empty(), "unproved renderings: {:?}", keys.0);
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn decimal_rows_require_the_proved_scale_and_full_i64_intervals() {
        let full = (i128::from(i64::MIN), i128::from(i64::MAX));
        assert!(decimal_expression("decimal.add", &[0, 0, 0], &[full, full], "a", "b").is_some());
        assert!(decimal_expression("decimal.sub", &[0, 0, 0], &[full, full], "a", "b").is_some());
        assert!(decimal_expression("decimal.negate", &[0, 0], &[full], "a", "").is_some());
        assert!(decimal_expression("decimal.compare", &[0, 0], &[full, full], "a", "b").is_some());
        assert!(decimal_expression("decimal.add", &[2, 2, 2], &[full, full], "a", "b").is_none());
        assert!(decimal_expression("decimal.add", &[0, 0], &[full, full], "a", "b").is_none());
        assert!(decimal_expression("decimal.add", &[0, 2, 0], &[full, full], "a", "b").is_none());
        assert!(decimal_expression(
            "decimal.add",
            &[0, 0, 0],
            &[(i128::from(i64::MIN) - 1, i128::from(i64::MAX)), full],
            "a",
            "b"
        )
        .is_none());
        assert!(decimal_expression("decimal.negate", &[0, 0], &[full, full], "a", "b").is_none());
        assert!(decimal_expression("decimal.unknown", &[0], &[full], "a", "").is_none());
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
        assert!(expression("integer.mul", &[wide, (-1, 1)], "x", "y").is_none());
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
}
