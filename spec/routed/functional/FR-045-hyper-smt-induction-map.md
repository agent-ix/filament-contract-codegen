---
id: FR-045
title: "Run FSL-encoded HP-2 induction queries and map solver outcomes"
type: FR
relationships:
  - target: ix://agent-ix/filament-spec-language/FR-315
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-176
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-182
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-314
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-375
    type: references
---
# FR-045: Run FSL-encoded HP-2 induction queries and map solver outcomes

## Description

When FSL supplies canonical SMT queries for an admitted HP-2 safety item,
CG's SMT backend SHALL submit those bytes to the selected solver and retain
a CG-owned run record for FSL's outcome and terminal settlement. FSL FR-315
owns transition-relation encoding, bounded unrolling and induction base/step
query construction. CG SHALL NOT independently encode the self-composition
product, its `μ_U` joint-step guard, automaton, definedness or fairness
semantics. FSL FR-182 and QSL-991 own the inductive outcome type and terminal
settlement; a CG run record alone claims neither proof nor refutation.

## Inputs

- The admitted HP-2 safety item's FSL-owned clause, ordered subjects,
  object-parameter instance and Meter, passed to FSL's actual FR-315
  `encode_hyper_query(HyperQueryRequest { clause, subjects, instance, meter },
  SmtQueryKind)` API. FSL owns the resulting canonical base and step SMT-LIB
  bytes. The caller retains the selected product identity, item identity and
  instance identity for association; CG does not reconstruct the product.
- One caller-selected induction depth `k >= 1`, the FR-315 base and step
  query kinds for that same depth, and a selected solver executable with an
  argument vector. The executable path and arguments are caller supplied;
  CG invokes it directly, without a shell or command-string interpretation.
- Finite caller-selected per-query input-byte, wall-clock and captured-output limits, the FSL-owned `smt.max_solver_steps` setting, and any smaller caller memory limit. cvc5 and Z3 receive the same configured wall-clock allowance within the original provider deadline. Only cvc5 receives the deterministic step limit. Each owned probe and query runs with an independently enforced memory ceiling of at most 16,000,000,000 bytes.

## Outputs

CG returns one run record with the selected product, item and instance
identities, depth, solver selection and two separately identified query
records. A query identity is the run-local tuple of product, item, instance,
depth, query kind and the **exact retained query bytes**; a distinct attempt
identity separates repeat invocations. No hash or file pin is introduced.
Each query record retains the exact bytes sent to the solver, limits used,
process completion and captured stdout/stderr within those limits, parsed
`Sat`, `Unsat` or `Unknown` status when present, and any raw model or proof
bytes the solver actually emitted. CG does not synthesize model or proof
bytes or alter FSL's query to request them.

The typed non-success dispositions are `EncodingRefused` (the original FSL
refusal), `MissingTool`, `Stopped` (which non-memory limit was reached),
`StoppedAtMemoryLimit`, `MissingResponse`, `MalformedResponse`,
`ProcessFailed` and `AssociationMismatch`. They retain product, item, instance,
depth and query kind where available. A process that produces no recognized
`sat`, `unsat` or `unknown` response is never classified as `Unsat`.
Input-byte, wall-clock and captured-output stops are handed to FSL as
incomplete. A memory-cap stop is retained as typed non-proof evidence and
settles to FSL `Inconclusive`.

| CG run evidence | FSL-owned handoff |
| --- | --- |
| Matching base `Unsat` and step `Unsat` | Eligible for FSL's `Inductive { depth: k }` method outcome; FSL FR-182 decides any `proved` settlement and certification |
| Base `Sat` with raw model bytes | Candidate only; FSL-owned reconstruction and replay decide whether a product path exists or refutes the item |
| Base `Unsat`, step `Sat` | Induction is not closed at `k`; FSL settles inconclusive |
| `Unknown`, missing or malformed response, process failure or association mismatch | Typed non-proof evidence; no inductive or terminal verdict |
| `Stopped` | Typed incomplete execution for input-byte, wall-clock or captured-output limit; no inductive or terminal verdict |
| `StoppedAtMemoryLimit` | Typed non-proof evidence; FSL settles the result to `Inconclusive` |
| `MissingTool` | Typed unavailable execution; no inductive or terminal verdict |
| `EncodingRefused` | Original FSL refusal; no query is invented or submitted |

