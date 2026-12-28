//! Shared pre-launch feasibility for installed proof routes (ADR-005 §9).

use filament_exact::StopRecord;
pub use filament_proof_budget::proof::ProofBudget;
use ix_trace_rs::implements;

/// The admitted ordered premise and the caller's effective proof limits.
/// Both validation and launch receive this same request.
pub struct FeasibilityRequest<'premise, 'budget, Premise: ?Sized> {
    pub premise: &'premise Premise,
    pub budget: &'budget ProofBudget,
}

/// A probe response awaiting validation against the original premise.
pub enum Feasibility<Witness, Evidence> {
    Sat(Witness),
    Unsat(Evidence),
    Unknown { witness: Option<Witness> },
}

#[derive(Debug)]
pub enum FeasibilityDisposition<ReachedStop, Evidence> {
    /// Validated evidence that the admitted premise has no satisfying input.
    CoverUnsatisfied(Evidence),
    /// The probe did not establish whether the premise is feasible.
    Inconclusive(FeasibilityInconclusive),
    /// The caller, probe, or validator reached an execution stop.
    Stopped(ReachedStop),
}

pub type FeasibilityFailure<'budget, Evidence> =
    FeasibilityDisposition<&'budget StopRecord, Evidence>;

#[derive(Debug, Eq, PartialEq)]
pub enum FeasibilityInconclusive {
    InvalidWitness,
    InvalidUnsatEvidence,
    Unknown,
}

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

/// One decision sequence for either an original supervisor or its confined
/// worker. The resource owner supplies its own first-stop operation.
#[doc(hidden)]
pub fn apply_feasibility<Request, Witness, Evidence, Output, ReachedStop>(
    request: &Request,
    poll: impl Fn() -> Result<(), ReachedStop>,
    latch: impl Fn(StopRecord) -> ReachedStop,
    probe: impl FnOnce(&Request) -> Result<Feasibility<Witness, Evidence>, StopRecord>,
    validate_witness: impl FnOnce(&Request, &Witness) -> Result<bool, StopRecord>,
    validate_unsat: impl FnOnce(&Request, &Evidence) -> Result<bool, StopRecord>,
    launch: impl FnOnce(&Request, Witness) -> Result<Output, StopRecord>,
) -> Result<Output, FeasibilityDisposition<ReachedStop, Evidence>> {
    use FeasibilityDisposition::{CoverUnsatisfied, Inconclusive, Stopped};
    let poll = || poll().map_err(Stopped);
    let latch = |record| Stopped(latch(record));
    poll()?;
    let response = probe(request);
    poll()?;
    let witness = match response.map_err(latch)? {
        Feasibility::Sat(witness)
        | Feasibility::Unknown {
            witness: Some(witness),
        } => {
            let accepted = validate_witness(request, &witness);
            poll()?;
            if !accepted.map_err(latch)? {
                return Err(Inconclusive(FeasibilityInconclusive::InvalidWitness));
            }
            witness
        }
        Feasibility::Unsat(evidence) => {
            let accepted = validate_unsat(request, &evidence);
            poll()?;
            return if accepted.map_err(latch)? {
                Err(CoverUnsatisfied(evidence))
            } else {
                Err(Inconclusive(FeasibilityInconclusive::InvalidUnsatEvidence))
            };
        }
        Feasibility::Unknown { witness: None } => {
            return Err(Inconclusive(FeasibilityInconclusive::Unknown));
        }
    };
    let output = launch(request, witness);
    poll()?;
    output.map_err(latch)
}

#[cfg(test)]
mod tests;
