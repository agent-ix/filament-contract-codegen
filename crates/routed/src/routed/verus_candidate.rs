// SPDX-License-Identifier: AGPL-3.0-or-later
//! Feasibility-gated Verus artifact generation without an installed tool launch.

use filament_codegen_verus_gen::{
    render_unvalidated_verus_at_entry, UnvalidatedVerusArtifact, VerusEntryWitness,
    VerusGenerationError, VerusGenerationRequest,
};
use filament_exact::{StopRecord, ValueLimits};

use super::feasibility::{
    run_after_feasibility, Feasibility, FeasibilityFailure, FeasibilityRequest, ProofBudget,
};

/// Failure before an artifact can be retained by the guarded route.
#[derive(Debug)]
pub enum VerusCandidateFailure<'budget, Evidence> {
    /// Original premise validation refused, stopped or proved infeasible.
    Feasibility(FeasibilityFailure<'budget, Evidence>),
    /// The selected source or its checked representation could not be rendered.
    Generation(VerusGenerationError),
}

/// Candidate rendered only after the guarded route's native premise validation.
#[derive(Debug)]
pub struct VerusCandidateArtifact(UnvalidatedVerusArtifact);

impl VerusCandidateArtifact {
    /// Inspect the retained rendering and its source association.
    pub fn rendered(&self) -> &UnvalidatedVerusArtifact {
        &self.0
    }
}

/// Render only after native validation of the entry against the original request's ordered
/// premise. Validation receives the same checked package, selected precondition, receiver and
/// argument bindings supplied to the renderer. This staged entry does not launch Verus.
///
/// # Errors
/// Returns a feasibility failure or a source and representation refusal. A bounded generation
/// stop takes precedence over the result and is retained on the proof budget.
pub fn generate_verus_after_feasibility<'budget, 'source, Evidence>(
    original: VerusGenerationRequest<'source>,
    budget: &'budget ProofBudget,
    value_limits: ValueLimits,
    probe: impl FnOnce(
        &FeasibilityRequest<'_, 'budget, VerusGenerationRequest<'source>>,
    ) -> Result<Feasibility<VerusEntryWitness, Evidence>, StopRecord>,
    validate_witness: impl FnOnce(
        &FeasibilityRequest<'_, 'budget, VerusGenerationRequest<'source>>,
        &VerusEntryWitness,
    ) -> Result<bool, StopRecord>,
    validate_unsat: impl FnOnce(
        &FeasibilityRequest<'_, 'budget, VerusGenerationRequest<'source>>,
        &Evidence,
    ) -> Result<bool, StopRecord>,
) -> Result<VerusCandidateArtifact, VerusCandidateFailure<'budget, Evidence>> {
    let request = FeasibilityRequest {
        premise: &original,
        budget,
    };
    run_after_feasibility(
        &request,
        probe,
        validate_witness,
        validate_unsat,
        |checked, witness| {
            let result = render_unvalidated_verus_at_entry(
                *checked.premise,
                witness,
                &budget.scoped_bounds(value_limits),
                budget.memory(),
            );
            match result {
                Err(VerusGenerationError::Stopped(stop)) => {
                    match StopRecord::from_kernel(stop.clone(), "storage.workspace_bytes") {
                        Ok(record) => Err(record),
                        Err(_) => Ok(Err(VerusGenerationError::Stopped(stop))),
                    }
                }
                other => Ok(other),
            }
        },
    )
    .map_err(VerusCandidateFailure::Feasibility)?
    .map(VerusCandidateArtifact)
    .map_err(VerusCandidateFailure::Generation)
}

#[cfg(test)]
mod tests;
