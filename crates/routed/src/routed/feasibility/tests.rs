use std::{cell::Cell, time::Instant};

use filament_exact::{Cancel, CancelCause, StopCause};
use filament_proof_budget::proof::ProofCeilings;
use ix_trace_rs::trace;

use super::*;

#[derive(Debug)]
struct Witness(i64);

#[derive(Debug, Eq, PartialEq)]
struct UnsatEvidence(bool);

#[test]
fn only_a_native_validated_witness_launches_the_proof() {
    use Feasibility::{Sat, Unknown, Unsat};
    use FeasibilityDisposition::{CoverUnsatisfied, Inconclusive};
    use FeasibilityInconclusive::{InvalidUnsatEvidence, InvalidWitness};

    let ordered_premise = ["domain", "invariant", "precondition"];
    let cancel = Cancel::new();
    let budget = ProofBudget::new(
        Instant::now(),
        ProofCeilings::default(),
        None,
        None,
        &cancel,
    );
    let request = FeasibilityRequest {
        premise: &ordered_premise[..],
        budget: &budget,
    };
    let cases: [(
        Feasibility<_, _>,
        Result<usize, FeasibilityFailure<'_, UnsatEvidence>>,
    ); 7] = [
        (Sat(Witness(3)), Ok(1)),
        (Sat(Witness(0)), Err(Inconclusive(InvalidWitness))),
        (
            Unsat(UnsatEvidence(true)),
            Err(CoverUnsatisfied(UnsatEvidence(true))),
        ),
        (
            Unsat(UnsatEvidence(false)),
            Err(Inconclusive(InvalidUnsatEvidence)),
        ),
        (
            Unknown { witness: None },
            Err(Inconclusive(FeasibilityInconclusive::Unknown)),
        ),
        (
            Unknown {
                witness: Some(Witness(3)),
            },
            Ok(1),
        ),
        (
            Unknown {
                witness: Some(Witness(0)),
            },
            Err(Inconclusive(InvalidWitness)),
        ),
    ];
    for (response, expected) in cases {
        let expected_launches = usize::from(expected.is_ok());
        let expected_witness_validations =
            usize::from(matches!(response, Sat(_) | Unknown { witness: Some(_) }));
        let expected_unsat_validations = usize::from(matches!(response, Unsat(_)));
        let launches = Cell::new(0);
        let witness_validations = Cell::new(0);
        let unsat_validations = Cell::new(0);
        let check_request = |seen: &FeasibilityRequest<'_, '_, [&str]>| {
            assert!(std::ptr::eq(seen, &request));
        };
        let result = run_after_feasibility(
            &request,
            |seen| {
                check_request(seen);
                Ok(response)
            },
            |seen, witness| {
                check_request(seen);
                witness_validations.set(witness_validations.get() + 1);
                Ok(witness.0 == 3)
            },
            |seen, evidence| {
                check_request(seen);
                unsat_validations.set(unsat_validations.get() + 1);
                Ok(evidence.0)
            },
            |seen, accepted| {
                check_request(seen);
                assert_eq!(accepted.0, 3);
                launches.set(launches.get() + 1);
                Ok(launches.get())
            },
        );
        match (result, expected) {
            (Ok(actual), Ok(count)) => assert_eq!(actual, count),
            (Err(Inconclusive(actual)), Err(Inconclusive(cause))) => assert_eq!(actual, cause),
            (Err(CoverUnsatisfied(actual)), Err(CoverUnsatisfied(evidence))) => {
                assert_eq!(actual, evidence);
            }
            other => panic!("unexpected feasibility result: {other:?}"),
        }
        assert_eq!(launches.get(), expected_launches);
        assert_eq!(witness_validations.get(), expected_witness_validations);
        assert_eq!(unsat_validations.get(), expected_unsat_validations);
    }
}

