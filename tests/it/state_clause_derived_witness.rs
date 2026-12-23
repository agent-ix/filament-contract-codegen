//! FR-024-AC-76 and FR-024-AC-77 (QSL-2612): the separating witness record the state-clause replay
//! carries is the one FSL derives (FR-269), and equals the one FSL's replay holds on the result.

use filament_contract_codegen::StateClauseReplay;
use fsl_replay::{replay_state_clause, ReplayResult};
use ix_trace_rs::trace;

use crate::kani_obligations_state_frame::{emitted_fixture, native_twin::Twin};

/// Replays the twin's `BalanceNeverDrops` clause from `pre` to `post`, returning the record the
/// envelope carried to FSL's replay and the one the result holds.
fn replayed(pre: (i64, i64), post: (i64, i64)) -> bool {
    let twin = Twin::new();
    let fixture = emitted_fixture(&twin, "BalanceNeverDrops");
    let replay = StateClauseReplay::new(twin.state_clause_inputs(
        &fixture.package,
        &fixture.clause,
        "BalanceNeverDrops",
        pre,
        post,
    ))
    .expect("the replay is built");
    let mut witness_matches = None;
    replay
        .replay_through(
            |wire, packages, envelope, limits, bounds, storage, cancel| {
                let result =
                    replay_state_clause(wire, packages, envelope, limits, bounds, storage, cancel);
                let payload = envelope.family_payload();
                let expected = &payload.witness;
                let actual = match &result {
                    Ok(result) => match result.result() {
                        ReplayResult::Witness(arm) => arm.record(),
                        _ => None,
                    },
                    Err(_) => None,
                };
                assert_eq!(expected.is_some(), actual.is_some());
                if let (Some(expected), Some(actual)) = (expected.as_ref(), actual.as_ref()) {
                    assert_eq!(expected.quantifier, actual.quantifier);
                    assert_eq!(expected.deciding_comparison, actual.deciding_comparison);
                    assert_eq!(expected.decision_path, actual.decision_path);
                    assert_eq!(expected.index, actual.index);
                    assert_eq!(expected.trace_position, actual.trace_position);
                    assert_eq!(
                        expected.value_path.observation,
                        actual.value_path.observation
                    );
                    assert_eq!(expected.value_path.subject, actual.value_path.subject);
                    assert_eq!(
                        format!("{:?}", expected.value_path.steps),
                        format!("{:?}", actual.value_path.steps),
                    );
                }
                witness_matches = Some(expected.is_some());
                result
            },
        )
        .expect("the replay settles");
    assert!(witness_matches.is_some(), "the replay seam was called");
    witness_matches.unwrap()
}

/// A debiting run falsifies the clause: the record the counterexample carries is present and is
/// the record FSL's replay holds on the result.
#[trace("TC-035", "FR-024-AC-76")]
#[test]
fn tc_035_the_carried_witness_record_is_the_record_the_replay_result_holds() {
    assert!(replayed((5, 0), (4, 0)));
}

/// A crediting run satisfies the clause, so FSL derives no record (`NotRefuted`): none is carried
/// and none is held, and the replay settles the disagreement of verdicts itself.
#[trace("TC-035", "FR-024-AC-77")]
#[test]
fn tc_035_a_clause_that_holds_carries_no_witness_record() {
    assert!(!replayed((5, 0), (6, 0)));
}
