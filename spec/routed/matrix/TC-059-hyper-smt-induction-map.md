---
id: TC-059
title: "Bind FSL-encoded HP-2 induction queries to solver-run evidence"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-045
    type: verifies
---
# TC-059: Bind FSL-encoded HP-2 induction queries to solver-run evidence

## Description

Verify CG's solver invocation, exact query association, bounded capture and
typed non-success over FSL-owned canonical HP-2 queries. FSL owns the query
encoder, method outcome and terminal settlement; this test does not build a
second encoder or claim CG execution alone proves a hyperproperty.
Also verify CG's typed refinement Base and Step run-record handoff to the
FSL FR-314 certificate adapter. The refinement procedures include synthetic
handoff, source-authored seven-row permutation, Base-only zero-step,
production preparation/execution and actual FR-315 refusal controls.
The live readback control requires a selected real cvc5
executable; synthetic solver stdout supplies no execution credit for it.

## Test Procedure

1. Supply a FSL-admitted HP-2 safety clause, ordered subjects, one bound
   instance and a Meter. At `k = 1`, obtain base and step bytes using
   FR-315's `encode_hyper_query` call shape. Capture the bytes at CG's
   selected solver stdin boundary and assert byte equality. Check the two
   run records retain the product, item, instance, depth, query kind, exact
   bytes, solver selection and distinct attempt identities (FR-045-AC-1,
   AC-3). This step waits for QSL-1010's production encoder.
2. Return one `Unsat` response from each of two bounded solver invocations.
   Assert CG retains two matching completed query records and offers only
   this pair for FSL-owned `Inductive { depth: 1 }` settlement; FSL's
   FR-182-AC-7 test owns the `proved`, `decisive-witness`, `Uncertified`
   assertion. Swap one record's product, item, instance, depth, kind or query
   bytes and assert that the pair is ineligible (FR-045-AC-1, AC-2).
3. Drive base `Sat` with raw emitted model bytes, base `Unsat` with step
   `Sat`, solver `Unknown`, an original FSL encoding refusal, missing and
   malformed responses, contradictory statuses, nonzero process exit and
   stale response association. Assert distinct typed run evidence and no
   CG terminal proof or refutation. FSL reconstruction/replay alone can
   turn a base candidate into a decisive product path (FR-045-AC-2).
4. Use a selected nonexistent executable and finite input-byte, wall-clock,
   capture and optional memory limits. Assert `MissingTool` before any answer
   and an input-byte refusal before spawn. With `memory_bytes: None`, verify
   that CG imposes no memory ceiling and that no default cap is applied.
   With a memory cap selected, make the host's process-group memory enforcement
   unavailable before spawn. Assert a `ProcessFailed` query status and a retained
   `MemoryEnforcementUnavailable` process outcome with `started = false`, no
   stdout/stderr and no model or proof bytes. Distinguish this host refusal from
   the missing executable above, an uncapped invocation, and the reached-cap
   outcome below.
   Configure the same memory-byte value for cvc5 and Z3, then exceed it in
   each owned invocation. Assert independent per-invocation accounting,
   `StoppedAtMemoryLimit` typed non-proof evidence, termination of the
   invocation's process group, and retention of that evidence in the run
   record. Verify FSL settles each memory-cap stop to `Inconclusive`, never
   as a solver proof. For wall-clock and capture limit cases, assert `Stopped`
   with the reached limit and process-group termination. Check that one
   process gets only its own exact query on stdin, captures only its own
   stdout/stderr, and retains the selected executable, arguments, limits,
   completion and any emitted model/proof bytes. No stop is `Unsat`; input,
   wall-clock and capture stops reach FSL FR-182 V-7 as incomplete, while the
   memory stop settles to `Inconclusive` (FR-045-AC-2, AC-3).
5. Through the production driver, take the selected refinement key and row
   count from its replay-owned request. Pre-encode every query before any solver
   launch; preserve a real `any`-row encoding refusal and pre-encoding
   cancellation as distinct typed failures, with no executable collection.
   Using a recompiled refinement with seven step rows, take row `r` from
   its `steps` array in authored declaration order under FSpec FR-375-AC-22.
   Obtain `Initial` and each `Step { row: r }` query from FR-315.
   Observe the selected solver's stdin for every invocation.
   Assert one typed `Base` and seven typed `Step` records for rows 0 through
   6, with distinct attempts and matching refinement, subjects, role, row
   and exact query bytes. Permute the source step rows without changing their
   contents and recompile. Select a permutation that moves at least one named
   row. Assert that the recompiled `steps` array follows the new declaration
   order and that each named row's `Step { row }` label follows its new
   position. For each named row, independently compare the FR-315 query bytes
   obtained before and after permutation and assert equality, then compare
   the bytes sent on stdin and retained in that row's newly labelled record
   with those same bytes. Each new solver invocation still has
   its own attempt identity. Assert that the correctly labelled records pass
   association validation. In an otherwise valid collection, exchange the
   selected moved row's label with the label at its former position while
   retaining each record's query bytes, and assert typed association refusal
   and no handoff. Repeat with a zero-step
   refinement and assert that only `Base` is required. Change one query byte
   and exchange a base and step role, then assert no handoff (FR-045-AC-4).
