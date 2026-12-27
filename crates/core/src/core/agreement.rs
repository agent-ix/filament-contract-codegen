// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admission of machine operations. The qualification harness shares the renderer
//! and the declared rows, including candidates that cannot yet lower a user proof.

use super::machine as renderer;

use ix_trace_rs::implements;

type Interval = (i128, i128);
mod proof_table;
pub use proof_table::{
    AgreementRow, Domain, ExactFunction, ProofEvidence, COMPOSITE_EQUALITY_STEP,
    COMPOSITE_EQUALITY_STEP_CONTROL, PROOFS,
};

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

/// The encoding selected for one checked operation and its propagated operands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Encoding<'a> {
    /// Use the public Exact operation with its checked rules.
    Exact,
    /// The entire checked operand domain is within this equivalence proof.
    #[non_exhaustive]
    Qualified(&'a AgreementRow),
}

/// Select an available equivalence proof over the complete positional domain.
#[implements("FR-038-AC-4")]
pub fn encoding(op: &str, operands: &[(i128, i128)]) -> Encoding<'static> {
    let op = op.strip_prefix("filament.op.").unwrap_or(op);
    let row = PROOFS.iter().find(|row| row.operation() == op);
    match row {
        Some(row) if row.domain().admits(operands) && row.evidence().admits(operands) => {
            Encoding::Qualified(row)
        }
        _ => Encoding::Exact,
    }
}

/// Render the shared native expression when a proof covers the selected domain.
#[implements("FR-038-AC-4")]
pub fn expression(op: &str, operands: &[(i128, i128)], a: &str, b: &str) -> Option<String> {
    let Encoding::Qualified(row) = encoding(op, operands) else {
        return None;
    };
    row.render(a, b)
}

/// Render the inclusive membership expression used by checked narrowing.
#[implements("FR-015-AC-182")]
pub fn inclusive_membership(value: &str, minimum: &str, maximum: &str) -> String {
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
    fn every_plain_rendering_has_one_declared_domain() {
        let mut keys = Keys::default();
        keys.visit_file(&syn::parse_file(include_str!("machine.rs")).unwrap());
        assert!(!keys.0.is_empty());
        let mut selectors = BTreeSet::new();
        for row in PROOFS {
            assert!(
                keys.0.remove(row.operation()),
                "duplicate or unused row {row:?}"
            );
            assert!(selectors.insert(row.selector()), "reused selector {row:?}");
            assert!(selectors.insert(row.control()), "reused control {row:?}");
        }
        assert!(keys.0.is_empty(), "unproved renderings: {:?}", keys.0);
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn missing_rows_and_partial_intervals_decline_plain_lowering() {
        let d = (i128::MIN, i128::MAX);
        let zero = (0, 0);
        let one = (1, 1);
        assert!(expression("integer.add", &[one, zero], "x", "y").is_some());
        assert!(expression("integer.add", &[d, zero], "x", "y").is_none());
        assert!(expression("integer.add", &[d, one], "x", "y").is_none());
        assert!(expression("integer.sub", &[d, one], "x", "y").is_none());
        assert!(expression("integer.negate", &[d], "x", "").is_none());
        let wide = (i128::from(i64::MIN), i128::from(i64::MAX));
        assert!(expression("integer.mul", &[wide, one], "x", "y").is_none());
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
        assert!(expression("numeric.convert", &[d], "x", "").is_none());
        assert!(expression("numeric.narrow", &[d, (0, 0)], "x", "").is_none());
        assert!(expression("numeric.narrow", &[(1, 0), (0, 0)], "x", "").is_none());
        assert!(expression("numeric.unknown", &[d], "x", "").is_none());
    }

    #[test]
    #[trace("FR-038-AC-4")]
    fn multiplication_requires_every_corner_to_fit_the_proved_signed_domain() {
        let min = i128::from(i64::MIN);
        let max = i128::from(i64::MAX);
        let admitted = |left, right| Domain::I64Product.admits(&[left, right]);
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
