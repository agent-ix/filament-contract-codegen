---
id: FR-057
title: "Generate bounded integer division, remainder and modulo scalar harnesses"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-038
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-056
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/AD-006
    type: references
---
# FR-057: Generate bounded integer division, remainder and modulo scalar harnesses

## Description

When an admitted request selects an IR-confirmed V2 exact-scalar claim of one
of the following kinds, CG SHALL generate a bounded Kani row:

- `filament.op.integer.div` or `filament.op.integer.rem`, each with its one
  law-selected `DivisionProfile` (truncating, floor or Euclidean);
- `filament.op.integer.mod`, which is always the Euclidean remainder and carries
  no law.

The harness checks the selected oracle against a general Exact evaluation
constructed from the claim. This checks translation of the operation, profile,
member and result domain. Both evaluations trust Exact's arithmetic.

Before IR-854 these claims got no harness:

- A `div` or `mod` claim settled `Unsupported(OperationNotRendered)`. Internally
  this was `ScalarLoweringRefusal::NoRenderer`, because `ScalarKaniOperator` in
  `src/oracle/operator_catalog.rs` and `ScalarOperation` in
  `src/kani/generate/scalar.rs` named only add, subtract, multiply and negate
  (`ScalarOperation` also has `Implies`, for Boolean implication).
- A `rem` claim was `Underived`, because FR-014 refused `rem`.

This row replaced those dispositions for `div`, `rem` and `mod`; they now settle
as AC-1 states.

What each upstream admits, as read on 2026-11-14:

- FSL main (`fsl-semantics/src/check/lowering.rs`, `NodeKind::IntegerDivision`)
  lowers `div` and `rem` with one `integer_division` law and `mod` with none.
- Contract IR admits all three identities.
- CG's V2 oracle ([FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md))
  derives two of them:
  - `div` (`ExactScalarOperation::IntegerDivision { profile, domain }`, calling
    `rt::divide(profile, DivisionMember::Quotient, ..)`);
  - `mod` (`ExactScalarOperation::IntegerModulo { domain }`, calling
    `rt::modulo`).
- FR-014 refuses `rem` as `OperationNotDerivable`.
  [FR-014-AC-81](../../oracle/functional/FR-014-exact-scalar-oracles.md),
  authored with this requirement under the same ticket, makes `rem` derivable:
  a remainder descriptor with its law-selected profile, an oracle calling
  `rt::divide(profile, DivisionMember::Remainder, ..)`, and inferred result
  intervals. FR-014-AC-81 now holds (IR-854), and this row renders `rem`.

The kernel result bridge is filament-exact's single-member division API. The pair
type `QuotientRemainder` and `Refusal::DivisionPairOutOfDomain` no longer exist
on filament-exact main: they were removed under IR-601, as FR-031's Behavior and
filament-exact `reviews/ir-601-code-review.md` record. The bridge is therefore:

- general route: `divide(profile, member, &Integer, &Integer, &IntegerDomain,
  &mut Meter)` and `modulo(..)`;
- native route: `evaluate_native_integer_division(profile, member,
  NativeInteger, NativeInteger, Option<NativeIntegerInterval>, &mut Meter)` and
  `evaluate_native_integer_modulo(..)`.

The member is `DivisionMember::Quotient` for `div` and
`DivisionMember::Remainder` for `rem`. Each call returns `Outcome` over one
exposed member. CG does not reconstruct a quotient and remainder pair from the
kernel.

This row does not depend on IR-602, which was canceled: its V1 bundle work
retired under the IR-348 ruling. The V2 oracle behavior for `div` and `mod`
already exists in FR-014: derivation, the inferred result intervals, and the
kept `Undefined(DivisionByZero)` outcome. The native divide and remainder
agreements of FR-031 (AC-2, AC-6, AC-16, AC-17) are implemented by IR-1045 for
the Boolean-oracle path. FR-031-AC-27 (obsolete error-code cleanup) stays held
under IR-1316 and is not needed here.

IR-598 retires the hand-built corpus's ground `div` and `rem` literal check.
That check used Rust truncating `checked_div` and `checked_rem`, had no
mutation control, and its rendering did not match FSL (FR-015-AC-109). It
retires with no V2 replacement, and this row is that replacement. It restores
none of the retired checks. Until it lands, the arithmetic family of
FR-015-AC-57 excludes division, remainder and modulo.

