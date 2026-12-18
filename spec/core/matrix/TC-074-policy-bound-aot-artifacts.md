---
id: TC-074
title: "Verify accounting-bound AOT artifacts and checkpoint identity"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-060
    type: verifies
---
# TC-074: Verify accounting-bound AOT artifacts and checkpoint identity

## Description

Verify per-entry AOT capability admission, the FR-330 to FR-322 provenance
join, artifact/checkpoint attribution, preparation metering and cancellation,
fail-closed ABI/accounting admission, and the static checkpoint information
the owning executor uses for FSL's logical-stop semantics.

## Test Procedure

Use one source program `p(3)` where `p(x) = x < 5 and x >= 0 and x != 8`.
Admit it in the current checked-package format. Use the corresponding
FR-330 package and source-key provenance. In that package
select one fully supported entry and a sibling that reaches a transitive
unsupported `(form, type, operation)` tuple. Include two distinct occurrences
of one node, a shared callee reached by two callers and one unrelated entry.
Use the same explicitly selected AOT target, capabilities and preparation
settings in the matched-positive cases.

1. Query each entry's capability declaration. Confirm it carries the exact
   FR-330 package and entry identity and `filament.value.accounting/v2`.
   Prepare the two entries. Repeat with reversed selected-entry order.
   For the unsupported sibling, use competing sibling callees with distinct
   unsupported constructs. Arrange the original FR-322 `source_map` so the
   call-site order reaches callee A before callee B even though their node IDs
   and FR-330 per-node occurrence-group order place B first. Put two failing
   occurrences inside callee A and reverse their original source-map order in
   a second admitted package. Also reverse the generator's internal visit
   order.
2. Compare artifact and checkpoint-map bytes across repeats.
   Inspect the FR-330 source-key-to-FR-322 occurrence join, source
   package identity, dependency lock/closure and original source-map index.
   Try a missing/ambiguous source-key join, a source occurrence from a foreign
   dependency, an unrelated entry, and a typed FR-330 lowering refusal whose
   source graph would otherwise look translatable.
3. Pass the exact owner seam's expected package ABI and a matching artifact
   plus checkpoint map to release admission. Then test separate, well-formed
   crossed copies: same ABI but different FR-330 package source/lock or
   dependency closure; another selected entry; different target or
   generator/toolchain input; a capability declaration from another package
   or entry; and a checkpoint map from another artifact.
   Separately mutate the ABI. Separately provide an invalid format or
   accounting identity. Put an execution-counter test double after release admission.
4. Give preparation the meter and cancellation capability from the
   owning FR-294/FR-1059 seam. Measure N checked nodes translated by the AOT
   generator. Prepare at N and at N-1 compile-work units; cancel at a charge
   point after a fixed prefix. Do not synthesize local counters or cancellation
   types.
5. For the source in step 1, inspect the static checkpoint binding used by
   EB-14: `Span(0)` at the checked body-root `and`. Compare only accounting identity,
   logical charge-point family and exact source occurrence against those FSL
   vectors. Do not assert a reached-event ordinal or paid snapshot from the
   static map; the owning executor's separate integration control compares
   the runtime stop and paid prefix with the interpreter.

## Expected Results

The admitted package can emit its supported entry. The unsupported entry
reports the first failing tuple in BFS callee
order, then original FR-322 source-map order within that callee, independent
of FR-330 group order or generator traversal; it emits no artifact/checkpoint.
Reversing source-map order within callee A changes the first local failure as
specified. A missing or crossed source-provenance join and a typed lowering
refusal fail before emission. Shared callees preserve their exact
package-qualified occurrence identity across callers; distinct occurrences
remain distinct.

Only the exact matching artifact and complete checkpoint map pass release
admission. Every crossed package/lock, dependency closure, entry, producer
identity, checkpoint map, ABI or invalid format refuses before
the execution counter advances. The owner meter
succeeds at N, returns its typed Limit at N-1 and returns its typed Cancelled
result at the injected cancellation point, always without a partial artifact
set. EB-14's static source locations and charge-point families are correct;
this test makes no runtime event-order or paid-prefix claim.
