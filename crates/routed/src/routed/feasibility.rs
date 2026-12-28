//! Shared pre-launch feasibility for installed proof routes (ADR-005 §9).

pub use filament_codegen_core::feasibility::{
    apply_feasibility, Feasibility, FeasibilityDisposition, FeasibilityInconclusive,
};
use filament_exact::StopRecord;
pub use filament_proof_budget::proof::ProofBudget;
use ix_trace_rs::implements;

/// The admitted ordered premise and the caller's effective proof limits.
/// Both validation and launch receive this same request.
pub struct FeasibilityRequest<'premise, 'budget, Premise: ?Sized> {
    pub premise: &'premise Premise,
    pub budget: &'budget ProofBudget,
}

pub type FeasibilityFailure<'budget, Evidence> =
    FeasibilityDisposition<&'budget StopRecord, Evidence>;

/// Validate the probe response before starting the installed tool. A witness
/// is usable only after native evaluation of the original ordered premise;
/// an UNSAT result needs independent evidence validation. The launch closure
/// owns execution under the same effective deadline, memory and cancellation.
///
/// # Errors
/// Returns validated unsatisfiability, an inconclusive probe, or the first
/// observed execution stop. Only successful validation reaches the launch.
#[implements("FSpec-FR-833-AC-28")]
pub fn run_after_feasibility<'premise, 'budget, Premise: ?Sized, Witness, Evidence, Output>(
    request: &FeasibilityRequest<'premise, 'budget, Premise>,
    probe: impl FnOnce(
        &FeasibilityRequest<'premise, 'budget, Premise>,
    ) -> Result<Feasibility<Witness, Evidence>, StopRecord>,
    validate_witness: impl FnOnce(
        &FeasibilityRequest<'premise, 'budget, Premise>,
        &Witness,
    ) -> Result<bool, StopRecord>,
    validate_unsat: impl FnOnce(
        &FeasibilityRequest<'premise, 'budget, Premise>,
        &Evidence,
    ) -> Result<bool, StopRecord>,
    launch: impl FnOnce(
        &FeasibilityRequest<'premise, 'budget, Premise>,
        Witness,
    ) -> Result<Output, StopRecord>,
) -> Result<Output, FeasibilityFailure<'budget, Evidence>> {
    let budget = request.budget;
    apply_feasibility(
        request,
        || budget.poll(),
        |stop| budget.stop(stop),
        probe,
        validate_witness,
        validate_unsat,
        launch,
    )
}

#[cfg(test)]
mod tests;