## Inputs

- An admitted `div`, `rem` or `mod` claim, as FR-014 derives it and FR-015
  lowers scalar claims (operand bounds, literal singletons, inferred
  application ranges, path-condition guards). The claim supplies its operand
  ranges and result range, plus the law-selected profile for `div` and `rem`.
- The integer route the negotiation selects: `IntegerRoute::General` through
  `generate_routed` or `negotiate_kani_obligations`, or `IntegerRoute::Native`
  through `generate_routed_native` or `negotiate_kani_native_obligations`.
- The requested unwind and ceilings ([FR-028](./FR-028-bounded-proof-ceilings.md)),
  and, at run time, the tractability table the caller passes
  ([FR-056](./FR-056-kani-tractability-refusal.md), FR-056-AC-15).

## Outputs

A supported item has:

- the selected Exact oracle;
- a general Exact reference;
- a harness with one final cover;
- its scalar obligation identity and record.

A refused item has exactly one typed disposition and no Rust harness. Execution
and playback stay governed by [FR-017](./FR-017-kani-execution-evidence.md) and
[FR-029](./FR-029-run-outcome-terminal-record.md).

## Behavior

### Selection

CG SHALL add `Divide`, `Remainder` and `Modulo` to the scalar Kani projection of
the operator catalog ([FR-038](../../core/functional/FR-038-typed-operator-catalog.md)).
A `div` or `rem` harness SHALL take its profile from the claim's own descriptor,
the same value the embedded oracle was rendered from. The `mod` harness SHALL
take no profile.

### Exact fallback

Draw each operand once over its lowered range. Preserve zero divisors and the
full dividend range. Invoke the selected oracle and separately construct the
general Exact reference from the original draws and the lowered result bounds.
Use a fresh meter with the same limits for each call. The reference calls
`divide` with the selected profile and member or `modulo` for the lawless case.
Compare completed integers exactly, widening a native result to `Integer`.
Require matching division-by-zero outcomes or equal typed domain refusals,
including member and bounds. Reject every error and incomplete outcome.
Keep a single final completion cover.

Neither side may substitute a machine division, remainder, modulo or quotient
window calculation without the corresponding agreement proof under FR-038.

For a General oracle, Codegen MAY emit a typed inline i128 endpoint for an
already checked, canonically representable result-domain endpoint. It SHALL
preserve the exact value, the order of endpoints, the Exact interval
constructor and its constant owner. A wide endpoint retains the canonical
parser. The independent General reference, caller-owned limits and storage,
two i64 draws, and final completion cover still apply.

### `i64::MIN / -1` and the result range

Exact represents `i64::MIN / -1 = 2^63` without wrapping or panicking.

- With an explicit `div` result range inside `i64`, `2^63` is outside it. The
  oracle returns `Refused(DivisionOutOfDomain { member: Quotient, .. })`, and
  the harness SHALL require that refusal at that input.
- With FR-014's inferred `div` interval `[-A, A]` and a dividend range that
  reaches `i64::MIN`, `A = 2^63` does not fit `i64`. The claim SHALL be refused
  at lowering as `ScalarLoweringRefusal::BoundNotI64` with its canonical
  decimal endpoints, with no harness. This is how the existing scalar lowering
  refuses any endpoint that is not `i64`.
- `i64::MIN rem -1` (under every profile) and `i64::MIN mod -1` are `0` and
  complete.

### Routes

The general entry uses the general Exact oracle. An admitted native entry uses
its checked Exact plan. Each records the selected representation and retains
the same operation, profile, operand bounds and result range.

### Measured widths and refusal

CG SHALL claim a verdict for a shape only where that shape was measured. Measure
the generated Exact form under installed Kani, one case at a time, with the
FR-028 wall-clock ceiling: one constant-divisor 64-bit case and variable-divisor
cases at 8, 16, 32 and 64 bits. A hand-written probe is not evidence for a
generated shape.

Width is FR-056's: the largest operand bit width after range propagation.

Each measurement SHALL be recorded under `docs/qualification/` with:

- operation, profile, route and operand ranges;
- verdict, wall seconds and peak bytes (or none);
- generator and kernel versions, host and date.