## Behavior

CG SHALL invoke one process per FSL query, write exactly that query's bytes
on stdin and capture only that process's response under its per-query limits.
When query bytes exceed the input limit, CG SHALL return `Stopped` with that
limit before spawning a solver.
CG SHALL enforce the lesser of the product memory ceiling and a caller cap
for each owned solver probe and query. The runner refuses before launch if
the host cannot enforce the ceiling. It terminates the invocation's process
group when the ceiling is reached. CG retains a memory stop as
`StoppedAtMemoryLimit` evidence that FSL settles as `Inconclusive`.

CG SHALL probe the configured executable through the shared proof-tool
version check before the first query of its routed group. The selection and
final probes must agree on a tested version. The executable and checked
version bind the group's exact query attempts. Each run retains that version,
its own arguments and its effective limits. A missing executable or
unadmitted probe yields typed unavailable evidence. Failure after admission
is retained as execution failure without restarting version admission.

CG SHALL preserve caller cancellation and the original provider deadline
across invocations. It stops each query at the smaller of the remaining
provider deadline and the FSL query time allowance. It gives only cvc5 the
positive step limit in solver resource units. A qualified cvc5 resource-out
report retains the setting `smt.max_solver_steps` and its bound; a bare
`unknown` has no named resource stop. Caller cancellation takes precedence
over a backend wall-clock expiry, which takes precedence over a named
per-query resource stop. CG hands these stops to the existing FR-182 and
FR-315 settlement without fabricating a consumed or needed counter. CG stops
queries at the capture limit and retains that limit. A nonzero exit, absent status,
additional contradictory status or malformed status SHALL not become a
proof-bearing response. CG SHALL keep the response bound to the invocation's
product, item, instance, depth, kind and exact bytes; a swapped, stale or
missing response SHALL not satisfy the other query.

CG SHALL offer the two associated run records to the FSL-owned outcome map
only when both required queries completed. It SHALL report the `Unsat` pair
as evidence eligible for FSL induction only when both required queries
returned `Unsat` and neither has an unknown, stop or unexamined result. A
base `Sat` is not a terminal violation without FSL product-path replay.
FSL FR-127 and FR-182 own terminal settlement and QSL-908 owns certificate
rows. ADR-007's Kani launcher decision remains scoped to Kani.

### Refinement SMT run records

For a FSpec FR-375 refinement with `N` step rows, CG SHALL identify the
FR-315 `Initial` query as `Base` and each FR-315 `Step { row: r }` query as
`Step { row: r }`, where `r` is the zero-based position in the recompiled
refinement's `steps` array, which follows the authored declaration order under
FSpec FR-375-AC-22, for every `r` in `0..N`. Permuting the
authored rows correspondingly permutes the `steps` array and each named row's
`Step { row: r }` association. CG SHALL retain one
typed `Base` run record and one typed `Step { row: r }` run record per row,
including when `N = 0`. These records carry the refinement item and concrete
and abstract subject association, the invocation's distinct attempt identity,
the exact FR-315 canonical query bytes submitted to the solver, the solver
status and process evidence, and a separate optional field for the exact
Alethe proof bytes emitted by that invocation. Query bytes are never inferred
from proof output, and proof bytes are never inserted into or substituted for
the query field. A present empty proof remains present and empty.

The production refinement driver SHALL borrow one replay-owned
`RefinementQueryRequest` and obtain both the selected refinement key and the
number of declaration-order rows from that request. It SHALL encode `Initial`
and all `Step { row }` queries through the public FR-315 facade before launching
any solver process. A FSL encoding refusal SHALL preserve the original
`SmtEncodingRefusal` and the failing role (when selected); no solver process or
handoff is produced. Caller cancellation checked between encodings SHALL remain
a separate typed cancellation with its native cause, not an encoding refusal.
Fallible collection reservation or an unrepresentable row count SHALL remain
typed resource/representation failures. These checks introduce no fixed row cap.

