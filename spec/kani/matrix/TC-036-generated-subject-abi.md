---
id: TC-036
title: "Verify the generated harness subject ABI"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-025
    type: verifies
---
# TC-036: Verify the generated harness subject ABI

## Description

Verify that a harness's physical bindings follow row-specific expansion of its identity's
ascending logical `arguments` order, that
each binding names its parameter node id and declared domain, that each family's argument has its
stated Rust type and reaches the oracle without loss, and that unbounded and frame obligations
yield no harness.

## Test Procedure

1. For a precondition, a postcondition, an invariant and a scalar-claim harness, read the emitted
   `kani::any()` bindings in source order with `syn` and compare them with the persisted
   physical schema expanded from the identity's logical `arguments`. Boolean/integer expansion
   remains one binding per argument.
2. Read every binding of each identity.
3. Generate a harness over one Boolean and one bounded-integer argument. Run its oracle with the
   integer argument at `i64::MIN`, `-1`, `0`, `1` and `i64::MAX` through the generated widening.
4. Request an obligation whose argument domain has no declared finite bound.
5. Request a frame obligation.
6. Request an obligation whose function has a parameter no binding covers, and one whose binding
   names no parameter.
7. Request an obligation over an argument of each family that has no row in FR-025's Rust-type
   table, retaining the planned Rational row's explicit scope and prerequisite failures.
8. Generate a harness over a state-reading obligation and read the subject call and the pre-state
   copy with `syn`.

9. For composite leaf bindings (PARTIAL, IR-806 PR-2), use
   [TC-048](../../replay/matrix/TC-048-composite-parity-replay-binding.md)
   to check original-node/path/domain/draw ordering and missing/duplicate/conflicting leaf refusals
   with no harness (FR-025-AC-9).

10. For the planned [FR-046](../functional/FR-046-rational-function-predicate-harnesses.md)
    Rational row, select two real function parameters whose declared order differs from ascending
    parameter order. Inspect ascending logical argument order and exactly two physical I64 draws
    per parameter, numerator then denominator, preserving original identities and component domains.
    Reconstruct with owner `Rational::new` and exact accessor roundtrip, including zero `0/1`,
    negative and fractional values. Retain exact source domains, not a denominator-one subset.
    Decode actual retained playback using the planned
    [TC-060](./TC-060-rational-function-predicate-harnesses.md) component/schema, byte/value-count,
    canonicality and public typed replay controls. Request missing, duplicate, foreign,
    role-swapped and domain-conflicting component schemas; no invented parameter may replace
    either component. Keep all legacy Boolean/integer controls unchanged.
11. For the scalar V2 postcondition result path, select an admitted FSL operation anchor
    and compare its complete `model_operations(context, 65_536)` signature with the clause's
    `self`, optional `result` and ordered parameter binders. Exercise a work-limit refusal and
    an unavailable or mismatched signature, retaining the IR read refusal's fields.
12. Select admitted scalar postconditions for a Boolean result, a bounded Integer result, no
    result, an unbounded result and an Integer range beyond signed-i64 capacity. Inspect the
    generated subject return type, parameter draws and call arguments; keep the existing
    supported collection result path as a separate control.
13. For a bounded Integer result, compare the value returned by the subject with the value
    passed to the clause oracle. Check an in-domain value and a produced out-of-domain value,
    and inspect the order of the result-domain assertion, clause assertion and final cover. For
    a Boolean result, check `true` and `false` subject returns against the exact oracle-bound
    Boolean; change only that oracle argument to its opposite as a negative control.
14. For the planned [FR-049](../functional/FR-049-enum-scalar-harnesses.md) enum row, generate a
    comparison over an enum operand and read its persisted identity: assert exactly one `i64`
    physical binding grouped to the original parameter with declaration, ordered member list and
    index bounds. Decode retained playback with the existing I64 width, byte and comment checks and
    caps; assert an in-range index replays as the declaration's member at that position, and an
    out-of-range, missing, duplicate or foreign binding refuses with a typed reason and no replay.
    Re-run the Boolean and integer controls unchanged.
15. For the planned [FR-051](../functional/FR-051-decimal-scalar-harnesses.md) decimal row, generate a
    decimal operation and read its persisted identity: assert exactly two `i64` bindings,
    coefficient then scale, grouped to the original parameter with its `decimal_range` domain.
    Decode retained playback with the existing I64 checks and caps; assert a valid pair submits one
    unnormalized `WitnessValue::Decimal`, and a missing, duplicate, foreign, role-swapped, negative
    scale, out-of-domain or over-limit entry refuses with a typed reason and no replay.
