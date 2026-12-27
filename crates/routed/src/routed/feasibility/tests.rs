use std::{cell::Cell, time::Duration};

use super::*;

#[test]
fn only_a_native_validated_witness_launches_the_proof() {
    use Feasibility::{Sat, Unknown, Unsat};
    use FeasibilityFailure::{CoverUnsatisfied, Inconclusive};
    use FeasibilityInconclusive::{InvalidUnsatEvidence, InvalidWitness};

    let ordered_premise = ["domain", "invariant", "precondition"];
    let cancel = Cancel::new();
    let request = FeasibilityRequest {
        premise: &ordered_premise[..],
        deadline: Instant::now() + Duration::from_secs(300),
        memory_bytes: NonZeroU64::new(16_000_000_000).unwrap(),
        cancel: &cancel,
    };
    for (response, expected) in [
        (Sat(true), Ok(1)),
        (Sat(false), Err(Inconclusive(InvalidWitness))),
        (Unsat(true), Err(CoverUnsatisfied(true))),
        (Unsat(false), Err(Inconclusive(InvalidUnsatEvidence))),
        (
            Unknown { witness: None },
            Err(Inconclusive(FeasibilityInconclusive::Unknown)),
        ),
        (
            Unknown {
                witness: Some(true),
            },
            Ok(1),
        ),
        (
            Unknown {
                witness: Some(false),
            },
            Err(Inconclusive(InvalidWitness)),
        ),
    ] {
        let expected_launches = usize::from(expected.is_ok());
        let launches = Cell::new(0);
        let check_request = |seen: &FeasibilityRequest<'_, [&str]>| {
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
                Ok(*witness)
            },
            |seen, evidence| {
                check_request(seen);
                Ok(*evidence)
            },
            |seen| {
                check_request(seen);
                launches.set(launches.get() + 1);
                launches.get()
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
    }
}

#[test]
fn original_stop_wins_before_probe_launch_and_publication() {
    for stage in 0..5 {
        let cancel = Cancel::new();
        let mut deadline = Instant::now() + Duration::from_secs(300);
        let expected = match stage {
            0 => {
                cancel.cancel(CancelCause::Requested);
                CancelCause::Requested
            }
            1 => {
                deadline = Instant::now();
                CancelCause::Deadline
            }
            _ => CancelCause::Requested,
        };
        let request = FeasibilityRequest {
            premise: &(),
            deadline,
            memory_bytes: NonZeroU64::MIN,
            cancel: &cancel,
        };
        let probes = Cell::new(0);
        let validations = Cell::new(0);
        let launches = Cell::new(0);
        let result = run_after_feasibility(
            &request,
            |seen| {
                probes.set(probes.get() + 1);
                if stage == 2 {
                    seen.cancel.cancel(CancelCause::Requested);
                }
                Ok(Feasibility::<_, ()>::Sat(()))
            },
            |seen, _| {
                validations.set(validations.get() + 1);
                if stage == 3 {
                    seen.cancel.cancel(CancelCause::Requested);
                }
                Ok(true)
            },
            |_, _| panic!("SAT should not validate an UNSAT certificate"),
            |seen| {
                launches.set(launches.get() + 1);
                seen.cancel.cancel(CancelCause::Requested);
            },
        );
        assert!(
            matches!(
                result,
                Err(FeasibilityFailure::Stopped(Stop::Cancelled { cause })) if cause == expected
            ),
            "stage {stage}: {result:?}"
        );
        assert_eq!(probes.get(), usize::from(stage >= 2));
        assert_eq!(validations.get(), usize::from(stage >= 3));
        assert_eq!(launches.get(), usize::from(stage == 4));
    }
}
