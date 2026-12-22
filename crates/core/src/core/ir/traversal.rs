// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Cancellation and storage admission for checked-package traversals.

use filament_contract_model::CheckedTraversalBudget;

/// Poll the caller's cancellation handle before a size-dependent step.
pub fn poll<B: CheckedTraversalBudget + ?Sized>(budget: &B) -> Result<(), B::Error> {
    budget.bounds().poll().map_err(Into::into)
}

/// Poll cancellation and admit `bytes` against the caller's live storage owner. The lease is
/// released at once: the generator's own tables are admitted against the bound, not retained
/// in it.
pub fn admit_bytes<B: CheckedTraversalBudget + ?Sized>(
    budget: &B,
    bytes: u128,
) -> Result<(), B::Error> {
    budget.bounds().poll()?;
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    let _lease = budget.storage().reserve(bytes)?;
    Ok(())
}
