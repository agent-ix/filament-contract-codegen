---
id: FR-038
title: "Use one typed operator catalog for admitted V2 generation"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-031
    type: references
  - target: ix://agent-ix/filament-contract-codegen/AD-004
    type: references
---
# FR-038: Use one typed operator catalog for admitted V2 generation

## Description

When a V2 oracle or Kani generator selects an operation from an IR-admitted
checked-package claim, Contract Codegen shall resolve its catalogued identity
through one internal, closed typed operator source. That source shall describe
the operation family, operand arity and order, result kind, and applicable
rendering metadata without becoming an authority for IR admission or inventing
an identity absent from the upstream verification catalog. Each consumer shall
select only the operations it can render and shall retain its existing typed
  refusal or unsupported disposition for an admitted but unrenderable operation.
  For caller-supplied exact-scalar descriptors, it shall preserve
  [FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md)'s distinct
  generated, `caller_declared` and typed-refused outcomes.

## Behavior

- The typed source shall cover the identities implemented by the V2
  exact-scalar oracle, including its family-specific rounding and comparison
  distinctions. [FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md)
  additionally specifies derivation of integer `eq/ne` and Boolean
  `and/or/not/implies/eq/ne`; these are not implemented by the current
  `ExactScalarOperation` set.
- When those FR-014 scalar variants are implemented, the scalar emitter shall
  select them through this same typed source.
- The scalar Kani projection shall select only integer add, subtract,
  multiply and negate. The state/frame Kani projection shall select only
  integer `lt`, `le`, `gt`, `ge`, `eq` and `ne`.
- For a shared identity, the V2 consumers shall take identity, family, arity,
  operand order and applicable rendering selection from the same typed entry.
  The oracle shall continue to check the checked node's own identity, law and
  mode against its descriptor to determine operation provenance. A valid
  caller-supplied descriptor with a present but disagreeing identity, law or
  mode shall still generate the descriptor-named oracle as `caller_declared`
  with a typed blocked item. A missing node identity shall retain its typed
  refusal. An unknown derivation identity, an invalid operand shape or an
  operation unsupported by a Kani projection shall retain that consumer's
  specified refusal or unsupported outcome, never a default operation.
- Bounded-integer Kani harnesses for addition, subtraction, multiplication,
  negation, comparisons and Boolean results shall use generated machine
  expressions over `i64` inputs and an `i128` intermediate representation,
  without calling Exact from the harness. Before emission, the generator shall
  derive inclusive ranges for every intermediate result from the declared
  operand ranges and refuse with a typed cause if any intermediate may exceed
  `i128`; generated arithmetic shall never rely on wrapping. Division remains
  on its existing route. Tests compare the generated machine expressions with
  Exact over an exhaustive small domain plus boundary values. This finite
  differential does not prove agreement over the full admitted ranges; IR-1696
  owns that proof.
- The catalog shall be internal to CG. Contract IR and the upstream
  verification catalog continue to own checked-package admission and
  operation vocabulary. CG's public operations and serialized artifacts shall
  keep their specified shape and outcome semantics.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-038-AC-1 | A source inventory compares every identity in [FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md)'s specified derivable set with the implemented scalar, scalar Kani and state/frame selections, recording the unimplemented scalar integer `eq/ne` and Boolean variants as open FR-014 work. (Amended by FR-057, IR-854, landed: the integer arithmetic identities shared by scalar oracle and scalar Kani are seven, adding `div`, `rem` and `mod` to the four below.) For the four integer arithmetic identities shared by scalar oracle and scalar Kani, and the four integer ordering identities shared by scalar oracle and state/frame Kani, the implemented consumers resolve the same typed identity, family, arity and ordered operands; no second string-to-operator match remains for those shared identities. State/frame's implemented integer `eq/ne` does not discharge FR-014's specified scalar `eq/ne`. | Inspection |