16. For the planned [FR-052](../functional/FR-052-text-scalar-harnesses.md) text row, generate a
    text comparison and read its persisted identity: assert the byte-length binding then the packed
    payload words, grouped to the original parameter with its `text_bounds` domain and capacity.
    Decode retained playback with the existing I64 checks and caps; assert a valid payload submits
    one `WitnessValue::Text`, and a missing, duplicate, foreign, role-swapped, over-length,
    nonzero-padding, invalid-UTF-8, out-of-domain or over-limit entry refuses with a typed reason
    and no replay.
17. For the planned [FR-053](../functional/FR-053-float-scalar-harnesses.md) float row, generate a
    float operation and read its persisted identity: assert one `i64` bit-pattern binding per
    operand, grouped to the original parameter with its width and any `float_rounding` pin.
    Decode retained playback with the existing I64 checks and caps; assert a valid pattern
    (including a negative `float64` `i64`, a negative zero and a signaling NaN) submits one
    `WitnessValue::Float32` or `Float64` with the exact bits, and a missing, duplicate, foreign,
    role-swapped, width-conflicting, out-of-range `float32` or over-limit entry refuses with a
    typed reason and no replay.
18. For the planned [FR-050](../functional/FR-050-quantity-scalar-harnesses.md) quantity row, generate
    a quantity operation over a `convert` of a carried leaf for each of an `Int[..]`, a `Decimal[..]`
    and a `Rational[..]` carrier and read its persisted identity: assert the carrier's ordered `i64`
    bindings (one; coefficient then scale; numerator then denominator), grouped to the leaf
    parameter with its carrier domain, and no binding for the converted operand. Decode retained
    playback with the existing I64 checks and caps; assert a valid tuple submits one owner carried
    quantity per leaf, and a missing, duplicate, foreign, role-swapped, out-of-domain, noncanonical
    Rational or over-limit entry refuses with a typed reason and no replay. Declare a leaf whose
    component endpoint exceeds `i64` and assert `unsupported` retaining the endpoint with no
    harness.

## Expected Results

1. Physical binding order equals row-specific expansion of the identity's ascending logical
   argument order. Boolean/integer binding order stays unchanged (FR-025-AC-1).
2. Every binding carries a parameter node id and a declared domain (FR-025-AC-2).
3. The Boolean argument is a `bool`, and the integer argument is an `i64`. Each integer value
   reaches the oracle as an `rt::Integer` equal to its mathematical value (FR-025-AC-3).
4. No harness is emitted, and no machine-range assumption appears (FR-025-AC-4).
5. The frame obligation is accounted `unsupported` with a typed reason, and no harness is emitted
   (FR-025-AC-5).
6. Both requests are refused with a typed reason and no harness (FR-025-AC-6).
7. Every family outside an applicable row, including Rational outside the scoped planned row or
   lacking its lossless decoding/replay prerequisites, is accounted `unsupported` with a typed
   family/capability reason and no harness (FR-025-AC-7).
8. Each state value is passed as `&mut` to a harness-owned value, a copy is taken before the call,
   the pre-state assertion reads the copy and the post-state assertion reads the value after the
   call (FR-025-AC-8).

9. Original composite leaf bindings and literal singleton identity/value satisfy FR-025-AC-9;
   TC-048 defines the reconstruction scenario, with no fabricated machine composite argument.

10. One original Rational parameter retains both uniquely identified physical bindings, original
    bounds and explicit component roles. Lossless decoding respects the physical byte/value-count
    limits before reconstructing one canonical owner Rational and submitting one typed witness
    value per parameter. Malformed schema/entries and noncanonical pairs refuse with typed causes
    and no replayed failure; legacy values/order remain unchanged (FR-025-AC-10).
11. The complete admitted signature is read under the fixed per-read provision and matched to
    the binder order. Failed or partial reads and mismatches produce typed no-harness refusals;
    an IR read refusal retains code, context, work and limit (FR-025-AC-11).
12. Boolean, bounded Integer and absent results produce `bool`, `i64` and `()` subject returns,
    respectively. Unsupported result domains refuse; no result is drawn, recorded as a parameter
    or passed as a subject argument. Collection result support is unchanged (FR-025-AC-12).
13. The returned Integer reaches the oracle unchanged after lossless widening. An out-of-domain
    return fails an assertion after the subject call, without an assumption hiding it; the clause
    assertion and final cover follow. For both Boolean returns, the oracle-bound value equals
    the subject-returned `bool`; the opposite-value control fails this identity check
    (FR-025-AC-13).
14. One enum operand has exactly one grouped `i64` binding with declaration, members and bounds;
    an in-range index replays as the member at that position, and each out-of-range, missing,
    duplicate or foreign binding refuses with no replay; Boolean and integer controls are
    unchanged (FR-025-AC-14).
15. One decimal operand has two grouped `i64` bindings (coefficient, scale) with its domain; a valid
    pair replays as one unnormalized Decimal, and each malformed or out-of-domain case refuses with
    no replay (FR-025-AC-15).