Kani, CBMC and solver versions are optional, as in FR-056 rows. No record or
criterion requires them (QSL-406, EA-49).

A shape that ends `TimedOut` or `memory_exhausted` SHALL become a
`not_tractable` row in the shipped scalar table that FR-056-AC-15 consumes. That
table is CG's single shipped record for both routes, and the row's required
`route` field marks the entry through which the harness is selected. Measurements apply only to the route and shape actually run. The row is
recorded at its smallest failing width and route. A `div`, `rem` or `mod` harness at or
above that width is then refused at run time as `V2ClauseNotTractable` before
any Kani launch, through the existing decider seam. This requirement adds no
tractability code specific to an operation.

filament-exact's FR-409/TC-957 and CG's IR-1436 hand-written probes remain
historical provenance. They do not decide generated Exact shapes. Current
table rows SHALL match the generated route, operation, profile, divisor shape
and width actually measured. A current refusal row SHALL never refuse a
generated shape recorded `Verified`; unmeasured shapes carry no verdict.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-057-AC-1 | FSL-emitted, IR-admitted claims are generated through `generate_routed` and `generate_routed_native`: `div` and `rem` claims under each of the truncating, floor and Euclidean laws, and a `mod` claim. Each claim's operand ranges include a negative dividend and both divisor signs. None of these claims settles `OperationNotRendered` or `Underived` (the `rem` claim needs FR-014-AC-81). Each settles `Supported` with one harness, or with exactly one typed refusal that this requirement names: `NativeIntegerCapacity`, `BoundNotI64`, `ResultUnreachable` or a guard refusal. `V2ClauseNotTractable` is not a generation disposition here: the shipped scalar table applies at run time through the decided run wrappers (FR-056-AC-15, FR-057-AC-9). Each `div` and `rem` harness renders its profile from the claim's own descriptor. The embedded oracle and the expected side derive from the same node and keep its source association. The catalog's scalar Kani projection holds `Divide`, `Remainder` and `Modulo`. | Test |
| FR-057-AC-2 | The harness draws each operand as one `i64` over its lowered range, with no assumption on the divisor, the dividend or the outcome. The assertion maps `b == 0` to `Undefined(DivisionByZero)` and an in-range member to `Completed` with that member. It maps an out-of-range member to `Refused(DivisionOutOfDomain { member: Quotient })` for `div`, `Refused(DivisionOutOfDomain { member: Remainder })` for `rem` and `Refused(ModuloOutOfDomain)` for `mod`. Every other outcome fails. A host control first evaluates the rendered healthy assertion over the real oracle's outcome at `b == 0`, at an in-range member and at an out-of-range member, and requires the assertion to accept each. It then feeds the healthy assertion and each mutated assertion constructed outcomes directly: a refusal with another cause, the other `DivisionOutOfDomain` member, an `Incomplete`, and a `Completed` at `b == 0`. The healthy assertion rejects every constructed outcome. Each mutated assertion (accepting a wrong value, a zero-divisor outcome at nonzero, the wrong refusal member or `Incomplete`) accepts the outcome it wrongly admits, which kills it. The outcomes are constructed because the real oracle cannot produce them: the scalar meter is unlimited, so `Incomplete` never occurs. | Test |
| FR-057-AC-3 | The reference calls general Exact with a fresh meter and a separately constructed domain, profile and member. It uses no machine division, remainder, modulo or quotient-window arithmetic. | Inspection |
| FR-057-AC-4 | A host differential compiles the rendered expected side (the same text the harness embeds) as host Rust. It compares that side with filament-exact `divide` (both members) and `modulo` over `Integer` for every profile. The grid of dividends and divisors includes `0`, `±1`, `±2`, `±7`, `i64::MIN`, `i64::MIN + 1`, `i64::MAX` and `-1`, with result ranges both inside and excluding the member. Outcome kind, value and refusal member agree at every point. The grid includes these named vectors (truncating, floor, Euclidean): `-7 div 2` is `-3`, `-4`, `-4`; `-7 div -2` is `3`, `3`, `4`; `-7 rem 2` is `-1`, `1`, `1`; `-7 rem -2` is `-1`, `-1`, `1`. Both `-7 mod 2` and `-7 mod -2` are `1`. A reference using a different division profile fails the differential. | Test |
| FR-057-AC-5 | At a zero divisor, over a divisor range containing zero (for example `y: Int[-3, 3]`), the oracle, filament-exact over `Integer` and the harness's assertion all give `Undefined(DivisionByZero)`, with no panic and no `Refused`. This holds for `div` and `rem` under each profile and for `mod`. For `MIN / -1` with an explicit result range inside `i64`, `i64::MIN div -1` gives `Refused(DivisionOutOfDomain { member: Quotient })` from the oracle and from filament-exact, and the harness requires that refusal. With the inferred `[-A, A]` range and a dividend range reaching `i64::MIN`, lowering refuses `BoundNotI64` naming the canonical endpoints `-9223372036854775808` and `9223372036854775808`, with no harness. `i64::MIN rem -1` (every profile) and `i64::MIN mod -1` complete `0`. | Test |
| FR-057-AC-6 | Both negotiation entries record the node, operation, applicable profile, operands and result bounds. The general entry records General with no native selection. An admitted native entry records Native with its checked plan. Both must match the same typed Exact outcomes. | Test |
| FR-057-AC-7 | Known red (IR-1566, IR-1568): filament-exact KERNEL_VERSION is 2 and every row of the shipped table is recorded at kernel_version 1, so FR-056-AC-7 ignores them all and the tests of this criterion that need a current row fail until IR-1568 re-measures the rows under kernel 2 (the version fields are not edited). Under installed Kani, for each generated shape measured tractable, the healthy `div` and `rem` harnesses of each profile and the healthy `mod` harness classify `Verified`, with every check and the one completion cover satisfied. Each run records wall seconds and peak bytes. No other shape is claimed `Verified`. Each route requires its own evidence. Timeouts alone do not satisfy this criterion. | Test (installed Kani) |
| FR-057-AC-8 | Under installed Kani, each seeded mutant classifies `Falsified` with solver playback of in-domain operands, over a fixture whose operand ranges include a negative dividend, both divisor signs and zero, with an explicit result range that excludes some members. The mutants fall into two groups. Wrong profile: the embedded oracle's `DivisionProfile` swapped for each of the other two laws (six swaps for `div` and six for `rem`); the reference computed with the wrong profile; `rem` rendered as `modulo` (for the Euclidean law this is caught only by the refusal cause); `rem` rendered with `DivisionMember::Quotient`; `mod` rendered as `divide(Truncating, Remainder, ..)` and as `divide(Floor, Remainder, ..)`. Missing zero guard: the oracle returning a completed value at a zero divisor, and the expected side's zero arm removed. The decoded playback is replayed through the routed scalar replay ([FR-032](../../replay/functional/FR-032-routed-scalar-replay-binding.md)) and through filament-exact over `Integer`. For each oracle mutant (the profile swaps, `rem` as `modulo` or with the quotient member, `mod` as a remainder member, completing at zero), the kernel outcome differs from the mutant oracle's. For the two expected-side mutants (the wrong reference profile and the removed zero arm), the oracle is healthy. For those two, the check is that the kernel outcome at the decoded operands satisfies the healthy outcome mapping and violates the mutated one. | Test (installed Kani) |
| FR-057-AC-9 | Known red (IR-1566, IR-1568): filament-exact KERNEL_VERSION is 2 and every row of the shipped table is recorded at kernel_version 1, so FR-056-AC-7 ignores them all and the tests of this criterion that need a current row fail until IR-1568 re-measures the rows under kernel 2 (the version fields are not edited). The Behavior section's measurement record exists for every listed operation, shape, route and width, with each required field filled. Tool versions are optional and not checked. Every `TimedOut` or `memory_exhausted` shape is a `not_tractable` row in CG's single shipped scalar table (FR-056-AC-15) at its smallest failing width, with its `route` field set. The route key is retained for each entry's refusal selection. Each measured verdict supports its own route. Kernel-native measurements in filament-exact (FR-409, TC-957) are historical evidence and do not substitute for a generated Exact shape measurement. filament-exact does not ship a second table. A harness at or above that width is refused at run time as `V2ClauseNotTractable` with no Kani launch, and a harness below it runs. No shipped row refuses a shape measured `Verified` at that width and route. If the rows show a split between a constant and a symbolic divisor, the `divisor_constant` extension is present: a row carrying it refuses only harnesses whose feature matches, and a row without it matches both. If the rows show no split, no extension is added. The spec and the Status claim no verdict for an unmeasured shape. | Test and Inspection |
| FR-057-AC-10 | Each emitted `div`, `rem` and `mod` harness has exactly one completion cover after all assertions. An unsatisfied cover, a failed unwind, a timeout, memory exhaustion or a missing verdict cannot yield `Verified`, and classifications keep their FR-017 and FR-029 distinctions. | Test |
| FR-057-AC-11 | For a given generator version, adding a division claim must preserve the disposition and any emitted harness bytes of sibling integer add, subtract, multiply, negate, integer comparison, Boolean implication, enum comparison and float comparison claims. FR-015-AC-115 checks the four arithmetic operations against the current reference renderer. FR-038 governs changes to machine expressions between versions. | Test |
| FR-057-AC-12 | Run evidence records the selected node and source association, the operation identity, the profile (for `div` and `rem`), the route, and the operand and result ranges. It also records the full ordered backend arguments, every unwind and option, the target, limits, raw checks and cover, playback, exit and the typed terminal outcome. Replay uses the retained generated artifact without hand editing. | Test |