The complete prepared collection SHALL retain a borrow of the same immutable
request, binding its ordered concrete and abstract subjects without copying a
parallel subject schema or inferring subject identity from document names.
Each process SHALL receive the exact prepared bytes. Completed records SHALL
remain available even if a later process mechanism fails. Non-proof responses
remain records and are judged by the existing handoff validator. Only that
validator may produce the serialized sequence; FSL's public request adapter
and checker own subsequent certificate assembly and proof checking.

The supported direct cvc5 proof-capture mode selects `--dump-proofs` and
`--proof-format-mode=alethe` in the retained argument vector. Those arguments
request proof output after an unsatisfiable `(check-sat)` without changing any
FR-315 query byte or appending a command to stdin (the
[cvc5 Alethe output example](https://cvc5.github.io/docs-ci/docs-main/proofs/output_alethe.html)
shows this command-line mode). For this mode CG SHALL take the status from
the first response line after optional SMT-LIB comments and `success`
notices. Only a completed, successful invocation whose status is `Unsat` may
supply proof bytes. The remainder of that invocation's captured stdout SHALL
contain exactly one balanced outer SMT-LIB list, optionally surrounded by
ASCII whitespace, whose direct children are complete parenthesized SMT-LIB commands;
the empty outer list is admitted. CG SHALL retain the full stdout as process
evidence and take the exact byte slice between that list's matching outer
parentheses as the proof field. It SHALL remove only those two framing
parentheses, without changing any interior byte, so the captured stdout and
the field together account for every emitted byte. The empty outer list
therefore gives a present, zero-length proof; a status with no outer list
leaves the proof field absent and gives `MissingField`. CG SHALL NOT take
proof bytes from stderr, another attempt, a caller-supplied field or a later
process. A second status, an SMT-LIB error response, a second outer
expression, an incomplete expression or any other trailing non-whitespace
token SHALL yield `MalformedResponse` and no proof-bearing handoff. FSL
FR-314 interprets the interior Alethe commands and judges the proof; CG's
framing check makes no claim that those commands constitute a refutation.

CG SHALL validate the complete record collection against the selected
refinement before producing the certificate handoff: exactly one `Base`,
exactly one `Step { row: r }` for each `r` in `0..N`, no row outside that
range, and no duplicate role or row. CG SHALL compare each record's item,
subjects, kind, row, attempt and query bytes with the expected invocation and
FR-315 output. A missing, duplicate, out-of-range, stale or swapped record,
including a `Base` record in a step position or a step record in the base
position, SHALL yield a typed association or shape refusal and no certificate
handoff. A record with an absent query field or absent proof field SHALL yield
a typed missing-field refusal and no certificate handoff. A query that FR-315
refuses to encode SHALL retain that refusal and yield no invented query or
certificate handoff. A non-`Unsat` or incomplete solver response SHALL remain
run evidence and yield no proof-bearing handoff.

For a complete validated collection, CG SHALL serialize the FSL adapter's
input deterministically as an ordered sequence: `Base` first, followed by
`Step { row: 0 }` through `Step { row: N-1 }`. Each serialized entry SHALL
carry a role tag (`Base` or `Step` with its zero-based `row`), a query field
containing the exact FR-315 canonical bytes, and a separate proof field
containing the exact Alethe bytes; byte fields are length-delimited so
arbitrary content, including zero bytes, survives unchanged. Two validated
collections with identical typed fields SHALL serialize to byte-identical
sequences regardless of input record order. The FSL FR-314 adapter consumes
this sequence to form `RefinementSmtCertificate { format: Alethe, base,
steps }`; CG SHALL NOT assert that the certificate verifies or settle the
refinement's terminal result.

The handoff's byte format SHALL be a little-endian unsigned 64-bit record
count, followed by exactly that many entries in the order above. Each entry
SHALL be a one-byte role tag (`0` for `Base`, `1` for `Step`); a `Step` tag
SHALL be followed by its zero-based row as a little-endian unsigned 64-bit
integer. Each entry then SHALL carry the query byte length as a little-endian
unsigned 64-bit integer and that many raw query bytes, followed by the proof
byte length in the same encoding and that many raw proof bytes. The count
includes `Base`. CG SHALL refuse serialization if a count, row or byte length
cannot be represented, and a consumer SHALL reject a truncated stream,
unknown tag, mismatched count or trailing bytes. The item, subjects, attempts,
solver status and process evidence remain in CG's typed source records; the
validated handoff contains only the fields FR-314's adapter needs.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-045-AC-1 | For an admitted HP-2 safety clause and `k = 1`, CG requests FSL's base and step queries using FR-315's clause, ordered subjects, instance and Meter shape, submits each canonical byte sequence unchanged to the selected solver, and retains the product, item, instance, depth, kind and exact bytes in each query record. Matching `Unsat`/`Unsat` records are eligible for FSL-owned `Inductive { depth: 1 }`; FSL FR-182-AC-7, rather than CG, settles that outcome as `proved`, `decisive-witness`, `Uncertified`. | Test (TC-059) |
| FR-045-AC-2 | A base `Sat` response remains only a candidate for FSL reconstruction and replay; base `Unsat` with step `Sat` is not induction; solver `Unknown`, FSL encoding refusal, input-byte, wall-clock or captured-output stop, memory-cap stop, inability to establish a configured hard memory cap, missing or malformed response, process failure and a response paired with another product, item, instance, depth, kind or query bytes remain distinct typed non-proof evidence. Input-byte, wall-clock and captured-output stops are handed to FR-182 V-7 as incomplete; `StoppedAtMemoryLimit` is retained and settles to FSL `Inconclusive`. Every branch retains its available identities and depth, and no CG branch claims terminal refutation or certification. | Test (TC-059) |
| FR-045-AC-3 | CG invokes the selected solver executable directly, one process per FSL query, with exact query bytes on stdin and finite caller-selected input-byte, wall-clock and captured-output limits. The effective ceiling for each production probe and query is the smaller of 16,000,000,000 bytes and any caller cap. CG records `MemoryEnforcementUnavailable` with `started = false` if the host cannot enforce it. A reached memory ceiling stops the group and gives typed `StoppedAtMemoryLimit` evidence that FSL settles as `Inconclusive`. Input excess stops before spawn; cancellation, provider timeout and named per-query stops retain their precedence and provenance. The original provider deadline spans all invocations, and cvc5 alone receives `smt.max_solver_steps`. CG retains the executable, arguments, limits, completion, status, captured output and any emitted model/proof bytes. Separate attempt and query identities prevent stale or swapped evidence. | Test (TC-059) |
| FR-045-AC-4 | For a refinement with seven step rows, CG retains one `Base` and exactly seven typed `Step { row }` records numbered 0 through 6 from the recompiled `steps` array in authored declaration order (FSpec FR-375-AC-22), even when run records arrive out of order. Permuting the authored source rows correspondingly permutes the recompiled step rows: each named row's `Step { row }` label and exact FR-315 query association follow its new position, and a record bound to the wrong row refuses handoff. Each record binds the refinement item, subjects, distinct invocation attempt, role and row, and exact FR-315 `Initial` or `Step { row }` query bytes sent on stdin; changing a query byte or exchanging the base and a step role refuses the handoff. With zero step rows, the complete shape has only `Base`. | Test (TC-059) |
| FR-045-AC-5 | Given seven completed `Unsat` step records and one completed `Unsat` base record with present Alethe proofs, CG emits one deterministic handoff sequence in `Base`, `Step { row: 0 }` through `Step { row: 6 }` order for either input permutation. Every entry has separate length-delimited query and proof byte fields equal to the original FR-315 query and emitted Alethe proof, including a present empty proof. Repeating serialization of the same typed fields gives identical bytes; changing a proof byte changes only that entry's proof field. The FSL adapter can construct `RefinementSmtCertificate` without reinterpreting or rewriting either byte field. | Test (TC-059) |
| FR-045-AC-6 | Starting from AC-5's collection, removing `Base`, removing row 3, duplicating `Base` or row 3, or adding row 7 yields a typed shape refusal and no certificate handoff. Replacing row 3 with a record from another item, subject or attempt, or swapping row 3's record with row 4's while retaining the old row labels, yields a typed association refusal and no handoff. | Test (TC-059) |
| FR-045-AC-7 | Starting from AC-5's collection, making row 3's query or proof field absent yields a typed missing-field refusal and no handoff; making the proof present but empty preserves the empty bytes in the handoff. An FR-315 refusal, a `Sat` or `Unknown` answer, a missing or malformed response, a failed solver invocation or a reached limit remains typed non-proof evidence and produces no proof-bearing handoff. | Test (TC-059) |
| FR-045-AC-8 | The shared proof-tool version check admits only matching selection and final probes of a tested cvc5 or Z3 version. Both probes are bounded by the same process launcher and memory policy as the query. CG retains the admitted version with the associated query run and retains typed failure or version disagreement when a probe refuses launch. A process failure after admission keeps its execution cause. A qualified cvc5 resource-out response retains the original step setting and bound without changing the query bytes or claiming a counter. Bare `unknown` remains solver unknown. | Test |

## Dependencies

- FSpec FR-375-AC-22 owns the declaration order of the recompiled refinement's
  `steps` array and its response to source-row permutation. CG takes each
  zero-based `Step { row }` association from that array.
- FSL FR-176 owns the self-composition product and its `μ_U` semantics.
- FSL FR-315 exports `encode_hyper_query` and the refinement `Initial` and
  `Step { row }` query contract. Its clause/subjects/instance/Meter signature
  is authoritative for HP-2. CG does not introduce a hyper-product encoder.
- FSL FR-127 and FR-182 own outcome types and terminal mapping; FR-314 and
  QSL-908 own refinement certificate assembly and checking. A CG run record
  is execution evidence.

## Status

PARTIAL (IR-974, IR-1120). CG's bounded single-query solver execution and associated
base/step evidence classifier exist in `src/routed/smt/`; FSL exports the
hyper query encoder and outcome types, but their CG integration remains
planned. The refinement Base/Step record collection, validation, cvc5 proof
framing, and deterministic FR-314 handoff are partial after CG #630 and the
subsequent IR-1120 implementation. The source-authored seven-row permutation
test checks FSL's canonical row mapping and distinct exact query bytes against
CG's solver invocation and handoff records using synthetic proof output. The production driver in `src/routed/smt/refinement_driver.rs` prepares the
complete FSL query set before direct bounded execution. Source controls exercise
an admitted `any` row's original encoding refusal, native caller cancellation,
and a Base-only missing-tool record. The live control compiles seven matched
concrete/abstract operation rows over seven identity-mapped Boolean fields;
each operation modifies its own field and preserves the other six. It retains
eight real cvc5 `Unsat` responses with pairwise distinct queries and emitted
proofs and passes their exact fields through the public FSL request adapter.
Synthetic proof output supplies no live proof credit. TC-059 step 6 requires
byte-exact public adapter assembly and faithful native typed readback under
AC-5; FSL TC-893 owns checked-refutation acceptance and settlement. The live
cvc5 proof contains `symm`, currently outside FSL's checked-rule set, so an
independently expected native `Unverifiable` readback earns no proof-verification
or certified-settlement credit. All real-solver, seven-row, distinctness,
association and exact-byte controls remain required.

| Planned work | Owner | Qualification boundary |
| --- | --- | --- |
| Checked Alethe `symm` rule support | FSL FR-314 / TC-893 | Needed for native `Verified` and checked-proof credit; CG preserves `Unverifiable` meanwhile. |
| HP-2 production integration | IR-974 | Requires FSL's production hyper encoder and outcome path. |

The published FSL facade and final unpatched CG consumer gate must pass before
AC-5 and TC-059 step 6 receive completed integration credit. CG SHALL pass the
exact extracted interior bytes through the reader before claiming either covered.
