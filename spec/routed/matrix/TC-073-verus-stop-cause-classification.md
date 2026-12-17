---
id: TC-073
title: "Preserve typed Verus stop causes"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-059
    type: verifies
---
# TC-073: Preserve typed Verus stop causes

## Description

Verify that the Verus runner distinguishes proof incompleteness, obligation
failure, compile and version errors, missing tools, and process stops without
promoting malformed output to evidence.

## Test Procedure

1. Use the normal bounded runner seam with a supported version probe and a
   completed proof invocation. Supply a Verus JSON result with the exact
   `resource limit (rlimit) exceeded` diagnostic for the selected proof.
   Confirm `Incomplete(SolverResourceLimit)` and retain the diagnostic.
2. Supply an otherwise valid completed result with an attributable
   `postcondition not satisfied` diagnostic and no resource-limit marker.
   Confirm `ObligationFailed`, never `Incomplete`.
3. Supply a nonzero completed compiler failure with valid Verus JSON metadata
   for the supported version, `encountered-error == true`, zero verification
   errors, and a Rust compiler diagnostic. Confirm `CompilationFailed` with
   that diagnostic. Malformed JSON, absent version metadata, or missing
   compiler-diagnostic evidence remains `Refused`.
4. Probe a different exact Verus version. Confirm typed `UnsupportedVersion`
   contains the expected and observed strings and that proof does not start.
   Run the public runner with a nonexistent executable and confirm
   `MissingTool`.
5. Distinguish the runner's wall-clock deadline as `TimedOut`. Exercise caller
   cancellation and output, memory, and input limit/unread process outcomes;
   confirm each remains `Stopped` with its existing typed cause.
6. Give successful-exit output with malformed or unattributable JSON and
   nonzero output without a recognized obligation, compiler diagnostic, or
   resource-limit marker. Confirm these return `Refused`, never `Proved`,
   `ObligationFailed`, or `Incomplete`.

## Expected Results

Only the exact Verus solver-resource diagnostic becomes typed incomplete
proof evidence. An ordinary failed obligation, process timeout, cancellation,
resource enforcement stop, wrong version, compiler failure, missing tool, and
malformed output remain distinct typed outcomes. No classification is inferred
from an unrecognized string or partial output.
