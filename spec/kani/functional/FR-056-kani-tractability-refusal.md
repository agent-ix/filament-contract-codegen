---
id: FR-056
title: "Refuse a V2 clause whose operation at its width is a measured not-Kani-tractable row"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: depends_on
---
# FR-056: Refuse a V2 clause whose operation at its width is a measured not-Kani-tractable row

## Description

Some V2 clause operations, at some operand widths, are known by measurement not to finish under
Kani within the wall-clock ceiling (for example integer multiply at a wide width). Today CG
generates and runs them and the run ends `KaniRunOutcome::Inconclusive` with the timed-out reason (FR-028-AC-2). This requirement lets CG
refuse such a clause before running Kani, with a typed reason, from measured data. It adds no
threshold, formula or prediction of combined cost.

The decision sits behind one narrow interface, the tractability decider. The measured-table lookup
is its first and only implementation in this requirement. A later decider (rules, thresholds,
anything) is dropped in behind the same interface and scored against the same corpus (FR-056-AC-12).
Complex clauses may be misclassified; the goal is the seam and a corpus that scores any decider,
not a perfect first decider.

The refusal is one more arm of the existing `UnsupportedObligation`, beside
`V2ClauseOperatorNotSupported` (FR-015-AC-42) and `NoFiniteEncoding`; it is not a parallel family.
This requirement amends no FR-015 or FR-017 text. The wall-clock ceiling of FR-028 stays the
unchanged backstop: a clause the decider lets through still runs under it.

The same decider also runs at the run, not generation, for the one other measured shape (IR-1530): a
routed exact-scalar harness (its route `general` when it uses the `rt::Integer` carrier, `native`
otherwise), which is not a V2 clause and which generation keeps emitting. A caller opts in by passing a
table to `execute_kani_obligation_decided` or `execute_kani_obligations_decided` (the production
caller is filament-driver, `src/provider.rs` and `src/upstream.rs`, wired under IR-1530 in a filament-driver
change); with no table passed every harness runs, as for generation. The refusal deliberately reuses
the `V2ClauseNotTractable` arm for that non-V2-clause harness (no second mechanism); it is returned
wrapped in `DecidedRunRefusal` because `kani::run` may not import generation types. CG embeds the
measured general-route rows, add from 2 bits and sub, div, rem and mod from 4 bits (`TractabilityTable::shipped_general_route_scalar`, from
`docs/qualification/ir1530-general-route-scalar-table.json`). Widths below a row's
`max_operand_bits` (2 for add, 4 for sub, div, rem and mod) on the general route are unmeasured and left to the wall-clock backstop.
The shipped scalar table is CG's single shipped record of measured scalar rows for both routes.
Each row carries its required `route` field, so general-route and native-route rows sit in the same
file, and each applies only to its own route. The file name and the constructor name keep their
historical `general_route` spelling; no rename is planned. Native-route rows measured in filament-exact
(FR-409, TC-957 evidence) are copied into this table by the CG PR that consumes them. For integer
`div`, `rem` and `mod`, the kernel's rows (IR-1541) are in the table: a `tractable` row at 8 bits and
a `not_tractable` row at 16 bits per operation (FR-057). Those division-family rows also carry the
measured divisor shape and law: `div` and `rem` use their division profile; `mod` is Euclidean.
Four additional native truncating `div`/`rem` rows record IR-1436's hand-written `i32` and `i64`
timeouts. Their generator version remains the version recorded by the measurement, so the current
decider ignores them until matching generated evidence is available.

