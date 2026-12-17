---
id: TC-040
title: "Verify the total map from a Kani run outcome to FSL's terminal value"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-029
    type: verifies
---
# TC-040: Verify the total map from a Kani run outcome to FSL's terminal value

## Description

Verify that each pair of run outcome and replay settlement maps to the FSL terminal value FR-029's
ordinary source-predicate tables state, and that an ordinary falsified run is `Refuted` only
with a reproduced replay. Composite parity uses a distinct typed input and planned
[TC-048](../../replay/matrix/TC-048-composite-parity-replay-binding.md).

## Test Procedure

1. Map `verified` with three SUCCESS checks and with zero SUCCESS checks, and `falsified` with a
   reproduced replay. Inspect proof certification on the positive-count result and confirm the
   zero-count result has no proof fields.
2. Map `inconclusive` with the vacuous-proof reason, and `cover-unsatisfied`. Inspect each direct
   inconclusive value and its vacuity cause.
3. Map `inconclusive` with the timed-out, exhausted-unwind-bound and direct memory-exhausted reasons.
4. Map `inconclusive` with the no-verdict reason, and with the witness-disagreed reason once per cause (FR-029-AC-37, IR-1022).
5. Map `inconclusive` with the missing-cover-summary reason, and with the failure-without-counterexample
   reason once per cause: absent, `properties_failed`, `timeout`, `out_of_memory`, `exit_code`
   and `unknown`. Map `NoVerdict` and `MissingCoverSummary` with each
   cause. Build the single-run and batch stand-in evidence of FR-029-AC-32 and FR-029-AC-33
   (`proofs::check`, `c::check`, `d::check`) and pass that evidence. Map `falsified` with a reproduced
   replay beside each cause.
6. Map every ordinary source-predicate outcome and reason, and collect the values.
7. Map `falsified` with a replay disagreement of each `DisagreementCause` (`Verdicts`, `Witness`,
   `NoValue`).
8. Map `falsified` with a non-fault `ReplayRefusal`.
9. Map `falsified` with a fault in each position, built from FSL's `InternalFault`: the
   call-site fault's own reading (`ReplaySettlement::Fault`; FSL's replay result carries no fault); `ReplayRefusal::Fault` and
   `ReplayRefusal::Admission(AdmissionFailure::Fault)`, each bare and inside
   `SpineReplayError::Refused`, `FrameReplayError::Refused` and `StateClauseReplayError::Refused`;
   and `CallSiteRefusal::Fault` bare and inside `ReplayPackageError::CallSite`,
   `FrameReplayError::CallSite` and `StateClauseReplayError::CallSite`.
10. Map `falsified` with each CG-raised failure FR-029-AC-11 lists, including a replay reproduced
    in a category other than `violation`, and inspect every
    `ReplayRefused` value the run produced.
11. Map `falsified` under every replay settlement other than reproduced.
12. Map `falsified` with a non-fault `CallSiteRefusal` and with a `DependencyLockError::Input`,
    each bare and wrapped in `ReplayPackageError` and `FrameReplayError`.
13. Map `falsified` with the refusal FSL's `DependencyInput::new` returns for a lock whose only
    defect is one library identity selected twice.
14. Map ordinary source-predicate `falsified` with no `ReplaySettlement`, and map each other
    ordinary outcome and reason with that input.
15. Map `falsified` with each `StateClauseReplayError` variant and with a reproduced and an
    inconclusive `StateClauseReplayResult` (FR-024).
16. Delegate the planned composite strength projection and FSL FR-358 F-1 to F-7 terminal
    scenarios to [TC-048](../../replay/matrix/TC-048-composite-parity-replay-binding.md), which
    verifies FR-029 AC-17 and AC-19 to AC-28 through the IR-666 code consumer. Keep ordinary input
    pairing separate from the distinct verified/falsified composite settlement input. Include a CG
    precheck refusal and a mismatched report (neither has a terminal value), then a reachable
    binding-valid FSL `prepare` non-fault `Refused` report from the public facade: pass a valid
    wire request with a replay input-byte limit below its encoded size. Change one
    observation member to fail full `CompositeIdentity` binding. Inspect FSL's public
    `terminal_value` mapping and CG's pass-through for any actual fault report; do not construct
    a report or assert that an invariant fault can be induced by public input.
17. Map the `falsified` state-clause run of `deposit_debiting`, whose post-state value lies outside
    its field's declared range, with the exact unclamped post snapshot (FR-029-AC-18, IR-460).

## Expected Results

1. `Proved { basis: Checks { success_checks: 3 }, certification: Uncertified }`, direct
   `Inconclusive(KaniVacuousProof)` for zero checks, and `Refuted` (FR-029-AC-1, AC-2).
2. Both are direct `Inconclusive(KaniVacuousProof)` values with no proof fields (FR-029-AC-2),
   including a vacuous collection-precondition run whose evidence records
   cover or unrelated SUCCESS checks but no successful check at its bound totality line.
3. `Incomplete(TimedOut)`, `Incomplete(ResourceExhausted)` for unwind exhaustion, and
   `Incomplete(ResourceExhausted)` for direct `MemoryExhausted` (FR-029-AC-3).