| FR-038-AC-2 | The typed source distinguishes implemented integer, rational, decimal, IEEE, text, enum and quantity operations and their applicable result and mode forms. When FR-014's specified Boolean scalar variants are implemented, they use distinct Boolean entries in this same source before the scalar emitter selects them. A valid caller-supplied scalar descriptor with a present but disagreeing node identity, law or mode still generates its descriptor-named oracle as `caller_declared` with a typed blocked item under FR-014-AC-12 and AC-13. A missing node identity retains its typed refusal; an underivable identity, unsupported Kani family or invalid operand shape cannot silently default to another operation. | Test |
| FR-038-AC-3 | Known red (IR-1566, QSL-2173): FSL refuses the whole package carrying a Float64 `=` (`FloatEqualityScheduleNotEmitted`), so the corpus-driven tests of this criterion listed in `spec/tests.md` fail until FSL emits float equality; the criterion is unchanged. Focused V2 oracle, scalar Kani and state/frame tests distinguish the wrong identity, family, operand arity or order, comparison symbol and applicable runtime callee from the correct rendering. With the correct identity and arity, a wrong fixed result form or wrong member-selected result target, including a conversion target, is refused under FR-014's result/parameter checks rather than rendered as the right operator with the wrong result. Existing admission and generated-artifact behavior for supported identities remains equivalent. | Test |
| FR-038-AC-4 | A plain operation requires one shared table row naming its domain and checked Kani equivalence evidence against Exact under ADR-005 §10, plus any production primitive and proof evidence on which qualification depends. For signed multiplication, Verus proves the actual Exact production widening primitive for all signed 64-bit operand pairs with the mathematical product represented in signed 128 bits. Kani proves the generated bounded row over its full qualified input domain: when the product fits signed 64-bit and the caller's requested result interval, the generated value agrees with the Exact provider; when the product falls outside the signed 64-bit range, the row returns Exact's typed narrow-capacity admission failure for multiply; when the product fits signed 64-bit but falls outside the caller's requested result interval, the row returns the distinct typed interval refusal. Composite coverage requires both receipts joined through the same checked provider/evidence path to the Exact production source revision, operation, operand and intermediate domains, caller interval, and generated expression; attribute primitive widening to Verus and generated-to-Exact agreement and both typed settlements to Kani. Either receipt alone does not qualify the row. Admission checks the whole operand range. Addition, subtraction and negation require representable signed 128-bit results. The bounded multiplication row accepts signed 64-bit operands and completes only with a signed 64-bit product. Integer comparisons cover signed 128-bit pairs and Boolean operations cover all truth assignments. Dependent expressions execute only when guards and earlier domain checks succeed. Without a matching row the generator uses Exact or returns a typed refusal. The installed suite verifies every row and rejects wrong expressions. A generated IR-948 harness proves the healthy withdrawal and refutes the under-debit mutation with playback. FR-057 governs division, remainder and modulo. | Test |
| FR-038-AC-5 | The V1 `strategy/bound` relation evaluator remains outside this V2 catalog migration until the V2 strategy replacement specified by [AD-004](../../assurance/AD-004-cg-crate-layout.md) and [FR-008](../../strategy/functional/FR-008-bound-domain-strategy-admission.md). The hand-built bounded corpus is also excluded, and its duplicate `checked_method` mapping is removed only by [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) and AD-004 step 4g retirement after that step's proof controls pass. Neither path gains a compatibility forwarding layer. | Inspection |
| FR-038-AC-6 | While the V1 `strategy/bound` relation evaluator remains live, focused tests discriminate all six comparison operators and a primary read on the left versus on the right of a noncommutative comparison; its host evaluation preserves the relation as authored. | Test |

## Dependencies

Contract IR's checked reader and the upstream verification catalog own admitted
operation identities. [AD-004](../../assurance/AD-004-cg-crate-layout.md) places
the CG typed source with V2 node access, or has CG use an upstream typed decoder
if one becomes available. The V2 strategy comparison accessor and its admission
gate remain [FR-008](../../strategy/functional/FR-008-bound-domain-strategy-admission.md)
work. Corpus retirement remains [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md)
work and is not a prerequisite for the enduring V2 consumer catalog.