16. One text operand has its length binding and payload words grouped with its domain and capacity;
    a valid payload replays as one Text, and each malformed or out-of-domain case refuses with no
    replay (FR-025-AC-16).
17. One float operand has one grouped `i64` bit-pattern binding; a valid pattern replays as one
    Float32 or Float64 with exact bits, and each malformed or out-of-range case refuses with no
    replay (FR-025-AC-17).
18. One carried-quantity leaf has its carrier's ordered `i64` bindings grouped with its domain and
    fixed source unit; a valid tuple replays as one owner carried quantity per leaf, each
    malformed or out-of-domain case refuses with no replay, and an endpoint beyond `i64` is
    `unsupported` with no harness (FR-025-AC-18).
19. One arity-0 union operand of a `case` scrutinee has one grouped `i64` binding with its
    declaration, ordered member list and index bounds `0..member_count`; a valid index replays as the member
    at that declared position, and each out-of-range, missing, duplicate or foreign binding refuses with a
    typed reason and no replay (FR-025-AC-19, PARTIAL, IR-1447: linked i64 union drawing and B playback are exercised. The separate malformed-playback fixture matrix remains open).
20. For a payload union input, assert the fixed selector-then-member-then-component layout against
    the sealed identity and generated `kani::any` source in logical argument identifier order.
    Verify active declared-domain assumptions, inactive canonical values, exact-count positional
    playback and reconstruction of every component. Missing/extra count, incompatible primitive,
    invalid tag, active out-of-domain and noncanonical inactive playback refuse with no replay.
    A same-type, same-domain value permutation is positional and is not claimed detectable by raw
    playback. Producer-side reorder/duplicate/foreign identifier and source binding controls are
    checked before sealing; a modified identity, record or source fails the private seal gate before
    decoding. Also exercise missing/detached/wrong-arity metadata and byte-identical old nullary
    identity/source/playback (FR-025-AC-22).
21. For a linked postcondition result union, verify that the returned tagged value is the scrutinee,
    is not drawn, and stays distinct from the independent case expectation. A changed returned tag or
     payload falsifies the clause, and a wrong result declaration or component is refused (FR-025-AC-23).
21. PARTIAL (IR-1677). For each direct enum input position of FR-015-AC-189, construct the Rust subject argument from the selected rank and map, then observe each produced enum result or selected direct field through the same map. Use an asymmetric declaration where FSL declaration order, exported map order and Rust source order differ. A changed mapping, invalid rank and missing or foreign binding refuse or falsify at their typed boundary; a swapped adapter fails; the exact retained view rejects replay against an equal declaration and rank bounds with a different map. No result draw or range assumption is present (FR-025-AC-20).

## Status

Steps 20–21 have executed evidence for the sealed Codegen decoder and linked Rust subject (IR-1682).

- Step 20 covers the authenticated draw order, payload domain checks, canonical inactive values,
  positional decode and nullary compatibility. Same-type, same-domain swaps are interpreted by
  slot. Producer source-binding preflight passed in `r21435`, and the unbounded-payload case-node
  refusal passed in `r21437`.
- Step 21 covers the actual tagged return from one linked call and its separate checked
  expectation. `r21431` passed 6/6 focused controls at `765a4f04`. Installed Kani verified the
  healthy subject with its cover satisfied and falsified the source mutant in the witness phase.
  The sealed Codegen decoder reconstructed input `A(7)`, and the same linked Rust mutant returned
  `A(8)` on replay. The imported-predicate regression `r21443` passed 3/3, including installed
  Verified and Falsified outcomes. The `StateClauseReplay` adapter still refuses operations with
  parameters or a declared result.

The other steps retain their separate planned or partial status. The former step 1 order equality
was asserted only for the precondition, postcondition and invariant
harnesses of the retired V1 `BoundClause` arm (`tests/it/kani_argument_order.rs`, removed under IR-348);
the ascending check and the scalar-claim harness remain unbacked. Steps 2 and 6 are planned,
because `ObligationBinding` carries no parameter node id at this revision. Steps 3 to 5, 7 and 8 are
planned. Step 9 is planned (IR-806) and has no executable coverage.

Step 10 and the Rational extensions of steps 1, 2 and 7 are planned (IR-258), with
no executable binder, decoder/grouping implementation or actual backend/replay credit yet.
The planned row does not retrospectively qualify the existing legacy ABI controls.

Steps 11 to 13 are planned until IR-948 lands. IR-1289 currently refuses a scalar V2 clause
postcondition with a declared result, including when the clause body does not read that result;
the supported collection result path is separate. No generated scalar return, produced-result
domain assertion or `model_operations` binder-mapping evidence is credited yet.