4. `Failed` (FR-029-AC-4); the witness-disagreed reason is `Failed` whatever the cause (FR-029-AC-37).
5. Missing-cover-summary is `Failed` (FR-029-AC-5). The failure-without-counterexample reason is
   `Incomplete(ResourceExhausted)` for `out_of_memory` and `Incomplete(TimedOut)` for `timeout`, and
   `Failed` for the other causes and for none (FR-029-AC-32, FR-029-AC-33). The `out_of_memory` cause is a distinct cause-based memory mapping (FR-029-AC-34). `c::check` and `d::check` are both
   `Incomplete(TimedOut)`. `Refuted` appears only for the reproduced falsified run, whatever the cause, and `NoVerdict` and `MissingCoverSummary` are `Failed`
   whatever the cause (FR-029-AC-35).
6. No ordinary source-predicate value is `Tested` (FR-029-AC-6).
7. Each is `Inconclusive(ReplayParity)` carrying its `DisagreementCause` (FR-029-AC-8).
8. `Inconclusive(ReplayRefused)` carrying the refusal's catalog code (FR-029-AC-9).
9. Each is `Failed` (FR-029-AC-10).
10. Each CG-raised failure, including `ReplayPackageError::InvalidFunction`,
    `FrameReplayError::Name` and a replay reproduced in a category other than `violation`, is
    `Failed`, and every `ReplayRefused` value carries a code a FSL
    refusal value supplied (FR-029-AC-11).
11. No value is `Refuted` (FR-029-AC-12).
12. Each is `Inconclusive(ReplayRefused)` carrying `CallSiteRefusal::code()` or
    `DependencyInputRefusal::code()` of the refusal, and none is `Declined` (FR-029-AC-13).
13. `Inconclusive(ReplayRefused)` carrying `invalid_package` (FR-029-AC-14).
14. `TerminalPairError::MissingSettlement` and `TerminalPairError::UnexpectedSettlement`, with no
    value (FR-029-AC-15).
15. The reproduced result is `Refuted`, the inconclusive result is `Inconclusive(ReplayParity)`
    carrying its cause, `Refused` and `CallSite` read as their FSL refusals do, and `Name`,
    `Transcript`, `Envelope`, `Document`, `MissingField`, `UndeclaredField`, `DuplicateField`,
    `OutOfDomain` and
    `UnsupportedOperationShape` are `Failed`, none `Incomplete` and none
    `Inconclusive(ReplayRefused)`, and a non-fault `CallSiteRefusal` or
    `DependencyLockError::Input` wrapped in `StateClauseReplayError` is
    `Inconclusive(ReplayRefused)` with its code (FR-029-AC-16).
16. TC-048 owns the planned closed strength projection, disagreement across backend outcomes,
    F-2 native GeneratedFault before F-3 RefusedInput, distinct F-4 Admission/F-5 ExactEvaluation/
    F-6 RefinementCeiling stages, F-7 comparison, ordinary shadow-inconclusive rows, vacuous record
    category and completed parity Proved/Tested outcomes. TC-048 step 8 checks that the map has no
    proof-subject or proof-strength input and `TerminalPairError` has no bounded-shadow variant
    (FR-029-AC-21, covered by `tc_040_the_ordinary_map_has_no_shadow_input_or_variant`); the production routing of shadow outcomes (FR-029-AC-30) is planned. CG prechecks and
    wrong-claim reports yield no terminal value; binding-valid FSL `prepare` non-fault `Refused`
    yields Inconclusive(ReplayRefused) with FSL code. Inspection establishes that an actual bound
    `Fault` or `Admission(Fault)` report yields Failed, without fabricating one. Changing one
    observation member cannot bind as the same report (FR-029-AC-27/28).
17. The post snapshot holds the exact unclamped value and CG refuses nothing itself, and the run is
    `Refuted`, never `Inconclusive(ReplayRefused)` or `Failed` (FR-029-AC-18, IR-460).

## Status

Step 5 and FR-029-AC-32 to FR-029-AC-35 are covered by the literal cause matrix in
`tests/it/terminal_map.rs`, the bounded report controls in `tests/it/kani_terminal_private.rs`
(reusing the execution fixtures in `src/kani/run/execute.rs`), and
`cbmc_failure_terminal_value_reads_the_retained_cause` in `tests/it/kani_obligations.rs`.

Partly covered. Steps 1 to 15 are tests of `tests/it/terminal_map.rs` and the bounded report
controls above. Step 3 includes timed-out and exhausted-unwind-bound reasons (FR-029-AC-3).
Step 9 (FR-029-AC-10) is covered
by `tc_040_a_fault_in_any_replay_wrapper_is_failed`, which builds each fault wrapper from FSL's
constructible `InternalFault` (FSL bcca433) and asserts `Failed`. Step 15 (FR-029-AC-16, IR-460)
is covered: the reproduced and the inconclusive results are real `StateClauseReplayResult`s of the
FSL twin. The state-clause fault readings are step 9's (FR-029-AC-10). Step 16 remains planned
(IR-806 parity in TC-048). Step 17 is covered by the normal replay control and real-Kani
`deposit_debiting` test.
