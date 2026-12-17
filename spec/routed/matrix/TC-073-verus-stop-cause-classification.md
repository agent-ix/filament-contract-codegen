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

1. Run the pinned Verus executable on a selected function with a deliberately
   tiny positive `--rlimit`. Confirm the actual JSON has coherent proof-error
   metadata and the selected target's `func-details` entry, and the stderr
   resource-limit diagnostic has a source location inside that function's
   generated span. Confirm `Incomplete(SolverResourceLimit)`.
2. Through the classifier seam, pair a source-located selected
   `postcondition not satisfied` block with a separate unlocated rlimit error.
   Confirm `ObligationFailed`, not `Incomplete`. Missing selected target data,
   malformed note arrays, or an error block without a matching generated
   source location must return `Refused`.
3. Run the pinned verifier on a generated-source type mismatch. Confirm the
   actual pre-proof output has coherent compiler-stage metadata and a Rust
   `error[E<digits>]:` diagnostic, and returns `CompilationFailed` without a
   target-detail entry. Through the seam, confirm a generic verifier error
   heading, missing version metadata, and missing Rust compiler diagnostic
   each return `Refused`.
4. Probe a recognized different release identifier matching
   `0.YYYY.MM.DD.<7 hexadecimal revision characters>`. Confirm typed
   `UnsupportedVersion` contains the expected and observed strings and that
   proof does not start. A successful probe with an arbitrary token such as
   `nightly` or malformed release is `Refused` before proof. Run the public
   runner with a nonexistent executable and confirm `MissingTool`.
5. Distinguish the runner's wall-clock deadline as `TimedOut`. Exercise caller
   cancellation and output, memory, and input limit/unread process outcomes;
   confirm each remains `Stopped` with its existing typed cause.
6. Give successful-exit output with malformed JSON and nonzero output without
   source-located selected-target evidence or recognized compiler metadata.
   Confirm these return `Refused`, never `Proved`, `ObligationFailed`,
   `CompilationFailed`, or `Incomplete`.

## Expected Results

Only a resource-limit diagnostic in a well-formed, source-located selected
proof diagnostic block becomes typed incomplete proof evidence. An ordinary
failed obligation, process timeout, cancellation, resource enforcement stop,
recognized wrong version, compiler failure, missing tool, and malformed output
remain distinct typed outcomes. No classification is inferred from an
unrecognized string, global diagnostic, or partial output.