The kernel's native float and rational rows (filament-exact #172, merged as 85034c5c; FR-405 and
TC-953, FR-408 and TC-956) are in the table too, one row per harness of the records with `route`
`native`, so the table holds 81 rows: 20 general-route and integer rows, 44 float rows, 14
rational rows and 3 decimal rows (a `verus_proved` row is described below). A float row is one operation, width and rounding class (`NearestEven`, `Exact`, or
directed and nearest-away together), its `max_operand_bits` the float width (32 or 64); the class and
the kernel harness id are in its `provenance`, which the decider never reads. Of the 44, 32 are
`tractable` (VERIFIED, covers reached) and 12 are `not_tractable` solver hangs (seven at the 600 s
probe, not extended; five at the 1800 s cap after a 600 s probe that timed out), each with no
verdict and no Kani proof claimed, the part of each the Verus proof does not state is not scheduled (the row's `provenance` names no owner); the Verus proof of the kernel's record for these twelve is recorded on the rows (below).
A rational row is one CG-domain operation (`max_operand_bits` 8, magnitudes below 256: 8
`tractable`) or one full-`i64` operation (`max_operand_bits` 64: from-parts admission, equality,
ordering, add, subtract and multiply, six `not_tractable` rows at 900 s, no Kani verdict, the part the Verus proof does not state not scheduled; the Verus proof of the kernel's record for them is recorded on the rows, below).
The from-parts row's id `filament.native.rational.from_i64_parts` names the subject of the harness
and is not a catalog operation. The tier lemma harnesses and the charge-denial harnesses of TC-956
are not operations and have no row; their record stays in TC-956. The rows keep the kernel's
numbers (wall seconds of the whole `cargo kani` invocation, or the limit; `memory.peak` bytes) and
carry CG's current generator and kernel versions so they are current. Like the five general-route
float rows, they are a record: the decider matches on operation id and width, and a float clause
carries no integer operand width, so no float row selects a clause. Rows of one operation and width
that differ only in rounding class share a key, so a `not_tractable` row would also refuse a verified
class of the same operation and width if a width were ever supplied; the table has no rounding feature
(the same limitation as the division rows).

The Verus verdicts of the kernel's record (IR-1562) are data on the table, never a mechanism. A row
may carry an optional `verus_proof` (`records`, `changes`, `theorems`, `proved`, `not_proved`,
`assumes`, `run`), which names the filament-exact requirement and test-case ids, the merged
filament-exact changes and the theorems of the record, states exactly what the proof states for the
row and what it does not, what it assumes, and the recorded run; it names no tool version. The decider
never reads it, and it never changes the row's Kani `verdict`. Recorded this way: the twelve float
`not_tractable` rows (filament-exact FR-405-AC-17 and AC-18, TC-953, #181: the numeric path of the
planners and `round`; not the NaN result, the special operands, the charges or the composition inside
`arithmetic`, and for the four `Exact` rows not the strict refusal), the six full-`i64` rational rows
(FR-408-AC-13 to AC-15, TC-956, #175; the equality row is a statement over the cross products, with the
production function completed by a Kani harness the row does not carry), and the three native `div`,
`rem` and `mod` rows at 16 bits (FR-409-AC-11 and AC-12, TC-957, #179: the relation of
`native_div_rem` over all of `i128`; the divisor-shape split of those rows is IR-1561). A new verdict,
`verus_proved`, is for a row with no Kani probe: it requires a `verus_proof`, carries `null`
`wall_seconds` and `peak_bytes` (a Kani verdict row requires `wall_seconds`), and never refuses.
Three such decimal rows (`max_operand_bits` 128, the width of the proved coefficient domain) record the
constructor and normalized view (`filament.native.decimal.from_bindings`; FR-402-AC-13 to AC-15,
TC-950, #186), the six operations (add, sub, mul, div, negate and the subject id
`filament.native.decimal.round`, which has no catalog id; FR-403-AC-15 and AC-16, TC-951, #188) and the
ordering (lt, le, gt, ge). The constructor row assumes that the 39-entry `POWERS_OF_TEN` table holds
`10^0` through `10^38` (a constant-initializer loop that Verus cannot check, covered by a host test in
filament-exact). The operation and ordering proof is a mathematical statement (admission grounds in
order, the exact or rounded coefficient, the loss record, the order by value) for all `i128`
coefficients and `u32` scales; it is not equality with `evaluate_decimal` or `order_numbers`, whose
agreement stays on the filament-exact host differential (FR-403-AC-11 and AC-12). The rational proofs
assume `Meter::charge_units` appends an admitted request (filament-exact FR-408 Behavior 18a);
admission for them stays with FR-359 and the CG-domain Kani rows. A `verus_proved` decimal row never
refuses, although the kernel's Kani harnesses for those subjects never returned (FR-403 Status): when
the decimal carrier reaches the decider, a 128-bit decimal clause that reaches Kani needs its own
`not_tractable` row, which IR-259 owns. No row claims the CG measurement of the decimal carrier (filament-exact FR-402-AC-11,
FR-403-AC-13, IR-259).

The generation-time decider runs AFTER the operator check of FR-015-AC-42: it sees only operations the V2 clause
path accepts today (connectives, the six integer comparisons, integer add, subtract, multiply and
negate). An operation refused earlier as `V2ClauseOperatorNotSupported` never reaches it. A row for
a Decimal operation applies only once the Decimal carrier (IR-1444, FR-051) lets such a clause reach
the decider; until then it matches nothing. This requirement changes no FR-015 text.

Terms:
- The *route* is the integer encoding a negotiation selects, the code's `IntegerRoute`: `general`
  (the `rt::Integer` carrier, `IntegerRoute::General`) or `native` (the kernel-admitted native
  integer encoding, `IntegerRoute::Native`). Measurement shows the two differ in tractability by
  more than any width does, so the route is a decider feature, not a detail of the run.
- A clause's *operation ids* are `V2ClauseDescriptor.operation_identities`.
- The *width* of an operation is the largest bit width, over its operands, of the
  `NativeIntegerInterval` that range propagation yields for that operand (the value CG computes
  while rendering the clause oracle and does not yet expose). The bit width of an interval
  `[lo, hi]` is the smallest `n` such that every value is representable in `n` bits: unsigned
  `n = bits(hi)` when `lo >= 0`, else two's complement signed `n` (for `[-2^(n-1), 2^(n-1)-1]`).
  Because the native carrier is signed, `Int[0, 2^k]` is counted as `k + 1` bits; `Int[0, 2^63 - 1]`
  is 63 unsigned bits and `Int[0, 2^64 - 1]` is 64.
- The *generator version* is the CG crate version (`CARGO_PKG_VERSION` of this crate); the *kernel
  version* is the integer `filament_exact::KERNEL_VERSION` of the filament-exact crate CG links (a row's
  kernel version is that integer). CG exposes one constant for each; no hash or pin is involved.

## Inputs

- An admitted V2 clause claim as FR-015-AC-40 and FR-015-AC-41 admit it.
- The measured table: a data file whose path the caller gives CG in the generation request's
  options (a `tractability_table` path). When the option is absent, no table is loaded and every
  clause runs (an empty table). When the path is given but the file is missing or unreadable, or
  any row is malformed, the request fails with a typed load error naming the path (and the row
  index) and generates nothing; it never falls back to an empty table.
- CG's own generator version and kernel version.
- The route of the negotiation (`IntegerRoute`), which the caller already chooses.
- For the run-level decision (FR-056-AC-15): a table the caller passes to the decided run wrappers (CG ships the shipped scalar table, holding general-route and, once measured, native-route rows) and the scalar harness identity (operation identity, argument bounds, integer representation, which gives the route).

## Outputs

- `Run`: the clause proceeds to generation and execution exactly as before.
- `Refuse`: `UnsupportedObligation::V2ClauseNotTractable` and no harness, with the fields of
  FR-056-AC-4 (the clause `node_id` as `V2ClauseOperatorNotSupported` carries, the operation id,
  width, route, evidence row and versions).
- `StaleEvidence`: a decided-run wrapper refuses a routed scalar harness before launch because a
  matching historical `not_tractable` row needs remeasurement. It carries the harness path, the
  operation and width, the full recorded row and CG's current generator and kernel versions. It
  does not claim that the operation is currently not-tractable.

## Behavior

### Decider seam

The decider SHALL take one value, the clause features, and return `Run` or
`Refuse { reason, evidence_row }`. The features SHALL be: the route, the ordered operation ids, each operation's
width after range propagation, its optional `divisor_constant` value and optional division-law
profile for division-family operations,
the input bounds, the collection bound (absent when the clause has
none) and the generator and kernel versions. The decider SHALL NOT read the clause body, the
package or the filesystem.

### Measured table

The table SHALL be data with one row per measured probe: `operation_ids` (catalog ids; a record row
whose subject is not a catalog operation may name the subject instead, and no clause carries that id, so
it never selects),
`route` (`general` or `native`), optional `divisor_constant` (`true` for a constant divisor, `false` for a variable divisor; absent matches either), optional `division_profile` (`truncating`, `floor` or `euclidean`; absent matches any profile), `max_operand_bits`, `collection_bound`, `verdict` (`tractable`, `not_tractable` or `verus_proved`), `wall_seconds` (a number on a `tractable` or `not_tractable` row; `null` exactly on a `verus_proved` row, whose key is still required),
`peak_bytes` (`null` when the runner reported no peak), optionally a `provenance` text (a row copied from another repository's record names that record; it never selects a row), optionally the Kani, CBMC and solver versions the probe ran under (a row recorded without tool versions, as QSL-406 and EA-49 direct, loads, and a tool version never selects a row), and the generator and kernel version the probe
ran against. A row MAY carry a `verus_proof` (`records`, `changes`, `theorems`, `proved`, `not_proved`,
`assumes`, `run`; no other key), the Verus proof of the kernel's record for the row; it never changes the
row's Kani verdict and never selects a row. A `verus_proved` row is one with no Kani probe: it SHALL
carry a `verus_proof` and `null` `wall_seconds` and `peak_bytes`, and the decider SHALL never refuse on it.
A `tractable` or `not_tractable` row SHALL carry a `wall_seconds`. CG SHALL load it from a file and SHALL contain no per-operation tractability code. A
malformed row SHALL fail the load with the row index; it SHALL NOT be skipped silently. A row
without a `route` key, or with any other `route` value, is malformed like any row with a missing
field; there is no default route.

### Lookup

The table decider SHALL refuse a clause when some operation id of the clause appears in a current
row, whose `route` equals the clause's route, with verdict `not_tractable` whose `max_operand_bits` is less than or equal to that
operation's width: a `not_tractable` row at `B` bits says the operation is intractable at `B` bits
and wider. If `divisor_constant` is present on the row, it SHALL equal the operation's feature;
absence of the feature on an operation does not match a shape-specific row. If `division_profile` is
present on the row, it SHALL equal the operation's profile; an unknown profile does not match a
profile-specific row. `div` and `rem` expose their admitted law, while `mod` exposes `euclidean`.
An operation whose width is unknown (no integer operand, or an operand interval beyond
`i128`) matches no row. A row is current when its generator and kernel version equal CG's. A stale row is
ignored. A row for the other route is ignored: a `not_tractable` general-route row never refuses a
native-route clause, and the reverse. The decider does not infer one route from the other. When several rows qualify, the decider SHALL report the one with the smallest
`max_operand_bits`, then the first in file order, and the first qualifying operation in
`operation_ids` order.

### Decided-run stale evidence guard

The decider keeps the Lookup behavior above: version-mismatched rows produce `Decision::Run`.
Before a decided-run wrapper launches a routed scalar Kani harness, the shipped table also checks
for a stale `not_tractable` row matching the harness's route, operation identity and width using
the same inclusive width and row ordering as Lookup. A match returns a distinct typed
`DecidedRunRefusal::StaleEvidence` before any Kani process starts. It carries the harness path,
operation and width, the full stale evidence row (including its recorded tool versions and
provenance), and CG's current generator and kernel versions. The stale row is evidence that a
measurement needs refreshing; this refusal does not claim the operation is currently
not-tractable and is not `UnsupportedObligation::V2ClauseNotTractable`.

Only stale rows with verdict `not_tractable` enter this guard. Stale `tractable` and
`verus_proved` rows never block a launch. Current rows retain their existing decider behavior,
and stale rows for a different route, operation, or narrower width do not match. This guard is
run-only: generation and the `Decision` returned by the decider are unchanged. A batch containing
a matching stale scalar harness is refused as a whole before any member launches.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-056-AC-1 | The decider is one interface taking only the clause-feature value of the Behavior section and returning `Run` or `Refuse { reason, evidence_row }`. The table lookup is the only production decider and implements that interface; test-only deciders (FR-056-AC-12) are allowed. The interface's parameter type is the feature value alone, so a decider cannot receive the clause body, package or filesystem handle; this is checked by the compiler and by inspection of the interface signature. | Inspection |
| FR-056-AC-2 | CG exposes the width of each operation after range propagation as a clause feature, equal to the width the clause oracle rendering already computes (v2.rs and oracle/clause/native.rs), for an integer chain `a * b + c` over `Int[0, 2^k]` bounds at three widths. For each division-family operation it also exposes `divisor_constant`, true exactly when the lowered divisor interval is a singleton, and its division profile: the admitted law for `div` and `rem`, Euclidean for `mod`. CG exposes the route of the negotiation as a clause feature, `general` for `IntegerRoute::General` and `native` for `IntegerRoute::Native`. Mutants: exposing the declared operand width instead of the propagated width, reversing the constant test, omitting or changing the profile, or reporting a fixed route fails. | Test |
| FR-056-AC-3 | The table loads from a data file with the fields of the Behavior section; a row with an unknown verdict (the verdicts are `tractable`, `not_tractable` and `verus_proved`), a missing field, a missing or unknown `route` or a non-integer width fails the load naming the row index; an empty table loads and every clause runs. The optional `divisor_constant` row field accepts only a Boolean and `division_profile` only `truncating`, `floor` or `euclidean` when present. No per-operation refusal code exists: adding a row for a new operation id changes a clause's decision with no source change. Mutant: skipping a malformed row fails the load check. | Test |
| FR-056-AC-4 | A clause containing operation id O (accepted by the V2 clause path) at width W with a current `not_tractable` row for O at `max_operand_bits <= W` is refused as `V2ClauseNotTractable` with no harness when optional `divisor_constant` and `division_profile` row features are absent or match the operation features. For a division-family operation, `divisor_constant` is true exactly when the lowered divisor interval is a singleton; `division_profile` is the admitted law for `div`/`rem` and `euclidean` for `mod`; non-division operations carry neither feature. A shape- or profile-specific row does not match an operation with an unknown feature. The refusal names the clause `node_id`, operation id, width, route, full evidence row and recorded tool versions, with generator and kernel versions. A supported sibling item is unaffected (FR-015-AC-23). Mutants: matching a constant-only or profile-specific row to a different shape or law, or omitting the node, route, row or a recorded version fails. | Test |
| FR-056-AC-5 | The boundary is inclusive and per operation, in bits as defined in Terms: a row at `max_operand_bits = 64` refuses an operation over `Int[0, 2^64 - 1]` (64 bits) and over `Int[0, 2^64]` (65 bits), and does not refuse one over `Int[0, 2^32]` (33 bits); a `not_tractable` row for operation A does not refuse a clause holding only operation B; a clause holding A and B refuses on A. These cases hold the route fixed (a row and a clause on the same route). Mutant: strict `<`, a width counted without the sign bit, or matching any operation fails. | Test |
| FR-056-AC-6 | A clause with no qualifying row is `Run`, and its generation output, harness bytes and identity record are byte-identical to the output with an empty table. A `tractable` row never refuses. Mutant: refusing on a `tractable` row, or changing the harness when the table is non-empty, fails. | Test |
| FR-056-AC-7 | A row whose generator version or kernel version differs from CG's is ignored by the decider: a clause that a current copy of the row would refuse returns `Decision::Run`, and changing only the row's Kani version, CBMC version or solver version does not make it stale (nor does the route, which FR-056-AC-14 matches). The separate decided-run guard is specified by FR-056-AC-18. Mutant: ignoring the version check refuses the clause at the decider. | Test |
| FR-056-AC-8 | When several rows qualify, the reported refusal is the one of FR-056 Behavior (smallest `max_operand_bits`, then file order; first qualifying operation); reordering unrelated rows does not change it. Mutant: reporting the last qualifying row fails. | Test |
| FR-056-AC-9 | The wall-clock ceiling is unchanged: a clause the decider runs and that exceeds the ceiling still ends `KaniRunOutcome::Inconclusive` with the timed-out reason (FR-028-AC-2) and the decider is not consulted again. Mutant: converting that outcome into a `V2ClauseNotTractable` refusal fails. | Test |
| FR-056-AC-10 | A tractability corpus file holds clauses as plain data, each row recording its features (FR-056 Behavior), its MEASURED ground-truth verdict (`verified`, `falsified`, `timed_out` or `memory_exhausted`, with `wall_seconds` where measured) and its measurement source. It is seeded from probe rows (each recording its route as a feature), the IR-1022 clause and its mutants, the Meter, integer and decimal cases, and a few multi-operation and relational clauses. It holds `route` as a feature of every row; a row without it is malformed like a table row. The corpus holds `native`-route rows as well as `general`-route rows: for each of integer add, integer multiply and a multiply-then-add chain on the `native` route, in the shape the native route can render (a Boolean-result postcondition `result = (<cond>)` over one operand `amount`, checked against a subject function: `amount + 3 <= 100`, `amount * amount <= 100`, `amount * amount + 3 <= 100`; the two-parameter `other * offset + 3 <= 100` precondition shape cannot render on the native route), at least one measured width below 15 bits and one at or above 15 bits (the 15, 23 and 31 bit unsigned operand widths of the general-route rows are the natural choice), so the corpus shows whether the general-route rows over-refuse native clauses. A row is ground-truth `timed_out` or `memory_exhausted` only if a run was measured and ended that way; a row never takes its verdict from the decider. | Inspection |
| FR-056-AC-11 | A scoring test runs the current decider over every corpus row, prints the false-refuse count (decider `Refuse`, ground truth `verified` or `falsified`) and the false-accept count (decider `Run`, ground truth `timed_out` or `memory_exhausted`), and passes when neither count exceeds its value in the baseline file, a data file in this repository beside the corpus; it fails when either count exceeds it and does not require zero. A count below the baseline passes. Mutants: a decider that refuses everything fails on false-refuse; a decider that runs everything fails on false-accept. | Test |
| FR-056-AC-12 | Adding a corpus row changes the scored counts with no source change, and a second decider implementing the FR-056-AC-1 interface (for example, one that always returns `Run`) is scored against the same file with no change to the corpus or the scoring test. | Test |
| FR-056-AC-13 | Through CG's runner under installed Kani, one clause the table lets through ends with an executed verdict (`Verified` or `Falsified`), recorded with its wall time, the Kani version and CG's generator and kernel versions; and a clause holding a measured-bad row for an integer operation the V2 path accepts (integer multiply at a width at or above the row's bound) is refused as `V2ClauseNotTractable` with no Kani launch, and a narrower multiply is not refused. The Decimal multiply at full width row is exercised the same way only once IR-1444 lets it reach the decider. A probe record does not substitute. | Test (installed Kani) |
| FR-056-AC-14 | Lookup matches rows only for the clause's route. The same clause (one operation, one width) and a `not_tractable` row for that operation at a bound at or below the width: with the row on `general` the clause is refused as `V2ClauseNotTractable` on the `general` route and the decider returns `Run` on the `native` route (the item is not refused as `V2ClauseNotTractable`; it may still end in another disposition such as `RenderFailed`); with the row on `native` the reverse. A `tractable` row does not refuse on either route. The refusal reports the clause's route. A `native` row at a smaller bound than a qualifying `general` row does not take precedence over it on the `general` route. Mutant: ignoring the route (matching on operation and width alone) refuses the native clause in the first case and fails. | Test |
| FR-056-AC-15 | Current-evidence checks remain open at kernel 7. All 81 embedded rows record generator 0.1.0 and kernel 2. The generation decider skips them and the decided scalar wrapper preserves the applicable stale-evidence disposition under AC-18. Requalification requires current measurements. A routed exact-scalar harness submitted with a caller-passed table (CG ships its single shipped scalar table, `TractabilityTable::shipped_general_route_scalar`, equal to `docs/qualification/ir1530-general-route-scalar-table.json`, which holds general-route and native-route rows, each distinguished by its required `route` field) to `execute_kani_obligation_decided` or `execute_kani_obligations_decided` is decided through the same decider seam with features on its route (`general` for the `rt::Integer` carrier, `native` for the native integer carrier), its operation identity, the largest bit width of its argument bounds and the argument bounds. When a current `not_tractable` row of that route qualifies, the call returns `DecidedRunRefusal::NotTractable` carrying `UnsupportedObligation::V2ClauseNotTractable` (node id, operation id, width, route, the full row with its Kani, CBMC, solver, generator and kernel versions) before any Kani process starts, so a missing launcher or crate is never reached; a batch, including a mixed one, is refused whole. Rows apply per route across both shapes, a V2 clause at generation and a routed scalar harness at the run: the cost the general-route row records is the `rt::Integer` carrier, not the shape, so that row would also refuse a general-route V2 clause, and the shipped scalar row is scoped by use (it is passed to the decided run wrappers and is not a generation `tractability_table`). Only rows of the harness's own route apply (FR-056-AC-14), so a shipped general-route row never refuses a native-route harness and a shipped native-route row never refuses a general-route harness; a width below the row's `max_operand_bits` runs. Mutants: matching rows across routes, refusing the native-route harness, or refusing only the offending member of a batch fails. The wall-clock ceiling stays the backstop for every harness the decider runs. | Test |
| FR-056-AC-16 | The shipped scalar table carries a `verus_proof` on exactly 24 rows: the twelve float `not_tractable` rows of filament-exact FR-405, the six full-`i64` rational rows of FR-408, the three native `div`, `rem` and `mod` rows of FR-409 (each keeping its Kani `not_tractable` verdict) and three `verus_proved` decimal rows (the constructor and normalized view of FR-402, the six operations and the ordering of FR-403), with no other row carrying one. Each proof's `records`, `changes`, `theorems`, `proved`, `not_proved`, `assumes` and `run` equal the kernel's record (TC-950, TC-951, TC-953, TC-956, TC-957); a row that cites a record id, change or theorem the record does not hold, or changes a count, an assumption or an unproved set, fails the test. Mutants: dropping a proof, adding one to another row, changing a verified or mutant count, or dropping an assumption fails. | Test |
| FR-056-AC-17 | The loader rejects, naming the row index, a `verus_proved` row without a `verus_proof` or with a `wall_seconds` or `peak_bytes`, a `tractable` or `not_tractable` row with a null `wall_seconds`, and a `verus_proof` with an unknown key; and a `verus_proved` row never makes the decider refuse a clause, so a decimal clause on it runs. Mutants: accepting any of the rejected rows, or letting a `verus_proved` row refuse, fails. | Test |
| FR-056-AC-18 | A decided-run wrapper with a matching stale `not_tractable` scalar row returns the distinct `DecidedRunRefusal::StaleEvidence` before starting Kani. The match is on route, operation identity and inclusive width, and chooses the smallest matching width, then table order. The refusal carries harness path, operation, width, full recorded row and CG's current generator/kernel versions; it does not claim a current not-tractable verdict. A matching stale `tractable` or `verus_proved` row, a current row, a different route or operation, or a stale row wider than the harness returns no stale-evidence refusal. A batch with a matching stale `not_tractable` harness is refused whole before any member launches. Mutants: converting stale evidence into `V2ClauseNotTractable`, blocking on a stale tractable or verus-proved row, losing the recorded/current versions, matching across routes, or launching the matching harness fails. | Test |

## Dependencies

- [FR-015](./FR-015-bounded-kani-obligations.md) owns the V2 clause route, FR-015-AC-42 and the
  sibling rule (FR-015-AC-23); this requirement edits none of it.
- [FR-017](./FR-017-kani-execution-evidence.md) owns execution evidence and the two-phase runner
  used for FR-056-AC-13.
- [FR-028](./FR-028-bounded-proof-ceilings.md) owns the wall-clock ceiling that stays the backstop.
- [FR-051](./FR-051-decimal-scalar-harnesses.md) owns the decimal operations; Decimal rows apply
  only once its carrier (IR-1444) lets a decimal clause reach the decider.
- [TC-070](../matrix/TC-070-kani-tractability-refusal.md) defines the verification.

## Status

PARTIAL (IR-1526, IR-1530). The route feature (Terms, Lookup, FR-056-AC-14 and the route additions to
FR-056-AC-2 to AC-5, AC-7 and AC-10) is implemented (IR-1530): `IntegerRoute` is the one route type,
a required key of table rows and clause features, reported by `V2ClauseNotTractable`. Shipped rows are
labelled by how they were measured: the `ir1022-*` and `ir1509-*` corpus rows are `native` (their
harnesses come from `negotiate_kani_native_obligations`; see
`docs/qualification/ir1022-kani-clause-measurements.md` and `ir1509-kani-clause-controls.md`), and the
`table.json` rows and the four `ir1526-*` corpus rows are `general`. FR-056-AC-15 (IR-1530, the
run-level refusal of the general-route scalar harness, `src/kani/terminal/tractable.rs`) is
implemented and host-tested. The host test `tc_070_the_ac13_multiply_fixtures_split_on_the_row_bound`
negotiates on both routes: the general-route row refuses the general clause and not the native one.
FR-056-AC-15 also covers the shipped native float and rational rows (IR-260, IR-258, IR-854): the table
loads 81 rows, and `tc_070_the_shipped_table_holds_the_kernel_native_float_and_rational_rows` checks
the counts, the verdicts, the limits and that every row names its record, its harness and (for
`not_tractable`) its owner. The four IR-1436 hand-written division records remain historical at
generator 0.1.0, with truncating-profile and variable-divisor features; the exact table control checks
all four rows and the profile-sensitive decision tests. The five generated division probes are
prepared for separate titan runs, so current generated division verdicts are pending. The Verus verdicts and the
three decimal rows (IR-1562) are checked by `tc_070_the_verus_verdicts_sit_on_exactly_the_rows_the_kernel_proves`,
`tc_070_the_decimal_rows_state_the_proof_scope_and_never_refuse` and
`tc_070_the_loader_rejects_rows_that_contradict_their_verdict`. The first two are tagged FR-056-AC-16 and the third FR-056-AC-17.
FR-056-AC-1 to AC-9 and AC-11 to AC-12 are implemented and test-backed on the host
(`tests/it/kani_tractability.rs`; corpus and baseline in `tests/fixtures/tractability/`).
FR-056-AC-10 is partial. The shipped corpus holds thirty measured rows.
Four current native IR-1773 rows cover a pure relational clause and a
compound Boolean clause, each with a verified control and a falsified
mutant. Their evidence records the current pins, real playback and source
digests. See [IR-1773 clause measurements](../../../docs/qualification/ir1773-clause-measurements.md).
The twenty-six historical rows include ten IR-1022 and IR-1509 verified
or falsified controls. Four are general-route V2 clauses that
did not finish under Kani 0.68.0, measured by `ir1526_probe_wide_integer_multiply_under_installed_kani`.
Three are `other * offset + 3 <= 100`, operands `Int[0, 2^n - 1]` for n = 15, 23 and 31 unsigned bits,
each `TimedOut` at 600 s. One is the control `other + offset <= 100` (no multiply) at n = 15: the kernel
OOM-killed `cbmc` at the 24 GiB memory cap after 542.5 s (`anon-rss` 25055932 kB), so it is
`memory_exhausted`, not a timeout; because the add-only clause fails too, those measurements do not show
that the multiply is the cause. All four ran on the general-route `rt::Integer` carrier, which
`docs/qualification/ir1530-general-route-scalar-not-tractable.md` measured not tractable for an add from 2
bits (IR-1530). Twelve are native-route rows measured by `ir1526_probe_native_route_under_installed_kani` (PR #824,
Kani 0.68.0, CBMC 6.11.0, 24 GiB lane, 600 s ceiling): integer add (`amount + 3 <= 100`), integer
multiply (`amount * amount <= 100`) and the multiply-then-add chain (`amount * amount + 3 <= 100`) over
`Int[0, 2^n - 1]` for n = 10, 15, 23 and 31, all `verified` (multiply at 31 bits in 491.8 s, the slowest).
The native and general-route rows differ in carrier, harness shape (a postcondition checked against a
subject versus a cover-only precondition), operand count (one versus two) and subject all at once, so
their verdicts are not a like-for-like comparison of the carriers. What the corpus does show is that a
decider matching rows without the route would refuse the nine native rows of add, multiply and chain at
15, 23 and 31 bits, all of which verified; the route-matched lookup (FR-056-AC-14) runs them. The host
test `tc_070_the_native_probe_rows_carry_the_decider_features_and_are_not_refused` asserts that the
shipped table returns `Run` for all twelve native rows and that the same features on the general route
are refused from 15 bits, and the corpus scores zero false-refuse and zero false-accept.
CG's measured table (`tests/fixtures/tractability/table.json`) holds `not_tractable` rows for integer
multiply and integer add from 15 bits, the smallest measured-bad width, both general-route rows from this
evidence. AC-10 still needs a current full-width Decimal result and the
current caller-owned resource cases. The Decimal lowering and package admission
stops are recorded in [IR-1773 package admission](../../../docs/qualification/ir1773-package-admission.md).
The original native-route two-parameter and arithmetic precondition shapes
cannot render natively, so those samples have no native row. The IR-1530 timeout
belongs to the routed scalar harness and remains in the scalar evidence table. The add row's
`peak_bytes` is the OOM-killed `cbmc` process's `anon-rss` from the kernel log; the multiply row's is
`null`: the runner reported no peak. FR-056-AC-13 is coded as a kani-lane test and was executed under installed Kani 0.68.0: its clause
ended `Verified` in 235.5 s on the native route. Its multiply refusal and pass-through fixtures also run as a host test
(`tc_070_the_ac13_multiply_fixtures_split_on_the_row_bound`). The narrow multiply is negotiated on the
general route because the native route renders no two-parameter precondition. FR-056-AC-1 to AC-12 and AC-14 need no Kani run and are host tests. FR-056-AC-13
needs an installed Kani run and is the only criterion that does; FR-056-AC-10 is an inspection of the
corpus.
Out of scope: a threshold classifier, predicting combined cost, and state-frame, collection and
scalar-claim forms beyond what the descriptor already exposes (named as a follow-up only if the
probes show a need). The table's source rows are measured elsewhere and loaded at run time; CG
does not hold a copy of another repository's table.
