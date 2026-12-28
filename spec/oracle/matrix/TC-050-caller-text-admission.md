---
id: TC-050
title: "Verify caller TextPayload admission and bounded Kani agreement"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-035
    type: verifies
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: verifies
---
# TC-050: Verify caller TextPayload admission and bounded Kani agreement

## Description

Verify the caller Text admission oracle, its constructor boundary, runtime
storage-denial agreement and finite real-Kani claim separately from checked-package
text comparison and the six refused text-operand conversion nodes.

## Test Procedure

1. For every `TextProfile`, generate the caller-ingress oracle with
   `Text[0,8]` and `Text[1,1]`. Construct runtime-provenance payloads through
   `TextPayload::from_utf8` for empty, `e`, U+0301, U+00E9, U+1F600, and
   `e` followed by U+0301. Run the generated oracle and a separate direct
   runtime `admit_text` call with equivalent caller bounds and independent
   storage budgets of equal capacity. Compare the result kind, retained
   sequence, source payload and provenance on completion (FR-035-AC-1,
   FR-035-AC-3). Validated `&str` input through the public typed constructor
   also exercises these oracle checks.
2. Present malformed UTF-8 to `TextPayload::from_utf8`; assert
   `InvalidUtf8`, no payload, no oracle call and untouched admission storage.
   Use a valid payload and an insufficient admission storage budget, including
   under a normalizing profile, and compare the generated and direct typed
   stops. Check that a length refusal leaves no retained result
   (FR-035-AC-2, FR-035-AC-3).
3. If Kani remains the proof of record, generate twelve real-Kani harnesses:
   every profile crossed with both
   `Text[0,8]` and `Text[1,1]`. Draw length `0..=2` and two alphabet indices
   `0..4` symbolically. Encode zero, one or two selected scalars from
   `{e, U+0301, U+00E9, U+1F600}` as UTF-8, construct the public
   `TextPayload`, and compare the generated oracle with a separate direct
   runtime call under equivalent bounds and storage. Check that each harness
   identity records its class, profile
   and bound, each has exactly one final cover, and run each through the
   FR-017 production executor against the installed Kani backend. Check
   `Verified` with the cover satisfied, evidence bound to the caller identity
   and selected harness path, and `None` for contract obligation kind
   (FR-035-AC-4, FR-017-AC-26).
4. If Kani remains the proof of record, mutate only the generated admission call
   or its declared type in a copy so
   an out-of-bound member of the symbolic class is accepted. Rerun real Kani;
   require `Falsified` with a concrete playback for that harness's agreement
   assertion. Restore the generated call and verify with the same harness and
   options (FR-035-AC-5, FR-017-AC-26).
5. Through the same production executor, run the caller harness with a cover
   the bounded class cannot satisfy, a source-mismatched crate, an absent
   launcher and a malformed backend report. Require `CoverUnsatisfied` with
   counts for the cover, the established typed refusal for each setup/report
   failure, and no verified caller claim. A report with no cover and a failed
   assertion without matching playback are inconclusive. In a compatible
   mixed batch, bind each outcome and playback to its own harness path and
   caller identity (FR-017-AC-26).
6. Request an unbounded or unsupported payload class. Check its typed
   disposition, absent harness and absence of `ir_confirmed` or checked node
   identity. Retain the TC-024 check that all six text-operand
   `numeric.convert` attempts are refused by Contract IR; none is a successful
   TC-050 vector (FR-035-AC-6).

## Expected Results

The generated caller-ingress oracle and direct runtime call agree on each
admitted payload, profile, bound and storage denial. Invalid UTF-8 stops at
payload construction before admission. The selected proof of record covers the
stated 21-sequence finite class for all twelve profile and bound pairs. Kani
verifies with satisfied covers and falsifies the changed call with concrete
playback. Under the resource fallback, Verus verifies the complete baseline
observations and rejects the changed observations. The restored call verifies
again through the selected route. Evidence retains the caller identity, and
unsupported proof requests produce no harness.

## Proof Boundary and Current Disposition

A `MemoryExhausted` or timed-out Kani result is inconclusive. If the healthy
baseline reaches the standard 16,000,000,000-byte or 300 s ceiling, use the
Verus fallback in FR-035. For each of the twelve profile and bound pairs,
run all 48 draw triples with the generated Rust caller comparison. Verify
the actual bytes for each triple, including the empty sequence and the
repeated encodings caused by unused indices. Require a complete set of
observed results with no missing or repeated draw coordinates. Use Verus
with `--no-cheating` to prove the agreement assertion for every permitted
triple from those results. Then run the actual changed and restored calls
over the restrictive NFC class and check that Verus rejects the mutation
and verifies the restored results. Count only executed observations.
The theorem establishes coverage only of the observed finite caller domain.
Exact owns the UTF-8 and normalization implementations exercised by the
runtime comparisons.

Non-normative observation: IR-796 records that the original NFC `Text[1,1]`
candidate from PR #381 reached CBMC and ended `MemoryExhausted` under the
published 1 GiB ceiling after 72.021 seconds, at a measured peak of
1,089,802,240 bytes and with zero successful checks. Its phase diagnostics
place the observed cost in symbolic UTF-8 validation and scalar-count
unwinding before SAT. This one run does not settle the other eleven harnesses
or prove that a sound design cannot complete within the ceiling.

