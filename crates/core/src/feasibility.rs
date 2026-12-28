//! Shared pre-launch feasibility for installed proof routes.

use filament_exact::StopRecord;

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

#[derive(Debug, Eq, PartialEq)]
pub enum FeasibilityInconclusive {
    InvalidWitness,
    InvalidUnsatEvidence,
    Unknown,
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
