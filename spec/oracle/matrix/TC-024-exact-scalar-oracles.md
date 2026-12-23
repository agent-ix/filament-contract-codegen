---
id: TC-024
title: "Verify exact complete-V1 scalar oracle generation and agreement"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: verifies
  - target: ix://agent-ix/filament-specification/TC-218
    type: references
---
# TC-024: Verify exact complete-V1 scalar oracle generation and agreement

## Description

Verify that scalar oracles generated from an admitted CheckedPackage V2 cover
every scalar family, refuse every non-generated item with a typed reason, are
byte-deterministic, and agree with direct runtime execution. Agreement with the FSL value authority is outside CG's boundary and not claimed by CG (FR-014-AC-47); generated-oracle against FSL agreement is owned by filament-integration IR-842.

Current carried-target qualification (FR-014-AC-62..65, IR-1355): the compiled
reader-admitted fixture executes every CQ-E01 through CQ-E26 vector by reference
from FSpec. All 26 published dispositions pass with FSV
(owner fix IR-1372, filament-semantic-value#97). Generated and direct FSV values,
loss, typed outcomes, admitted charges, consumed counters and every charge-denial
run agree. CQ-E13 completes with integer `2` at FSpec's unchanged
`L(2,0,0,1,2,1)` tuple; no published limit or expected disposition was changed.
First-party dependency manifests track `main` with compatible version constraints. The reader-admitted fixture does not credit original source-to-generated
IR-842 integration execution. Historical review snapshots retain their earlier
CQ-E13 blocker evidence; this qualification records the subsequent owner-fix run.

## Test Procedure

For operand-derived integer division/modulo result bounds (FR-014-AC-18/21),
compile genuine FSL functions with bounded positive and negative operands and
an Integer result; strict-read their exact bytes, derive descriptors and execute
the generated native functions. Assert the actual intervals, completed signed
values, modulo's strict divisor-magnitude bound, zero-only endpoints, signed
minimum magnitude and its quotient by minus one beyond the primitive maximum.
Calling the generated ABI with a zero divisor retains the owner's typed
undefined outcome. Assert original operand-bound ids and confirmed operation
provenance. Unbounded operands still refuse `MissingBound`; a disagreeing
caller descriptor refuses `DerivedBoundMismatch`; an explicit wider result
narrowing continues to control the descriptor. This verifies the CG production
seam; IR-842 integration rows advance only after their independent FSL-authority
composition executes, not from these direct generated/runtime assertions.


1. Build an admitted V2 package holding expression nodes for every scalar
   operator, division law, IEEE operator and comparison, text profile and
   comparison operator, each depending on the `bounded_domain` nodes its
   descriptor needs, plus unlowered, unbounded, mismatched, mis-bounded,
   duplicate and non-scalar nodes and unsupported and literal operands.
2. Generate twice and with a permuted request; compare bytes with each other.
3. Inspect each claim-map entry for the exact requested structural
   `CheckedNodeId`, the admitted `ContractSourceV1` package name and complete
   lock, originating checked-package structural `package_id`, admitted
   `source_map`, typed `claims` and `bounds`, operation identity and
   `ir_confirmed` or `caller_declared` provenance. For quantity conversion,
   assert the exact structural `type_argument` type node ID; assert no
   generated scalar claim serializes `ir_id` or substitutes a digest
   (FR-014-AC-56). Inspect ordering, checked bounds and each refusal; request a
   node under a descriptor naming a different catalogued operation; request a
   node under a
   descriptor naming a different law; request a node under a descriptor whose
   rounding mode agrees with the node's IR bound but disagrees with its
   catalogued operation mode; exhaust lowering work; exceed the
   generated source ceiling; construct invalid and incomplete body records.
4. Generate the corpus crate at test time, compile it with the agreement cases
   as its integration test, and execute its oracles on vectors
   adapted from FSpec TC-185, TC-186, TC-192 and TC-193 and from the TC-187 vectors U02, U03, U05, U09, U12, U13, U14, U19, U20, U21, U23, U24, U27 and U28 (FR-014-AC-6 lists the TC-187 vectors that are not covered); run each at FSpec's own limit tuple and assert FSpec's disposition, with the whole incomplete record; assert U06 and U11 against the runtime's unit-graph admission, since they have no generated oracle; compare each
   outcome, admitted charges and consumed counters with direct runtime
   execution, including the outcome of denying each admitted charge in turn.
   No TC-187 vector is compared with the FSL value authority here (FR-014-AC-47).
   The exceptions to FSpec's disposition are U22 at `integer_bits` 16 and U28 at `integer_bits` 19, which complete with the exact value; assert the stop one bit under the actual result, at 15 and 18 (FR-014-AC-6).
   U06 and U11 are a Contract Runtime unit-graph admission check (Contract Runtime FR-012-AC-4, TC-033), not oracle agreement.
   For quantity vectors, obtain every generated and direct operand through
   actual FSV `UnitTable::resolve` or `UnitScope::resolve`. Compare generated
   comparison calls with FSV `compare_quantity` and arithmetic calls with
   FSV `evaluate_quantity_unit`, asserting the paired `IdentifiedUnit` on
   completed outcomes (a stopped outcome carries no unit). Record the result unit with
   `UnitScope::form` and resolve completed products, quotients and powers for
   a subsequent operation; assert the exact id and metadata. Exercise the
   owner's reachable result-unit identity-limit refusal and ill-typed
   arithmetic controls, preserving the distinct typed
   `QuantityRefusal::Identity` and `QuantityRefusal::IllTyped` causes in
   `OracleStop` with unchanged charges and counters. Deny each admitted
   charge in turn and assert that no stopped outcome becomes completion.
   Inspect emitted source for actual owner calls and absence of CG-created
   unit ids. These direct library tests do not claim source-authored FSL
   grammar or table-lowering coverage (FR-014-AC-52).
5. Compile the generated crate manifest.
6. Derive an item for every node of the exact-scalar corpus with `derive_exact_scalar_items`
   and compare it with the descriptor the fixture declares (FR-014-AC-19);
   generate from the derived items and read each claim's provenance. Derive
   every overloaded identity (`rational.div` over integers and over rationals,
   `numeric.convert_rounding`); derive every `quantity.convert` node of the corpus
   (each carries the `exact` mode its unit type pins) and check each derives an
   `ir_confirmed` descriptor and generates an oracle that calls `convert_quantity`
   with `QuantityTarget::Exact`, a resolved FSV `UnitQuantity` operand and
   `unit.unit()`, and returns a kernel `Quantity` with `unit.id()` and the
   `ConvertedValue::Exact` magnitude in the unit passed as the
   call-time argument `unit: &IdentifiedUnit`, never a scalar and never checked
   against the node's `type_argument` (FR-014-AC-48, FR-014-AC-50). Run the conversion vectors
   (U01, U04 `degC` to `K`, U09b, U10, U15, U22, U25's second step and U26) and the `ill_typed` vectors (`1 m` to `s`, U09, `1 N_m` to `J`, compound `4 m^2` to `m`),
   and check each outcome, admitted charges and consumed counters equal direct
   `convert_quantity` execution, with zero charges and no counter change for
   `ill_typed` (FR-014-AC-49). Retain the target `IdentifiedUnit`, record it
   with `UnitScope::form` and resolve the completed quantity for a subsequent
   direct FSV comparison; assert its id and exact magnitude, and inspect the
   generated handoff for absence of identity recomputation or an added
   post-charge identity refusal (FR-014-AC-48). Request the same nodes under caller-declared
   descriptors, through `generate_routed` with source-authenticated V1
   admission and through Kani obligation negotiation, and check capability settlement reports `OperationNotRendered`
   (Planned, IR-269) with no harness emitted (FR-014-AC-51). Check that the
   function-application generator and the function schedules refuse a
   conversion body as `UnsupportedOperator` (generator) and
   `ScheduleRefusal::UnsupportedOperation` (schedules), and the schedules refuse
   a function with a unit-typed parameter or result as a per-function
   `ScheduleRefusal::UnsupportedOperation`, never as a request-level error,
   accepting an earlier
   `Unsupported`, `NotExpression`, `UnsupportedOperandType` or argument refusal
   where that check fires first (FR-021-AC-21). An admitted compound target
   derives and executes, including both steps of U25 (FR-014-AC-61). A plain
   Decimal or Integer target at the private seam refuses
   `OperandFormsNotDerivable`; a non-`exact` unit target refuses
   `ModeNotDerivable`, checked before the scalar-target shape. These defensive
   controls cannot enter through Contract IR's strict reader. Check that the
   composite-equality generator refuses a conversion root as `FormMismatch`
   and a conversion operand as an unsupported quantity before any artifact.
   For admitted carried targets, load FSpec's
   `proposals/checked-package-v2/quantity-carrier-vectors.json` by reference.
   Build target nodes and conversions from its `nodes` and `evaluation`
   records, then admit the package through Contract IR's public reader.
   Derive and generate every CQ-E01 through CQ-E26 conversion. Assert its
   exact structural target id, carrier bound, unit, scale interval and mode.
   Compile the generated crate and compare each conversion against direct
   FSV `convert_quantity` with `QuantityTarget::Carried` under the vector's
   limits. Assert the vector's expected value, loss, refusal or incomplete
   record, the target unit and retained `CarriedQuantityType`; compare all
   ordered charges and counters and deny every admitted charge in turn.
   Include an incompatible-unit control that stops before any charge.
   At the private seam, a mismatched operation mode and malformed carrier
   refuse derivation without changing a valid sibling (FR-014-AC-62..65).
   This reader-admitted generated-to-FSV agreement does not claim the
   original source-to-generated IR-842 integration cells have executed.
   Derive nodes that are not applications, carry no identity, name an identity
   outside the derivable set, or carry a law, mode, operand forms or bound
   that select no parameter (FR-014-AC-18).
   Keep the six `TextAdmission` fixtures in the refused corpus and check that
   Contract IR rejects each attempted text-operand `numeric.convert` node.
   None contributes a generated function, a derived descriptor or runtime
   agreement evidence for caller admission.
   For FR-014-AC-55, run public routed generation on a plain strict V1 read
   with represented quantity conversion and integer division operations. Each
   view-dependent request returns the whole-call
   `UnauthenticatedOperationView { request_index, node_id }` naming the lowest
   view-dependent `request_index`, before oracle, settlement or harness output. Include a
   supported view-independent integer route as a successful plain-read control.
   Supply the matching reader-admitted V2 source through IR's authenticated V1
   handoff and repeat: conversion derives its exact oracle and settles as
   `OperationNotRendered`, and division selects its admitted law profile. A
   mixed plain-read request containing both a view-independent integer route
   and a view-dependent operation returns the same whole-call refusal, with no
   partial output; permuting the routed-item slice preserves the same refusal
   and `request_index`, while changing the driver indexes changes which
   view-dependent request is first. Verify V2-only `derive_exact_scalar_items`
   separately on the admitted checked package; routed V1 behavior does not
   change that API's input type.
7. Generate and derive an integer add over two parameters typed by distinct
   `integer_range` domains `[0, 9]` and `[10, 20]` with its result typed by
   `[0, 29]`, and read the claim's checked bounds; refuse the descriptor over
   `[0, 9]` (FR-014-AC-20).
8. Generate a node over the same two parameters with a scalar-typed result and
   one further bound attached (FR-014-AC-21), and with none, in generation and
   derivation (FR-014-AC-22). Also use a scalar-typed result that reaches only
   one operand-owned bound; generation and derivation both refuse it as
   `MissingBound` when the other operand is a literal (FR-014-AC-21).
9. Generate an operand and a result each typed by a `text_bounds` bound over
   Integer (FR-014-AC-23).
10. Generate and derive `a + wide` over `[0, 9]` and `[0, 50]` with result
    `[0, 29]`, `-e` over `[1, 9]` with result `[-9, -1]` and `e * f` over
    `[1, 9]` and `[100, 200]` with result `[100, 1800]` (FR-014-AC-24).
11. Generate and derive `a + p`, `p + p` and `a + p` over a scalar result, where
    `p` is a `reference` typed by the plain Integer type, and `a + 1` with a
    literal operand. For scalar-result `a + p` that reaches only `a`'s own bound,
    assert `RequiresBound` takes precedence over `MissingBound` (FR-014-AC-25).
12. In FSL's emitted shape (a literal as a reference to its own
    plain-Integer-typed `value` node, a parameter as a `parameter`-form `value`
    node, the declared bound on a narrowing `conversion` consuming the
    plain-typed arithmetic node), generate and derive `x + 1` over
    `x: Int[0, 9]` narrowed to `Int[0, 10]` (FR-014-AC-26).
13. In the same shape, generate and derive `x + y` over `Int[0, 9]` and
    `Int[10, 20]` narrowed to `Int[10, 29]`, also against a descriptor over
    `[0, 9]`, and `-z` over `Int[0, 9]` narrowed to `Int[-9, 0]`
    (FR-014-AC-27); call the narrowing check directly on raw conversion nodes
    with the narrow identity and one reference, two arguments, another identity,
    and a reference to another node (FR-014-AC-27).
14. Generate and derive `x + n` narrowed to `Int[0, 29]`, where `n` is an
    admitted plain-Integer `value`/`parameter` with an aggregate name/level
    body, and assert `RequiresBound` naming Integer (FR-014-AC-28). A
    `value`/`literal` with an aggregate body is malformed wire at the owner
    reader and is not substituted for this parameter.
15. Generate and derive `x + p` narrowed to `Int[0, 29]`, where `p` is a
    plain-Integer parameter (FR-014-AC-29).
16. Generate and derive `q + q` consumed by a narrowing conversion to
    `Int[0, 29]`, where `q` is an admitted plain-Integer `value`/`parameter`
    with an aggregate name/level body, no own bound and no artificial edge
    to the result bound. Assert `RequiresBound` naming Integer and no
    generated oracle through both entries: the result narrowing does not
    bound the parameter occurrences. Preserve the same typed refusal when
    Contract IR lowering rejects the unbounded parameter before CG's
    parameter checks (FR-014-AC-30).
17. Generate and derive `x + "a"` narrowed to `Int[0, 10]`, the text literal in
    a plain-Integer-typed `value` node (FR-014-AC-31).
18. Generate and derive a sum narrowed by two conversions to `[10, 29]` and
    `[0, 40]` (FR-014-AC-32).
19. Generate and derive sums narrowed to a `text_bounds` bound over Integer and
    to an `integer_range` over Rational (FR-014-AC-33).
20. Generate and derive `x + 2` narrowed to `Int[0, 11]` and also an operand of
    the unnarrowed `(x + 2) + x`, and `x + 1` consumed only by its narrowing
    (FR-014-AC-34).
20a. From admitted FSL-shaped nodes, derive and generate the outer operations
    `(x + 1) + 1` and `-(x + 1)` for `x: Int[0, 9]`, and `x * -1` for
    `x: Int[1, 9]`. Use the FSL emitter's reference to a plain-Integer inner
    application, its negate application over a literal `1`, and the outer
    narrowing conversions. Inspect each operation's `ir_confirmed` provenance,
    checked outer result bound, and per-position inferred operand interval
    (FR-014-AC-45). Also infer `-0` and negate of the canonical positive
    literal `9223372036854775808` as operands; inspect the exact singleton
    before Kani's `i64` check.
20b. Add a plain-Integer parameter under an inner add and under a negate;
    directly reference a raw inner add that is also consumed by a separate
    narrow whose bound is narrower than the inner add's independently inferred
    interval; request that inner add alone as well. Supply a wrong-kind and a
    noncanonical literal, a missing reference, a cycle, an unsupported
    application identity, and paths one beyond each of the 64-level,
    4,096-node and 4,096-bit limits beside a supported sibling. Exercise
    malformed shapes at the inference seam when Contract IR admission rejects
    them first. Check the exact refusal and sibling isolation (FR-014-AC-46).
21. Direct unsupported roots (FR-014-AC-44). Admit packages through Contract
    IR's public V2 reader with `temporal`/`formula`, `temporal`/`fairness` and
    `expression`/`case` roots, using FSpec FR-370 and FR-440 for formula and
    case shapes and Contract IR FR-038-AC-107 for fairness. Request each root
    with a supported scalar sibling. Compare each root's scalar-profile
    lowering record with its generated claim: the claim keeps the requested
    id, while `Unsupported` carries that record's first unsupported reachable
    id and tag. Also exercise a lowered `case` root at the shape-checking
    seam: its cause is the root and `expression`, never `FormMismatch`. Repeat
    without the refused root and compare the sibling's claim and source bytes.
    Derive the roots and route them through Kani; inspect their typed
    underivable or unsupported claim and absence of a harness, with no panic
    or missing claim.

## Expected Results

Every catalogued expression family in FR-014-AC-2 is generated; every refused
item is absent from the source and
carries its typed reason; a descriptor unequal to its IR bound is refused, and
one naming a different law, a different mode, or a different catalogued
operation, over equal bounds is generated only as `caller_declared`, while a
descriptor agreeing on identity, law and mode over a node that passes every
check is `ir_confirmed`;
bytes are identical across runs and orderings; all
three executions agree on every vector; the generated crate compiles with
`publish = false` and contains no charge literal; every exact-scalar corpus node
derives to its declared descriptor and generates `ir_confirmed`, and every
node with no derivable descriptor is refused with its typed
`ClaimDerivationRefusal`.

Each direct temporal formula, temporal fairness and case request has one
refused claim with its requested id, the causative unsupported id and tag
when IR lowering supplies them, and no oracle symbol. A lowered case root is
refused as unsupported at scalar shape checking. Derivation and routed Kani
retain typed outcomes without a harness; the supported sibling's claim and
source are unchanged.

The six attempted text-admission conversion nodes remain refused by Contract
IR. Their refusal is evidence of the checked-package boundary, not evidence
that a caller `TextPayload` was admitted or proved.

For the bounded-parameter and FSL-shaped steps:

- Step 7: `a + b` generates `ir_confirmed` with checked bounds `[0, 29]`,
  `[0, 9]`, `[10, 20]`, derives the descriptor over `[0, 29]`, and the
  descriptor over `[0, 9]` is `BoundMismatch` against `[0, 29]`.
- Step 8: the attached node's result bound is `[0, 29]`; with none attached
  the node is `AmbiguousBound`, in generation and derivation.
- Step 9: both are `MissingBound` naming Integer and `integer_range`.
- Step 10: each generates, derives the same descriptor, and records its
  operand bounds after the result bound.
- Step 11: `a + p`, `p + p` and `a + p` over a scalar result are
  `RequiresBound` naming Integer in generation and derivation; `a + 1`
  generates.
- Step 12: `x + 1` generates with checked bounds `[0, 10]` then `[0, 9]` and
  derives the descriptor over `[0, 10]`.
- Step 13: `x + y` checks `[10, 29]`, `[0, 9]`, `[10, 20]` and derives over
  `[10, 29]`; the descriptor over `[0, 9]` is `BoundMismatch` against
  `[10, 29]`; `-z` checks `[-9, 0]` then `[0, 9]`; only the one-reference
  narrow-identity conversion narrows.
- Steps 14 to 16: each is `RequiresBound` naming Integer, in generation and
  derivation.
- Step 17: `OperandTypeMismatch` at position 1, expected `integer`, found
  `text`, in generation and derivation.
- Step 18: `AmbiguousBound` naming Integer, in generation and derivation.
- Step 19: both `MissingBound` naming Integer and `integer_range`, in
  generation and derivation.
- Step 20: `x + 2` is `AmbiguousBound` naming Integer in generation and
  derivation; `x + 1` generates.
- Step 20a: the outer operations derive and generate `ir_confirmed`. Their
  inferred operand intervals by position are `[1, 10]`, `[1, 1]`;
  `[1, 10]`; and `[1, 9]`, `[-1, -1]`, respectively. No inferred interval is
  entered as a checked bound node, and each outer descriptor is checked
  against only its outer result bound. The edge singletons are `[0, 0]` and
  `[-9223372036854775808, -9223372036854775808]` without overflow or
  endpoint truncation.
- Step 20b: each plain-Integer parameter is `RequiresBound` naming Integer.
  The raw inner add's operand interval follows its independently bounded
  leaves, even though the separate narrow has a smaller bound; requesting
  that mixed-consumer inner node alone is `AmbiguousBound` as in step 20.
  A wrong-kind literal is `OperandTypeMismatch` naming outer argument position
  and literal kind; an unsupported nested operation is `OperandUnsupported`
  naming outer argument position and operation identity. Malformed literal or
  reference, missing node, or cycle refuses at IR admission or lowering, or
  yields `InvalidBody` naming the offending node at the inference seam. The
  three ceiling crossings are `OperandRangeLimitExceeded` naming node, kind,
  limit and consumed amount. None emits an oracle, and the supported sibling
  is byte-identical to its separate request.

Integer arithmetic, rational arithmetic and ordering (including decimal
ordering) oracles are checked against direct runtime execution only. Agreement
with the FSL value authority is outside CG's boundary (FR-014-AC-47) and owned
by filament-integration IR-842.

## Boolean connectives, comparisons and source maps

1. Build a `CheckedPackageV2` with one node for each of Boolean `and`, `or`, `not`, `implies`, `eq`
   and `ne` and integer `eq`, `ne`, `lt`, `le`, `gt` and `ge` over bounded operands. Derive and
   generate every node and read each oracle's runtime call. Every node derives, every oracle is
   `ir_confirmed`, each connective calls `evaluate_boolean` or `evaluate_boolean_short_circuit`, and
   each `eq`/`ne` calls `check_equality` and `CheckedEquality::evaluate`, each returning
   `Outcome<bool>` (FR-014-AC-35). Compile the crate against the runtime alone and run each oracle
   over the bounded domain beside direct runtime execution. Outcomes, charges and counters agree on
   every input (FR-014-AC-37). No comparison with the FSL value authority runs here: it is outside
   CG's boundary (CG may use only the `fsl-replay` facade and `fsl-package`, which has no evaluator, FSL arch-lint T12-A), owned by
   filament-integration IR-842, and FR-014-AC-47 keeps CG's artifacts from claiming it.
2. Generate an oracle over an `implies` node and read its source map. It declares the consequent
   count, one evaluation-entry probe on the function-entry line outside every consequent region and
   one entry-token probe inside each consequent's region; dropping or duplicating a region leaves the
   declared count unchanged (FR-014-AC-36).
3. From a FSL-emitted, strict-reader-admitted V2 state-clause package, select a clause whose
   `filament.op.state.clause` body's third argument references a separate Boolean expression node.
   Request the clause node id and assert that its descriptor and generated `ir_confirmed`
   `Outcome<bool>` oracle evaluate the referenced expression, while the claim and oracle retain
   the clause node id rather than the expression node id. Exercise current and `pre(...)` field
   reads at both declared range endpoints. In a separate admitted inline-condition fixture,
   assert the same clause identity rule. A request for the state node as an independent scalar
   claim remains refused, and a condition containing an operand outside FR-014-AC-10's
   supported forms is refused without an oracle (FR-014-AC-38, FR-014-AC-7 and AC-10).

## Checked literal narrowing in a V2 clause (IR-917)

1. Author FSL source with a bounded `amount` parameter and a clause comparison
   against literal `0` that the checker lowers as a literal reference wrapped by
   `filament.op.numeric.narrow`. Use FSL's public emitter and Contract IR's strict
   reader; inspect the admitted conversion's `type_argument`, sole literal
   reference and target integer range. Select the clause identity through public
   CG and require an `ir_confirmed` generated oracle. Against independent
   direct-owner evaluation of the same clause arithmetic with that integer,
   compare the mathematical value, full outcome, ordered charges and consumed
   counters. The wrapper adds no
   charge or duplicate evaluation (FR-014-AC-54).
2. Exercise missing target, missing operand, out-of-range literal, nonliteral
   operand and unparseable literal independently. Present each malformed
   package to Contract IR's strict reader first. Where the reader rejects it,
   require its typed refusal; no admitted package or CG generation exists, so
   make no sibling-oracle assertion. For a malformed shape that the reader
   admits, or that only CG's private defensive seam can receive, require a
   typed per-item refusal and no oracle for that item beside a generated
   sibling whose bytes remain unchanged. Include another `convert` identity
   in the applicable admitted or defensive-seam control to show that literal
   narrowing does not grant it support (FR-014-AC-54).

## Lowering byte-ceiling failure (IR-547)

1. Build a package whose lowered contract package for the call's requested nodes is longer than its
   checked package, read it under a byte ceiling that admits the checked package and is one byte
   below the canonical length of that lowered contract package, and request every node. Every item
   is refused `LoweringByteLimitExceeded` with `limit` equal to that ceiling and one shared
   `consumed`, none is `LoweringWorkExhausted`, and no function is generated (FR-014-AC-40).
2. In the scalar module's `#[cfg(test)]` seam, hand the module's `Failed` arm a
   `Failed { limit_kind: Bytes }` record and read `LoweringByteLimitExceeded` with the record's
   `limit` and `consumed`. The per-node case of Contract IR FR-038-AC-95 is not reachable
   through the public API (FR-014-AC-40).
3. Lower a package past the 65,536-unit work ceiling and read `LoweringWorkExhausted` with its
   ceiling and counter (FR-014-AC-41, with FR-014-AC-15). In the same seam, hand the scalar
   `Failed` arm a hand-built record for each of `nodes`, `edges`, `occurrences` and
   `diagnostics`; each is `LoweringLimitUnrecognised` with `limit_kind` the snake_case name and the
   record's `limit` and `consumed`, with no panic and never `LoweringWorkExhausted`
   (FR-014-AC-41).
4. Take the non-test code of `src/oracle/scalar/mod.rs`, `src/oracle/scalar/derive.rs`, `src/oracle/scalar/lower.rs` and `src/oracle/scalar/render.rs`, `src/oracle/equality/mod.rs` and
   `src/oracle/function/mod.rs` with `non_test_code` and `comments_stripped`, find no
   `CheckedPackageLimit` and no `.limit_kind` access, `limit_kind` named only in the
   unrecognised-kind refusal and its conversion, and across the scalar files exactly one `Failed` arm in `src/oracle/scalar/lower.rs` that binds
   nothing and calls `classify_lowering_failure` (FR-014-AC-42).

## Panic-free source scan

1. Source-level scan (FR-014-AC-39). Read the `src/lib.rs` of every crate any step of this
   test case generates (all sections above) and the non-test text of `src/oracle/scalar/mod.rs`, `src/oracle/scalar/derive.rs`, `src/oracle/scalar/lower.rs` and `src/oracle/scalar/render.rs`
   (comments and every `#[cfg(test)]` item removed wherever the item sits, string literals kept),
   and assert zero panic tokens as FR-014-AC-39 defines them: `unwrap`, `expect`,
   `unwrap_unchecked`, `unwrap_err`, `expect_err`, `unwrap_err_unchecked`, `panic_any` and
   `resume_unwind` however written (including `Option::unwrap` and `.unwrap ()`), the macros
   `panic`, `unreachable`, `todo`, `unimplemented`, `assert`, `assert_eq`, `assert_ne`,
   `debug_assert`, `debug_assert_eq` and `debug_assert_ne` in any delimiter form, and `abort`
   anywhere but as a method call. Run the scan over hand-written snippets of each spelling to show it
   names each, and over a source with an earlier mention of the attribute to show it cuts
   nothing early.

## V2 clause integer literal construction

This subsection verifies [FR-014](../functional/FR-014-exact-scalar-oracles.md)'s
FR-014-AC-57. These controls are planned until implemented; this spec change
claims no executed coverage or Kani result.

1. Through public CG generation over strict-reader-admitted V2 clause packages,
   exercise canonical integer leaves at signed-i64 MIN and MAX,
   -1, 0, 1, and multiple other ordinary positive and negative constants.
   Confirm that each generated leaf uses the public kernel `Integer::from(i64)`
   constructor with a compile-safe explicitly typed i64 value. Eligibility is
   exactly successful parsing of the complete spelling as i64 followed by an
   identical canonical display round trip; vary the supported clause and
   operation context without changing this decision. Private renderer checks
   alone do not establish public-generation behavior. Use authentic FSL-emitted
   fixtures where its source checker admits the literal value and shape;
   separately identify controls admitted through the owner's public candidate
   and reader APIs with a producer-assigned structural ID. The latter establish CG
   behavior for reader-admitted inputs, not FSL source emission of those values.
2. Exercise i64 MIN-1 and MAX+1, i128 MIN and MAX, and exact integers beyond i128.
   A FSL source-checker refusal before CG does not test CG's fallback; use
   separately identified candidate/reader-admitted general literal controls for
   values outside that source route's frontier. Their leaves retain the original
   runtime arbitrary-precision canonical parse
   and typed `InvalidConstant` mapping. Separately exercise an admitted canonical
   i64-MIN leaf and a negate application over the positive literal
   `9223372036854775808`: only the former uses the primitive constructor; the
   latter retains its positive parsed child and the same owner negate call.
   No expression folding or conversion of the child's domain is permitted.
3. Keep owner-reader refusals, including malformed-bound controls, distinct
   from admitted general integer leaves. Mutate a literal body while keeping
   its valid producer-assigned structural key, then compare the changed body
   with the expected admitted source body or checked shape at the authority
   boundary; detect the mismatch without claiming a stale-key reader refusal.
   Preserve each applicable reader refusal without adding a new reader or CG
   refusal. For any
   general leaf admitted with an ineligible spelling, including `+1`, `01`,
   `-0`, surrounding whitespace or invalid digits where the owner reader
   admits them, assert that public CG retains the original runtime canonical
   parse and typed `InvalidConstant` failure mapping, never `Integer::from(i64)`
   or spelling normalization. Exercise the defensive private rendering seam
   separately with the same fallback expectation. Do not describe a
   reader-refused package as admitted, or a candidate/reader-admitted general
   literal control as a FSL source-emission fixture.
4. Compare generated oracles with direct owner evaluation whose operands are
   independently prepared through public canonical parsing, without reusing
   the constructor-selection helper. Include all supported integer comparisons
   with true and false results, strict-LT boundary and reversed-operand cases,
   and add, subtract, multiply and negate. Include result-domain refusal and
   genuine arithmetic beyond i128, without clipping the values or declared
   domains to i64. Compare complete outcomes and typed stops, ordered admitted
   charges and every consumed counter. Deny every charge in turn at its exact
   boundary and compare the full incomplete record, admitted prefix and
   counters, including zero limits and integer-bit, work and result-retain
   denials. Preserve stopped-child propagation and skipped-branch laziness.
5. Reuse this test case's existing determinism, provenance and source-map
   checks for the new output, preserving checked clause/node identities,
   mathematical values, expression structure and owner calls. Regenerate the
   original V2 parameter-precondition control through public CG under
   [TC-025](../../kani/matrix/TC-025-bounded-kani-obligations.md): its full 0..1000
   domain, single symbolic draw, strict comparison, assertions, completion
   cover, solver, unwind 8, time limit and 16 GiB ceiling remain unchanged.
   The embedded oracle equals the newly emitted public clause oracle under
   the existing FR-015-AC-20/40 contract. New generated coordinates and artifact
   identities use their existing owners; do not assert unchanged source bytes.
   Run the unchanged real proof and
   required controls only under their separately authorized qualification;
   frontend compilation and native agreement are not Kani verification.

Expected result: constructor choice changes only the eligible literal's
construction route. Mathematical values, identities, tree structure, owner
operations, domains, metering at every prefix, typed stops, evaluation order,
laziness and full arbitrary-precision fallback remain as specified. The separate
scalar-bound emitter and kernel canonical parsing are outside this change.

## Genuine emitted carried operands and IEEE calls (IR-1401, planned)

This extension verifies FR-014-AC-66 through FR-014-AC-69. It supplies native
CG-to-owner agreement evidence; filament-integration IR-842 retains ownership of
agreement with the FSL value authority.

1. Through the public FSL facade, emit a carried-source quantity conversion
   (TC-187 U01 by reference), `a = b` over IEEE operands, and all three
   `filament::value::ieee::*` comparison intrinsics. Pass the emitted bytes unchanged
   to Contract IR's strict reader. Select actual admitted node identities and
   derive their descriptors; do not substitute hand-built packages for these
   source-emission controls. Record the existing carried-operand type mismatch
   and IEEE call-form mismatch as failing generation assertions on the preceding
   lowerer, then require those same assertions to pass after implementation.
2. Generate the native oracle crate and execute it with independently prepared
   owner values. Assert the conversion's mathematical value, identified unit
   and carried metadata where applicable. Assert true and false IEEE outcomes,
   including positive/negative zero and NaN inputs chosen under the owner's
   numeric-equality, total-order and bit-identity contract. Compare complete
   owner outcomes, ordered admitted charges and consumed counters, including
   a charge-denial case; retain the existing exact/carried target rounding,
   domain, loss and typed-stop checks of AC-62 through AC-65.
3. Exercise wrong arity, operand/result type, operation identity, law and mode,
   unitless quantity literal, unsupported form and noncatalogued call controls
   at the boundary their owner admits. Assert strict-reader refusals before CG
   separately from admitted typed CG refusals and unchanged supported siblings.
   A same-lowering-shape descriptor identity, law or mode mismatch retains
   FR-014-AC-12 and FR-038-AC-3: where the existing policy permits generation,
   assert `CallerDeclared` provenance and no `ir_confirmed` claim instead of
   introducing a new no-oracle policy. Retain admitted binary-form IEEE fixtures
   with the catalogued call body.
   Do not widen quantity operand acceptance to unrelated scalar families.
4. Place genuine-source regression tests in a module of the existing `it`
   integration binary. Bind runnable tests to the new criterion IDs and inspect
   the computed matrix. Do not use spec-text presence assertions, copied owner
   catalogs, semantic carrier mirrors or proof execution as native evidence.

Expected result: both genuine producer forms generate and execute with the
owner operation's value, identity, rounding, NaN and budget behavior. Unrelated
forms retain their prior refusal boundaries. Until those tests run, this
section records planned qualification and grants no execution credit.

## IEEE square root and fused multiply-add (IR-1502)

This extension verifies FR-014-AC-72 through FR-014-AC-80. It supplies native
CG-to-owner agreement evidence only; the Kani row for these identities is
FR-053 and TC-067, and agreement with the FSL value authority stays with
filament-integration IR-842.

1. Through the public FSL facade, emit `filament::value::ieee::sqrt` and `fma`
   calls at `Float32[r]` and `Float64[r]`, pass the bytes unchanged to Contract
   IR's strict reader, select the actual admitted node ids and derive their
   items. Assert each item is derived and `ir_confirmed`, and that each
   identity round-trips identity, descriptor, identity (AC-72..74). A red run
   of this step on the preceding code is recorded in the PR; it is not a
   test assertion.
2. Compile the generated crate and call each oracle with independently
   prepared `IeeeValue` operands and `Meter`s. Compare the complete owner
   outcome, flags, ordered admitted charges and consumed counters against a
   direct `evaluate_ieee` call, including a charge-denial case at every
   next-charge boundary (AC-75, AC-76). Vectors:
   - `float32` `sqrt(2.0)` (`0x40000000`): `nearest-even` is `0x3FB504F3`,
     `toward-positive` is `0x3FB504F4`; `sqrt(4.0)` is `2.0` exactly;
     `sqrt(-1.0)` and a NaN operand follow the owner's invalid and NaN outcome.
   - `float64` `sqrt(2.0)` (`0x4000000000000000`): `nearest-even` is
     `0x3FF6A09E667F3BCD`; `toward-negative` and `toward-zero` are
     `0x3FF6A09E667F3BCC`.
   - `float32` `fma(0x3F800001, 0x3F800001, 0xBF800002)` under `nearest-even` is
     `0x28800000` (2^-46); a multiply-then-add oracle yields `0x00000000`.
   - `float64` `fma(0x3FF0000000000001, 0x3FF0000000000001, 0xBFF0000000000002)`
     under `nearest-even` is `0x3970000000000000` (2^-104); multiply-then-add
     yields `0x0000000000000000`.
   - `fma(2.0, 3.0, 1.0)` is `7.0` at both widths (`0x40E00000`,
     `0x401C000000000000`); an oracle that swaps the addend and a factor yields `5.0`.
3. Call the `float64` oracles with a `float32` `IeeeValue` and the reverse.
   Assert the generated oracle's `OracleStop::OperandWidth` stop occurs before any charge with every consumed counter
   unchanged (AC-77).
4. Present an admitted node whose mode differs from the rounding bound, and
   nodes with a missing, repeated and unreadable `float_rounding` bound. Assert
   `mode_not_derivable` and the `add`-equivalent bound refusals (AC-78). At CG's defensive seam, present a `sqrt` or
   `fma` descriptor against nodes with the wrong semantic form (an `add` `binary` node), the wrong body operator, the wrong
   operand count, a different width or non-float operand, and a wrong result
   type; assert `FormMismatch`, `BodyMismatch`, `OperandTypeMismatch` or `ResultTypeMismatch`
   (AC-79). The strict reader's own refusals of wrong arity, cross-width and
   non-float operands and a wrong `fma` result family are tested at the
   Contract IR boundary and not claimed here. Assert `from_exact`,
   `to_rational` and both `negate` identities remain `OperationNotDerivable`
   (AC-80).
5. Mutation controls, each of which must fail the named step:
   (a) remove the `sqrt`/`fma` arms from derivation's identity match: step 1 fails;
   (b) render `fma` as a multiply then an add in the generated oracle: the
   `0x28800000` and `0x3970000000000000` vectors of step 2 fail;
   (c) swap the second and third `fma` call arguments in the renderer: the
   `7.0` vector fails;
   (d) ignore the descriptor rounding in the renderer: the `float32`
   `0x3FB504F4` vector and the `float64` `0x3FF6A09E667F3BCC` vector fail;
   (e) drop the rendered `expect_width` prelude for `sqrt` and `fma`: the
   step 3 call passing a `float32` value to the `float64` oracle no longer
   stops before any charge and fails;
   (f) reuse `add`'s binary shape for the call form: step 1's genuine FSL
   source is refused and fails.
6. Bind runnable tests to FR-014-AC-72 through FR-014-AC-80 in the existing
   `it` binary and inspect the computed matrix. Do not use spec-text
   assertions or a copied owner catalog.

Expected result: the four identities derive, generate and agree with the owner;
unrelated identities keep their refusals. The tests are `tests/it/ieee_sqrt_fma.rs` and
the sqrt/fma controls of `src/oracle/scalar/derive/tests.rs`.

## Integer remainder derivation (IR-854)

This extension verifies FR-014-AC-81. It supplies CG-to-owner agreement evidence
only; the Kani row for `rem` is FR-057 and TC-071. Its tests are
`remainder_derives_each_law_and_the_generated_oracle_equals_the_owner_over_the_grid`,
`remainder_inferred_interval_and_explicit_result_refusal` (`tests/it/integer_division_bounds.rs`) and
`tc_024_a_remainder_without_exactly_one_law_is_not_derivable` plus the identity, descriptor and
refused-list controls of `src/oracle/scalar/derive/tests.rs`.

1. Through the public FSL facade, emit `x rem y` under each of the truncating,
   floor and Euclidean `integer_division` selections over finite operand
   bounds, admit the bytes through Contract IR's strict reader, and derive the
   node. Assert a derived, `ir_confirmed` remainder descriptor carrying the
   selected profile, and the identity round-trip.
2. With no result bound, assert the inferred interval `[0, max(B - 1, 0)]`
   (Euclidean) or `[-max(B - 1, 0), max(B - 1, 0)]` (truncating, floor), with
   only real operand-bound ids in `checked_bounds`. Present a node with no law
   and one with two laws and assert `LawNotDerivable`.
3. Compile the generated crate and evaluate the oracle over the FR-014-AC-81
   grid, comparing outcome kind, value and refusal member with direct
   filament-exact `divide(.., DivisionMember::Remainder, ..)` evaluation,
   including a zero divisor and `i64::MIN rem -1`.
4. Mutation controls: render `rem` as `modulo`, and with
   `DivisionMember::Quotient`; each must fail step 3. Assert that
   `filament.op.integer.rem` is no longer in the refused-identity list and that
   every other refused identity keeps its refusal.

## FR-014-AC-82 value_validity record is not a use (QSL-2868)

This extension verifies FR-014-AC-82.

1. Generate and derive `x + 1` over `x: Int[0, 9]` into `Int[0, 10]` as FSL emits it, with the `value_validity` record and the narrowing conversion as the only consumers. The item derives and generates with the narrow's bound.
2. Relabel that record as a `verification_claim` over the same application. Derivation refuses `AmbiguousBound`.