The generated General oracle shall construct a checked inline result interval
from the original endpoints as specified above. The tests exercise negative
and extreme typed endpoints, and confirm that an endpoint outside i128 retains
canonical parsing (FR-057-AC-13).

| ID | Criterion | Verification |
|----|-----------|--------------|
| FR-057-AC-13 | The General oracle uses the lossless typed i128 endpoint only for a representable checked interval, retaining the Exact constructor and owner. The emitted wide case keeps the existing canonical parsing. | Test (TC-071) |

## Dependencies

- [FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md) owns the
  `div`, `rem` (FR-014-AC-81) and `mod` oracles, the law-selected profile and
  the inferred result intervals.
- [FR-015](./FR-015-bounded-kani-obligations.md) owns scalar lowering, guards,
  the cover rule and the retirement of the arithmetic family (FR-015-AC-57,
  FR-015-AC-109).
- [FR-038](../../core/functional/FR-038-typed-operator-catalog.md) owns the
  catalog that gains the new scalar Kani entries.
- [FR-056](./FR-056-kani-tractability-refusal.md) owns the decider seam and the
  shipped scalar table that measured rows are added to.
- [AD-006](../../assurance/AD-006-admitted-native-integer-oracles.md) owns
  native-route admission. IR-1541 owns the native division and modulo plan that
  filament-exact must provide.
