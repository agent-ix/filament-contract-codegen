---
id: TC-037
title: "Verify the backend adapter trait and its closed-enum dispatch"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-026
    type: verifies
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: verifies
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: verifies
  - target: ix://agent-ix/filament-contract-codegen/FR-059
    type: verifies
---
# TC-037: Verify the backend adapter trait and its closed-enum dispatch

## Description

Verify that the Kani backend is one implementation of the adapter trait and that the adapter owns its
execution evidence type.
Verify that the linked Verus adapter routes an admitted item, generates on
its actual Rust method, and retains the outcome of the associated Verus run.

## Test Procedure

1. Call a function generic over the adapter trait with the Kani adapter, and reach its generation arm, execution, transcript parser and witness renderer through it.
2. Read the Kani adapter's associated execution evidence type.
3. Select `VersionAdvances` from the FSpec
   [ConfigVersion conformance case](ix://agent-ix/filament-specification/TC-267)
   with the full checked relation and a selected Verus executable. Use a
   library crate with the case's `store::Version::attempt_update` method
   returning `false` without changing `number`. Include a function with the
   same unqualified name in another module. Negotiate and generate twice
   with explicit selection of `verus`. Compare with the same item and
   options without a named backend, observing the unchanged candidate set.
   Assert byte equality, the exact routed identity, annotation placement, the
   full entry and exit interval checks and the observation ordering from
   [FR-059](../functional/FR-059-linked-verus-operation-contract.md). Compare
   the output for an independently supported Kani item with and without the
   Verus selection in the same route.
4. In separate controls, remove the operation binding, remove the field map,
   remove the concrete field, change its Rust type, give the wider model
   interval that does not fit that type, select an absent or ambiguous library
   target, substitute only binding membership for the full projection, and
   swap the occurrence. Select an authored loop invariant in a sibling item.
   Assert distinct typed item accounting, unchanged supported sibling output,
   and zero Verus runs on refused items.
5. Use installed Verus to check the `false`-returning body from step 3 and,
   separately, a copy whose only body change is to return `true`. Check the
   interval boundary with a body that increments from `1000` to `1001` and
   returns `true`, and verify the generated premise allows entry `1000`.
   Compare evidence with the exact invoked function, artifact, tool version,
   toolchain, options and output. Confirm FSL's certified-proof guard
   rejects the positive proof as evidence of certification.
6. Run separate evidence controls for a changed generated artifact, a swapped
   routed claim, zero verified functions with status zero, output that leaves
   the selected function ambiguous, solver or compiler failure, absent Verus,
   a timeout, cancellation and output beyond the capture limit. Assert typed
   causes and invocation isolation. Those controls cannot qualify the live
   success from step 5.

## Expected Results

1. Each part is reached through the trait (FR-026-AC-1).
2. It is `KaniExecutionEvidence` (FR-026-AC-4).
3. The closed-kind arm retains the routed index and claim occurrence. Only
   `store::Version::attempt_update` carries the postcondition and its exact
   representation obligations (FR-019-AC-56, FR-022-AC-40, FR-059-AC-1,
   FR-059-AC-3).
4. Each refusal and the excluded loop-invariant selection affect only their
   own item and no refused item starts verification (FR-019-AC-56,
   FR-022-AC-40, FR-059-AC-2, FR-059-AC-4).
5. A verified selected function supplies evidence for the `verus` basis with
   `uncertified`. The mutants fail the selected obligation with no replayed
   counterexample and settle inconclusive. The run does not supply test credit
   for the open FR-350-AC-4 (FR-059-AC-3, FR-059-AC-5).
6. Changed, ambiguous, failed, absent, and stopped runs yield no positive
   proof evidence (FR-059-AC-6).

## Status

Planned (IR-1316; IR-629). No adapter trait exists at this revision. Direct Kani APIs and empty
Process generation do not prove the generic four-part adapter or associated evidence type.
The Verus controls and installed run are planned under FR-059.