The published Exact constructor now exposes bounded `TextPayload::from_utf8`.
The qualification scratch crate records the revision providing the byte API.

## Measured Proof-Bound Disposition (IR-796, historical)

IR-796 measured whether a different harness shape could satisfy FR-035-AC-4
and FR-035-AC-5 under the unchanged published bound of 1 GiB per obligation,
600 seconds, `--unwind 8` and Cadical. The toolchain and dependency revisions
of each run are recorded in the IR-796 ticket receipts, not in this test.
The observations and conclusions in this section apply to that measured
context; they do not establish impossibility for later dependencies or
toolchains. Three shapes were measured in a scratch copy of the generated
harness, each keeping the public `TextPayload::from_utf8` constructor, the
generated-versus-direct agreement assertions and the final cover:

- one concrete literal per harness, so the harness set rather than a selector
  ranges over the 21 members;
- a symbolic selector over a partition of three members per harness;
- one symbolic selector over a constant 21-row byte table feeding a single
  `from_utf8` call.

Every measured harness of every shape, including the empty payload under
`binary-utf8` `Text[1,1]`, exhausted the 1 GiB ceiling. Where Kani reported a
verdict, it was `MemoryExhausted` in CBMC before any verification condition
was solved. Two runs, the empty per-literal `unicode-scalars` `Text[0,8]`
harness and the first three-member NFC `Text[1,1]` partition, were killed by
the cap with no verdict line, and their phase was not retained. The widened-type
mutation controls, the per-literal `ee` NFC `Text[1,1]` control and the
original-shape control, each reported a failed verification with Kani's CBMC
out-of-memory message, and neither produced a falsified agreement assertion or
a concrete playback. The cost floor is one admission call on
one concrete payload, not the 21-way selection:

- A single admission of the literal `e` under `unicode-scalars` `Text[0,8]`,
  with no agreement comparison, exhausts 1 GiB. The IR-796 review reproduced
  this for both the Contract Runtime admission path and the
  `filament_exact::admit_text` kernel path measured in IR-796, and at a 4 GiB
  diagnostic ceiling the single admission still ended `MemoryExhausted`, after 481 seconds on
  the runtime path and 65 seconds on the kernel path.
- On the kernel path, symbolic execution is dominated by `BigUint::from(u128)`
  unwinding inside the exact `Meter::charge`, the same integer-encoding cost
  class as the planned, unrun filament-exact criterion FR-359-AC-9.
- Separately, the generated harness's `assert_eq!` on two `Meter` values
  compares the ten-counter array through CBMC's `memcmp` model, whose loop
  fails its unwinding assertion at `--unwind 8` even with no admission call.
  Comparing the two meters through their public accessors verifies. This is
  a defect of the generated harness, not of the kernel.

No harness shape that keeps the public constructor, the direct admission call
and full outcome and metering agreement fits the published ceiling with the
kernel and toolchain measured in IR-796. A narrower assertion or a stub of
admission or metering would weaken FR-035-AC-4 or FR-035-AC-5. A raised memory
ceiling, a
higher global unwind bound or a per-harness unwind override would change the
published bound rather than meet it. None of these is accepted as discharge.
FR-035-AC-4 and FR-035-AC-5 remain planned and unrun, and they have no proof
credit.

The IR-796 disposition assigned the exact `Meter::charge` integer cost to
IR-705 and the accessor-based comparison to IR-837. That assignment describes
the measured implementation. The W02 IR-837 amendment retires Meter totals
and log comparisons. The current test retains generated-versus-direct
admission, storage denial, the twelve symbolic profiles and bounds, and the
mutation control.

## W02 installed resource measurement

Titan request q7373/r46798 exercised the installed Kani 0.68.0 and CBMC 6.11.0
with Exact `30c0bb54640dcb4a8c64aff3e66fa6b01f5628e3`, the Cadical solver,
unwind 8 and the published 300 s and 1 GiB per-obligation limits. The scratch
dependency check resolved one Exact source and passed. Each of the twelve
baseline profile and bound pairs, the widened NFC `[1,1]` mutation and the
restored NFC `[1,1]` case returned `Inconclusive { reason: MemoryExhausted }`.
Per-run process-group RSS peaks ranged from 1,084,121,088 to 1,090,600,960
bytes. The nested cgroup recorded a peak of 1,073,741,824 bytes.

Titan q7529/r46865 ran the healthy `UnicodeScalars` `Text[0,8]` baseline
from `ba2aa2d6` at 16,000,000,000 bytes and 300 s. It used the same
Kani 0.68.0, CBMC 6.11.0, Cadical, unwind 8 and Exact `30c0bb54`. The
executor returned `Inconclusive { reason: TimedOut }` after 300.230 s
with zero completed checks and peak process-group RSS of 2,606,546,944
bytes. The applied memory limit remained in force. This deadline result
selects the finite Verus proof of record for FR-035 AC-4 and AC-5.
