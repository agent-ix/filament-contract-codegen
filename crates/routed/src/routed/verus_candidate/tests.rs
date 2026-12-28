// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{fs, time::Instant};

use filament_codegen_verus_gen::{VerusEmissionKind, VerusPreconditionSelection};
use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass};
use filament_proof_budget::proof::ProofCeilings;
use filament_semantic_value::provenance::OccurrenceKey;
use fsl_package::export_bindings;
use ix_trace_rs::trace;

use super::*;
use crate::routed::feasibility::FeasibilityInconclusive;

#[allow(dead_code, reason = "shared with the legacy generator controls")]
#[path = "../../../../../tests/common/verus_withdrawal.rs"]
mod withdrawal;

const LIMITS: ValueLimits = ValueLimits {
    integer_bits: 4096,
    decimal_digits: 4096,
    scale_expansion: 4096,
    text_input_bytes: 1 << 20,
    text_scalars: 1 << 20,
    normalized_scalars: 1 << 20,
    unit_edges: 1 << 20,
    value_occurrences: 1 << 20,
};

fn request_owners() -> (Bounds, StorageBudget) {
    (
        Bounds::new(LIMITS, Cancel::new()),
        StorageBudget::new(StorageClass::Workspace, 1 << 24),
    )
}

#[test]
#[trace("FSpec-FR-833-AC-28", "FR-059-AC-8")]
fn guarded_verus_uses_the_native_comparison_and_retains_only_accepted_rendering() {
    let source = withdrawal::withdrawal_unit(
        "amount <= self.balance",
        "self.balance = pre(self.balance) - amount",
    )
    .replace(
        "amount to \"amount\" means Int[0, 100]",
        "amount to \"amount\" means Int[1, 100]",
    );
    let package = withdrawal::package_from_withdrawal_with_amount_lower(&source, 1);
    let occurrence = |name| {
        let clause = package.checked().state_clause(name).unwrap();
        OccurrenceKey::new(clause.identity().clone(), clause.claim().clone())
    };
    let (post, pre) = (occurrence("Debited"), occurrence("CanAfford"));
    let (bounds, storage) = request_owners();
    let mut exports = export_bindings(&package, &[post.clone(), pre.clone()], &bounds, &storage)
        .unwrap()
        .into_iter();
    let post_bindings = exports.next().unwrap().unwrap();
    let pre_bindings = exports.next().unwrap().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib.rs");
    fs::write(
        &root,
        withdrawal::withdrawal_implementation(
            "let balance = &mut self.balance; *balance -= amount;",
        ),
    )
    .unwrap();
    let original = VerusGenerationRequest {
        package: &package,
        occurrence: &post,
        emission: VerusEmissionKind::Postcondition {
            bindings: &post_bindings,
        },
        requires: Some(VerusPreconditionSelection {
            occurrence: &pre,
            bindings: &pre_bindings,
        }),
        library_root: &root,
    };
    let budget = ProofBudget::new(
        Instant::now(),
        ProofCeilings::default(),
        None,
        None,
        &Cancel::new(),
    );
    let check = |seen: &FeasibilityRequest<'_, '_, VerusGenerationRequest<'_>>,
                 witness: &VerusEntryWitness| {
        assert!(std::ptr::eq(seen.premise.package, &package));
        let accepted_precondition = seen.premise.requires.unwrap();
        assert_eq!(accepted_precondition.occurrence, &pre);
        Ok(withdrawal::native_withdrawal_precondition(
            seen.premise.package,
            accepted_precondition.occurrence,
            *witness,
            &seen.budget.scoped_bounds(LIMITS),
            seen.budget.memory(),
        ))
    };
    let generate = |response| {
        generate_verus_after_feasibility(
            original,
            &budget,
            LIMITS,
            |_| Ok(response),
            check,
            |_, _: &()| Ok(false),
        )
    };
    let initial_live = budget.memory().live();
    let witness = VerusEntryWitness {
        receiver: 19,
        parameter: Some(3),
    };
    let artifact = generate(Feasibility::Sat(witness)).unwrap();
    let rendered = artifact.rendered();
    assert_eq!(rendered.inhabitant().model_value, 19);
    assert_eq!(rendered.parameter_witness(), Some(3));
    assert!(rendered.rust().contents.contains("(amount as ::vstd::prelude::int) <= (::vstd::prelude::old(self).balance as ::vstd::prelude::int)"));
    let retained_bytes = rendered.rust().contents.len() + rendered.rust().path.len();
    assert!(budget.memory().live() >= initial_live + retained_bytes as u64);
    drop(artifact);
    assert_eq!(budget.memory().live(), initial_live);

    fs::remove_file(&root).unwrap();
    for (response, expected) in [
        (
            Feasibility::Sat(VerusEntryWitness {
                receiver: 2,
                parameter: Some(3),
            }),
            FeasibilityInconclusive::InvalidWitness,
        ),
        (
            Feasibility::Unknown { witness: None },
            FeasibilityInconclusive::Unknown,
        ),
        (
            Feasibility::Unsat(()),
            FeasibilityInconclusive::InvalidUnsatEvidence,
        ),
    ] {
        assert!(
            matches!(generate(response), Err(VerusCandidateFailure::Feasibility(FeasibilityFailure::Inconclusive(actual))) if actual == expected)
        );
        assert_eq!(budget.memory().live(), initial_live);
    }
}
