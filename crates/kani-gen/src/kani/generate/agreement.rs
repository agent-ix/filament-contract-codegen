// SPDX-License-Identifier: AGPL-3.0-or-later
//! Admission of plain operations. The proof crate includes the private renderer directly,
//! so an unproved candidate can be checked without making it available to user proofs.

#[path = "machine.rs"]
mod renderer;

use ix_trace_rs::implements;

type Interval = (i128, i128);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Domain {
    Bool,
    I128,
    Add,
    Sub,
    Negate,
    I64Product,
    I64Pair,
}

impl Domain {
    fn admits(self, operands: &[Interval]) -> bool {
        if operands.iter().any(|(lo, hi)| lo > hi) {
            return false;
        }
        match (self, operands) {
            (Self::Bool, []) => true,
            (Self::I128, [_, _]) => true,
            (Self::Negate, [(lo, _)]) => *lo != i128::MIN,
            (Self::Add, [(al, ah), (bl, bh)]) => {
                al.checked_add(*bl).is_some() && ah.checked_add(*bh).is_some()
            }
            (Self::Sub, [(al, ah), (bl, bh)]) => {
                al.checked_sub(*bh).is_some() && ah.checked_sub(*bl).is_some()
            }
            // Products attain their extrema at corners. Check operand width even for 0*x.
            (Self::I64Product, [(al, ah), (bl, bh)]) => {
                Self::I64Pair.admits(operands)
                    && [*al, *ah]
                        .iter()
                        .all(|a| [*bl, *bh].iter().all(|b| i64::try_from(a * b).is_ok()))
            }
            (Self::I64Pair, [_, _]) => operands
                .iter()
                .all(|&(l, h)| i64::try_from(l).is_ok() && i64::try_from(h).is_ok()),
            _ => false,
        }
    }
}

// Keys name the checked operation (including the division law); proof names are
// exact Kani selectors in proofs/agreement. Missing rows always decline lowering.
const PROOFS: &[(&str, Domain, &str)] = &[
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
    ("boolean.eq", Domain::Bool, "boolean_eq"),
    ("boolean.ne", Domain::Bool, "boolean_ne"),
    ("boolean.and", Domain::Bool, "boolean_and"),
    ("boolean.or", Domain::Bool, "boolean_or"),
    ("boolean.not", Domain::Bool, "boolean_not"),
    ("boolean.implies", Domain::Bool, "boolean_implies"),
];

const RECEIPTS: &str = include_str!("../../../../../proofs/agreement/verified.tsv");
const PROOF_MANIFEST: &str = include_str!("../../../../../proofs/agreement/Cargo.toml");

// Bind the recorded runs to their inputs, including the Exact revision. A
// stale renderer must fail closed even in a build that never ran the tests.
static CURRENT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    let Some(pin) = PROOF_MANIFEST
        .lines()
        .find(|s| s.starts_with("filament-exact = "))
    else {
        return false;
    };
    if !include_str!("../../../Cargo.toml")
        .lines()
        .any(|s| s == pin)
    {
        return false;
    }
    let source = concat!(
        include_str!("machine.rs"),
        include_str!("../../../../../proofs/agreement/Cargo.toml"),
        include_str!("../../../../../proofs/agreement/build.rs"),
        include_str!("../../../../../proofs/agreement/src/lib.rs"),
    );
    crate::core::canonical::content_digest(&serde_json::json!(source)).is_ok_and(|hash| {
        let digest: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        digest == include_str!("../../../../../proofs/agreement/inputs.sha256").trim()
    })
});

fn recorded(key: &str, domain: Domain, proof: &str) -> bool {
    let prefix = format!("{proof}\t{key}\t{domain:?}\t");
    RECEIPTS.lines().any(|line| line.starts_with(&prefix))
}

fn admitted(op: &str, operands: &[Interval]) -> bool {
    *CURRENT
        && PROOFS.iter().any(|&(key, domain, proof)| {
            key == op && domain.admits(operands) && recorded(key, domain, proof)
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
        assert!(
            *CURRENT,
            "renderer, proof or Exact pin changed; refresh agreement evidence"
        );
        for &(key, domain, proof) in PROOFS {
            assert!(keys.0.remove(key), "duplicate or unused row {key}");
            assert!(selectors.insert(proof), "reused selector {proof}");
            assert!(
                recorded(key, domain, proof),
                "missing Kani result for {proof}"
            );
        }
        assert!(keys.0.is_empty(), "unproved renderings: {:?}", keys.0);
        let exact = include_str!("../../../../../proofs/agreement/Cargo.toml")
            .lines()
            .find(|line| line.starts_with("filament-exact = "))
            .unwrap();
        assert!(
            include_str!("../../../Cargo.toml")
                .lines()
                .any(|line| line == exact),
            "Exact revision changed; rerun the agreement obligations"
        );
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
    }
}