#[test]
#[trace("FSpec-FR-833-AC-28")]
fn feasibility_stop_borrows_the_budget_after_the_premise_is_gone() {
    let budget = ProofBudget::new(
        Instant::now(),
        ProofCeilings::default(),
        None,
        None,
        &Cancel::new(),
    );
    let result = {
        let local_premise = [String::from("ordered precondition")];
        let request = FeasibilityRequest {
            premise: &local_premise,
            budget: &budget,
        };
        run_after_feasibility(
            &request,
            |seen| {
                assert!(std::ptr::eq(seen.premise, &local_premise));
                Ok(Feasibility::<_, ()>::Sat(()))
            },
            |seen, ()| {
                assert!(std::ptr::eq(seen.premise, &local_premise));
                Err(StopRecord::search_limit("native.max_work", 20, 21))
            },
            |_, _| panic!("SAT has no UNSAT evidence"),
            |_, ()| -> Result<(), StopRecord> { panic!("a stopped validator cannot launch") },
        )
    };
    let Err(FeasibilityFailure::Stopped(stop)) = result else {
        panic!("expected original stop");
    };
    assert!(std::ptr::eq(stop, budget.stopped().unwrap()));
}

#[test]
#[trace("FSpec-FR-833-AC-28")]
fn original_stop_wins_before_probe_launch_and_publication() {
    for stage in 0..5 {
        let cancel = Cancel::new();
        let deadline = (stage == 1).then(Instant::now);
        let expected = match stage {
            0 => {
                cancel.cancel(CancelCause::Requested);
                StopCause::Cancelled
            }
            1 => StopCause::Deadline,
            _ => StopCause::Cancelled,
        };
        let budget = ProofBudget::new(
            Instant::now(),
            ProofCeilings::default(),
            deadline,
            None,
            &cancel,
        );
        let request = FeasibilityRequest {
            premise: &(),
            budget: &budget,
        };
        let probes = Cell::new(0);
        let validations = Cell::new(0);
        let launches = Cell::new(0);
        let result = run_after_feasibility(
            &request,
            |seen| {
                probes.set(probes.get() + 1);
                if stage == 2 {
                    seen.budget.cancel().cancel(CancelCause::Requested);
                    return Err(StopRecord::search_limit("solver.max_work", 12, 13));
                }
                Ok(Feasibility::<_, ()>::Sat(()))
            },
            |seen, _| {
                validations.set(validations.get() + 1);
                if stage == 3 {
                    seen.budget.cancel().cancel(CancelCause::Requested);
                }
                Ok(true)
            },
            |_, _| panic!("SAT should not validate an UNSAT certificate"),
            |seen, ()| {
                launches.set(launches.get() + 1);
                seen.budget.cancel().cancel(CancelCause::Requested);
                Ok(())
            },
        );
        assert!(
            matches!(
                result,
                Err(FeasibilityFailure::Stopped(record)) if record.cause == expected
            ),
            "stage {stage}: {result:?}"
        );
        assert_eq!(probes.get(), usize::from(stage >= 2));
        assert_eq!(validations.get(), usize::from(stage >= 3));
        assert_eq!(launches.get(), usize::from(stage == 4));
    }
}

#[test]
#[trace("FSpec-FR-833-AC-28")]
fn callback_failures_latch_the_first_stop_on_the_shared_budget() {
    for callback_latches_first in [false, true] {
        let cancel = Cancel::new();
        let budget = ProofBudget::new(
            Instant::now(),
            ProofCeilings::default(),
            None,
            None,
            &cancel,
        );
        let request = FeasibilityRequest {
            premise: &(),
            budget: &budget,
        };
        let first = StopRecord::search_limit("solver.max_work", 12, 13);
        let later = StopRecord::search_limit("native.max_work", 20, 21);
        let result = run_after_feasibility(
            &request,
            |_| Ok(Feasibility::<(), ()>::Sat(())),
            |seen, _| {
                if callback_latches_first {
                    seen.budget.stop(first.clone());
                    Err(later.clone())
                } else {
                    Err(first.clone())
                }
            },
            |_, _| panic!("SAT should not validate an UNSAT certificate"),
            |_, ()| -> Result<(), StopRecord> { panic!("a stopped proof cannot launch") },
        );
        let Err(FeasibilityFailure::Stopped(record)) = result else {
            panic!("the callback must stop the shared proof");
        };
        assert_eq!(record, &first);
        assert!(std::ptr::eq(record, budget.stop(later)));
        assert!(std::ptr::eq(record, budget.poll().unwrap_err()));
    }
}