- filament-exact main owns `divide`, `modulo`, `evaluate_native_integer_division`,
  `evaluate_native_integer_modulo`, `DivisionProfile`, `DivisionMember`,
  `Undefined::DivisionByZero`, `Refusal::DivisionOutOfDomain` and
  `Refusal::ModuloOutOfDomain`. IR-17 (kernel adoption) is Done.
- [TC-071](../matrix/TC-071-integer-division-scalar-harnesses.md) defines the
  verification (partly run; see Status).

## Status

The general and native entries use Exact pending agreement proofs for machine
division. Earlier machine measurements do not qualify these fallback harnesses.
No new installed-Kani verdict for a division harness is claimed here.

## Historical status before IR-1669

PARTIAL (IR-854; AC-6 and AC-7 are delivered, but the AC-7 row carries a "Known red (IR-1566, IR-1568)" prefix and the tagged table test of AC-7
(`the_shipped_table_holds_the_kernel_native_division_rows_on_the_native_route`) is one of the known reds; the seven native Kani runs pass; AC-8, AC-9, AC-11 and AC-12 stay
PARTIAL, owner: IR-854).

Delivered and tested (TC-071): the `div`, `rem` and `mod` scalar harness under
each law (FR-057-AC-1), its assertion structure and mapping controls over the
real oracle and constructed outcomes (AC-2), the independent expected side and
its inspection (AC-3), the host differential against filament-exact `divide` and
`modulo` with the named vectors and the swapped-window failure (AC-4), the zero
divisor, `MIN / -1`, `BoundNotI64` and `MIN rem/mod -1` dispositions on both
routes (AC-5), the native harness built through the kernel plan with an unchanged
sibling (AC-6), the executed native verdicts (AC-7) and the cover and non-`Verified`
controls (AC-10). FR-014-AC-81 (the `rem` oracle derivation) is implemented.

