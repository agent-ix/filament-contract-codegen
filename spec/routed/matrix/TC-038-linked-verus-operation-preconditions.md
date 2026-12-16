---
id: TC-038
title: "Verify selected Verus operation preconditions"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-059
    type: verifies
---
# TC-038: Verify selected Verus operation preconditions

## Description

Verify that local Verus postcondition generation carries only an explicitly
selected checked operation precondition, preserves its owner and source-use
association, and emits it separately from the representation premise.

## Test Procedure

1. Build a fresh checked ConfigVersion unit from the published
   `example/config-version` model and the complete `store::Version` relation.
   Select its `VersionAdvances` postcondition and export its full bindings.
2. Build the same unit with
   `pre AttemptPre using v on Config::ConfigVersion::attemptUpdate {
   self.versionNumber < 1000 }`. Select `AttemptPre` by its checked claim
   occurrence and export its full bindings from that same `CheckedPackage`.
   Submit both selections to local `Postcondition` generation.
3. Compare generation with `requires: None` against the existing no-pre
   artifact: there is no authored `requires`, the exact `[0, 1000]`
   representation premise remains, and repeated output is byte-identical.
   For `AttemptPre`, inspect the emitted authored comparison, representation
   premise, artifact's retained precondition occurrence and source-use charges.
   Supply `self.versionNumber < 0` as the selected precondition and confirm it
   yields a typed refusal at the precondition locus with no artifact, because
   the existing zero receiver does not satisfy the complete entry premise.
4. Reject with a located typed item refusal and no artifact when the selected
   precondition is from another checked owner, has a different context or
   operation, has a stale or incomplete binding projection, lacks a supported
   checked source form, or exhausts the original `SourceUseBudget`. Include
   an unsupported comparison form; do not reach Verus for these cases.
5. With the selected `< 1000` precondition and an unconditional increment
   method body, run the actual selected Verus executable: the method verifies,
   a caller at `999` verifies and a caller at `1000` fails specifically at
   the method precondition. With the same method body and the selected
   precondition changed only to `< 1001`, require an attributable failed
   postcondition: the widened precondition admits `1000`, where the body
   reaches `1001` and violates the exit representation range. With `< 999`,
   a caller at `998` verifies and a caller at `999` fails specifically at
   the authored precondition.

## Expected Results

No-pre generation keeps the representation guard and introduces no authored
assumption. A selected precondition is tied to its exact checked occurrence,
same owner, context and operation and is funded through that original owner's
source-use allowance. Every refusal is item-local, names the precondition
form or occurrence and source locus, and produces no artifact. The three real
Verus controls distinguish correct, changed and narrowed authored
preconditions through actual contract obligations, rather than parse, type,
tool or generation failures.
