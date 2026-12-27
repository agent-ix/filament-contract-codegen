//! Shared pre-launch feasibility for installed proof routes (ADR-005 §9).

use std::{num::NonZeroU64, time::Instant};

use filament_exact::{Cancel, CancelCause, Stop};

/// The admitted ordered premise and the caller's effective proof limits.
/// Both validation and launch receive this same request.
pub struct FeasibilityRequest<'a, Premise: ?Sized> {
    pub premise: &'a Premise,
    pub deadline: Instant,
    pub memory_bytes: NonZeroU64,
    pub cancel: &'a Cancel,
}

/// A probe response awaiting validation against the original premise.
pub enum Feasibility<Witness, Evidence> {
    Sat(Witness),
    Unsat(Evidence),
    Unknown { witness: Option<Witness> },
}

#[derive(Debug)]
pub enum FeasibilityFailure<Evidence> {
    /// Validated evidence that the admitted premise has no satisfying input.
    CoverUnsatisfied(Evidence),
    /// The probe did not establish whether the premise is feasible.
    Inconclusive(FeasibilityInconclusive),
    /// The caller, probe, or validator reached an execution stop.
    Stopped(Stop),
}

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
pub fn run_after_feasibility<Premise: ?Sized, Witness, Evidence, Output>(
    request: &FeasibilityRequest<'_, Premise>,
    probe: impl FnOnce(&FeasibilityRequest<'_, Premise>) -> Result<Feasibility<Witness, Evidence>, Stop>,
    validate_witness: impl FnOnce(&FeasibilityRequest<'_, Premise>, &Witness) -> Result<bool, Stop>,
    validate_unsat: impl FnOnce(&FeasibilityRequest<'_, Premise>, &Evidence) -> Result<bool, Stop>,
    launch: impl FnOnce(&FeasibilityRequest<'_, Premise>) -> Output,
) -> Result<Output, FeasibilityFailure<Evidence>> {
    use FeasibilityFailure::{CoverUnsatisfied, Inconclusive, Stopped};

    let poll = || {
        if let Some(cause) = request.cancel.cause() {
            Err(Stopped(Stop::Cancelled { cause }))
        } else if Instant::now() >= request.deadline {
            Err(Stopped(Stop::Cancelled {
                cause: CancelCause::Deadline,
            }))
        } else {
            Ok(())
        }
    };
    poll()?;
    let response = probe(request);
    poll()?;
    match response.map_err(Stopped)? {
        Feasibility::Sat(witness)
        | Feasibility::Unknown {
            witness: Some(witness),
        } => {
            let accepted = validate_witness(request, &witness);
            poll()?;
            if !accepted.map_err(Stopped)? {
                return Err(Inconclusive(FeasibilityInconclusive::InvalidWitness));
            }
        }
        Feasibility::Unsat(evidence) => {
            let accepted = validate_unsat(request, &evidence);
            poll()?;
            return if accepted.map_err(Stopped)? {
                Err(CoverUnsatisfied(evidence))
            } else {
                Err(Inconclusive(FeasibilityInconclusive::InvalidUnsatEvidence))
            };
        }
        Feasibility::Unknown { witness: None } => {
            return Err(Inconclusive(FeasibilityInconclusive::Unknown));
        }
    }
    let output = launch(request);
    poll()?;
    Ok(output)
}

#[cfg(test)]
mod tests;