Executed on the native route (AC-7, record
`docs/qualification/ir854-general-route-division-measurements.md`): CG's own
generated native harness for the 8-bit constant divisor (dividend `[-128, 127]`,
divisor `8`) classifies `Verified` for `div` and `rem` under each of the three
laws and for `mod`, seven runs, each between 17 and 23 seconds. The seeded
mutants of AC-8 (the embedded law swapped for each other law, the oracle
completing at a zero divisor and the expected side without its zero arm) classify
`Falsified` with solver playback on a native `div` fixture over a negative
dividend, both divisor signs and zero.

Measured on the general route (AC-7, AC-9): every measured shape ends `TimedOut`
at the 600 s wall-clock ceiling with a peak near 8 GiB, so no general-route shape
of `div`, `rem` or `mod` is claimed `Verified`. Each operation is a
`not_tractable` row of the shipped scalar table at 4 bits (`route` general). The
constant-divisor shape at 8 bits also did not finish on the general route. On the
native route the same shape verifies. No general-route shape was measured
`Verified`, so the general-route rows show no constant/symbolic split. The native
route does show one (constant divisors verified where the symbolic divisor did
not finish), and the `divisor_constant` extension is not yet added: see the open
gap under AC-9. Shapes the record lists as unmeasured carry no claim.

Partly delivered (PARTIAL):

- AC-9: the `not_tractable` rows exist, but at this head every row is recorded at
  kernel_version 1 against KERNEL_VERSION 2, so the decider (`src/kani/tractability.rs`)
  matches no row and refuses nothing until IR-1568 re-measures the rows; once it does
  the run wrappers refuse at their width. Further, the measurement record does not cover every listed operation,
  shape, route and width. Unmeasured: constant divisors at 16, 32 and 63 bits
  and negative constant divisors on the general route, and the native shapes
  other than the 8-bit constant divisor and the 4-bit symbolic mutant fixture.
  The record lists them.
  Open gap (AC-9's "no shipped row refuses a shape measured `Verified`" does not
  hold for the native route): the shipped native `not_tractable` rows at 16 bits
  for `filament.op.integer.div`, `filament.op.integer.rem` and
  `filament.op.integer.mod` refuse every native harness at 16 bits and above once the rows are current (the gap is latent until IR-1568, then live).
  They state the least tractable profile and the symbolic divisor, because the
  table keys on operation id and width alone. The kernel measured constant
  divisors verified at 64 bits (some at 128), so a native constant-divisor
  harness at 16 bits or more is refused at run time although the kernel's
  record shows it `Verified`; generation is unaffected. The gap closes when the
  table grows a divisor-shape (and profile) feature and the rows are split
  by it; that is not part of this change and is owned by IR-1561 (the divisor-shape
  feature), which depends on IR-1568.
- AC-11: tested as sibling independence for integer add, subtract, multiply and
  negate generated with and without a division claim, plus FR-015-AC-115's
  existing reference-copy equivalence. The before/after comparison for the
  integer comparisons, Boolean implication, enum comparison and float
  comparison is not run in this PR; their outputs rest on the existing tests of
  those operators.
- AC-12: the generation-time identity (node, operation, profile, result range,
  unwind, representation, solver option) is tested. The run-time clauses (raw
  checks and cover, exit, typed terminal outcome) are recorded by the native runs
  above; replay of the playback from the retained artifact is not run; owner:
  IR-854.

Not delivered (PARTIAL, owner: IR-854):

- AC-8's playback replay through the routed scalar replay and filament-exact.
  The native mutant falsification is delivered for `div` under the floor law; the
  other operations and laws render their mutants (`native_kani_mutants` in
  `tests/it/integer_division_harness.rs`) but their Kani runs are not claimed.
  The general-route mutant (completing at a zero divisor, over a 5-bit
  explicit-result fixture) ended `TimedOut` at 600 s. The host controls of AC-2
  and AC-4 kill the mapping and window mutants over the real oracle on both routes.

IR-854 is an IR-269 MVP row. IR-598 retired the corpus's ground `div` and `rem`
check, and this requirement is its V2 replacement.