6. Compile seven matching concrete and abstract operation rows over an
   identity-mapped Boolean state. Run the actual direct solver; do not substitute
   a synthetic response for this positive control. Return completed `Unsat` and distinct Alethe proof byte strings for the
   base and every step row from separate direct proof-producing solver
   invocations. In cvc5 proof-capture mode, use `--dump-proofs` and
   `--proof-format-mode=alethe` with each unchanged FR-315 query on stdin;
   capture real cvc5 output and assert that the proof field equals the
   exact bytes between the one outer proof list's parentheses. Check that
   removing only those delimiters leaves the original interior bytes and
   that the public FSL FR-314 adapter preserves those commands byte-for-byte
   when assembling the complete certificate. Invoke its native proof checker
   and require either native `Verified` or the independently expected typed
   `Unverifiable` result for the unchanged matched queries. A query mismatch,
   shape mismatch, `Unencodable`, rejection, stop or fault fails this positive
   control; retain that native result unchanged rather than accepting it or
   relabelling it `Verified`. An expected `Unverifiable` gives no checked-proof
   credit. This checks assembly and typed readback, not checked-refutation
   acceptance or certified settlement;
   FSL TC-893 owns those stronger obligations. Supply records in two
   different orders. Decode
   the serialized handoff and assert both byte streams are identical and
   contain `Base` followed by rows 0 through 6, with the exact query and
   proof bytes in separate length-delimited fields. Repeat the serialization;
   make one proof present but empty, then change only one proof byte, and
   assert byte preservation and field isolation. For the empty case, capture
   `Unsat` followed by one empty outer list and assert a present zero-length
   proof field; distinguish status-only output as absent. Feed the handoff to the FSL
   adapter and assert it can form the FR-314 certificate in row order;
   FSL's TC-893 owns certificate checking and settlement (FR-045-AC-5).
7. From step 6's valid collection, remove `Base`, remove row 3, duplicate
   `Base`, duplicate row 3, and add row 7, one mutation at a time. Assert
   typed shape refusal and no serialized certificate handoff each time.
   Substitute a row-3 record from another item, subject or attempt; swap
   rows 3 and 4 while preserving their old labels. Assert typed association
   refusal and no handoff (FR-045-AC-6).
8. Remove the query field and then the proof field of row 3, one at a time;
   assert typed missing-field refusal and no handoff. Keep the proof field
   present but empty and assert handoff preserves it. Separately exercise an
   FR-315 query refusal and `Sat`, `Unknown`, absent response, malformed
   response, process failure and reached-limit solver results. For the
   proof-capture mode, exercise `Unsat` with no outer proof list, a second
   status, an error response, an incomplete outer list, a second outer list
   and a trailing non-whitespace token; none supplies proof bytes or a
   handoff. Assert typed
   non-proof evidence and no proof-bearing handoff (FR-045-AC-7).

## Expected Results

Only two completed, correctly associated `Unsat` records make FSL induction
eligible. Every other response, encoding refusal, missing tool or reached
limit remains typed non-proof evidence with the available identities and
depth. Failure to establish a configured hard process-group cap is a distinct
no-spawn `MemoryEnforcementUnavailable` process outcome paired with
`ProcessFailed` query status and no solver output. It is distinct from an
uncapped invocation, a missing executable, and `StoppedAtMemoryLimit`. Input-byte,
wall-clock and captured-output stops reach FSL as incomplete; a retained
`StoppedAtMemoryLimit` record settles to FSL `Inconclusive`. An absent memory
limit imposes no CG runner ceiling and no default cap. CG does not mint FSL
outcome types, certificates or terminal records.
For refinement, only a complete set of correctly associated completed `Unsat`
records with present query and proof fields yields the deterministic FSL
adapter handoff. Refusal cases retain their distinct typed reasons. A present
empty proof reaches FSL unchanged for its checker to judge.
