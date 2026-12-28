---
id: FR-035
title: "Generate and prove caller TextPayload admission"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-006
    type: references
---
# FR-035: Generate and prove caller TextPayload admission

## Description

When a caller requests runtime Text admission, the code generator shall emit an
oracle and a separately bounded Kani obligation for a caller-owned
`TextPayload` and declared `TextType`. This is a caller-ingress claim, not a
claim about an expression node in an admitted `CheckedPackageV2`. The oracle
calls the exact kernel's `filament_exact::admit_text` API and returns its
outcome unchanged under the caller's bounds and storage budget. Its evidence
identifies the caller-declared
profile, inclusive length bounds, payload class and proof configuration,
without `ir_confirmed` provenance, a checked node id or a FSL term identity.

In this requirement, `rt::` denotes the exact API that the generated oracle
and harness import, with the binding `filament_exact`.

[FR-014](./FR-014-exact-scalar-oracles.md) continues to own generated oracles
for admitted, catalogued text comparison nodes. A comparison's existing
agreement evidence does not establish that its operands were admitted by this
route. `filament.op.numeric.convert` has an `exact_numeric` operand and is never
the identity of caller Text admission. [ADR-006](../../decisions/ADR-006-caller-text-admission-boundary.md)
records the architecture boundary.

## Inputs

- A caller-supplied `TextType::new(min, max, profile)` with nonempty inclusive
  bounds and one of the six `TextProfile` values.
- A runtime `TextPayload`, caller-supplied `Bounds` and a caller-supplied
  `StorageBudget`. The required byte input boundary is the public
  `TextPayload::from_utf8` constructor. Invalid UTF-8 bytes are refused at
  construction, before a `TextPayload` exists or admission is called.
- For proof, a finite symbolic source class: zero, one or two Unicode scalars
  chosen independently from `e`, U+0301 COMBINING ACUTE ACCENT, U+00E9 LATIN
  SMALL LETTER E WITH ACUTE, and U+1F600 GRINNING FACE. The harness encodes
  the selected scalars as UTF-8 (at most eight bytes), calls the public
  `from_utf8` constructor, then passes the resulting payload to the emitted
  admission oracle. The two selected indices and the length are symbolic;
  this is a 21-member class, not one fixed literal.

## Outputs

- A deterministic generated admission oracle and its caller-ingress claim
  identity, separate from FR-014's per-node claim map. The identity accompanies
  the generated harness through [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md)
  execution evidence, so a Kani outcome identifies the profile, bounds and
  finite payload class it actually concerns.
- For each supported profile and declared bounded type in the proof request,
  one Kani harness whose identity records that profile, type bounds, the exact
  symbolic source class, solver/options and its non-vacuity cover.
- A typed refusal with no generated harness when a requested payload class,
  bound or profile has no finite supported encoding. Such a refusal is never
  reported as a proof.

## Behavior

- When given a valid `TextPayload` and `TextType`, the emitted oracle shall
  call `rt::admit_text(payload, text_type, bounds, storage)` and return its
  `Outcome<Text>` unchanged. Exact owns normalization, length checks and
  resource denials.
- When `TextPayload::from_utf8` rejects invalid bytes, the caller-ingress
  route shall expose that constructor refusal before it can call admission;
  no admission storage is reserved. The generated oracle takes a
  `TextPayload`, so this refusal is not an `admit_text` outcome.
- When an admitted payload violates the declared profile length after any
  required normalization, the oracle shall return the kernel's length
  refusal before retaining a result. A refused storage reservation or bound
  stop shall propagate as the kernel's typed outcome.
- When generating a Kani obligation, the generator shall draw a symbolic
  length in `0..=2` and symbolic alphabet indices for both positions, encode
  the selected scalars as UTF-8, and construct the payload through
  `TextPayload::from_utf8`. It shall compare the emitted oracle with an
  independent direct call to `rt::admit_text` on that payload and type,
  including completion, refusal or stop, retained text and provenance on
  completion. Both calls use equivalent caller bounds and independent storage
  budgets of equal capacity. It shall have exactly one cover
  after the assertions, reached by a valid constructed payload.
- The supported proof class shall include all six profiles, a permissive type
  `Text[0,8]` and a restrictive type `Text[1,1]`. The proof claim shall name
  the exact class and type. No claim shall imply proof for arbitrary UTF-8
  bytes, more than two scalars, source-literal provenance, or a FSL term.
- If the healthy Kani baseline exhausts the standard 16,000,000,000-byte
  memory ceiling or reaches the 300 s deadline, Verus shall be the proof of
  record for the finite class. For each profile and bound, the qualification
  shall execute the generated caller comparison on every allowed draw triple
  and check the actual encoded bytes against the published alphabet. The
  executed comparison shall call the public byte constructor, the emitted
  oracle and the separate direct Exact admission. Missing or duplicate draw
  records shall refuse. Verus shall prove agreement for every permitted draw
  from those complete runtime observations, with no assumed result for an
  unexecuted input. The record shall distinguish the coverage theorem and the
  runtime observations from a theorem about Exact's implementation.
- If the caller requests a proof for a payload class or profile/bound encoding
  outside that supported class, then the generator shall refuse it with a
  typed reason and emit no proof artifact.
- When testing invalid UTF-8 constructor input, the test shall exercise the
  caller boundary; it shall not create a symbolic `TextPayload` by bypassing
  private fields.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-035-AC-1 | A generated caller-ingress oracle accepts `&TextPayload`, `&TextType`, `&Bounds` and `&StorageBudget`, calls `rt::admit_text` once, and returns the runtime outcome, retained text and original runtime provenance unchanged for all six profiles over representative empty, ASCII, combining, composed and supplementary payloads. | Test |
| FR-035-AC-2 | Invalid UTF-8 bytes make `TextPayload::from_utf8` return `InvalidUtf8` before admission and leave admission storage untouched. | Test |
| FR-035-AC-3 | For each profile, `Text[1,1]` admits or refuses according to the profile length of the retained sequence, including `e` plus U+0301 under NFC and NFD. A length refusal leaves no retained result, and a denied storage reservation yields the same typed stop as direct kernel admission. | Test |
| FR-035-AC-4 | For each of the six profiles and both `Text[0,8]` and `Text[1,1]`, the proof record covers all 21 sequences of zero to two scalars from the four-scalar alphabet. Every case uses `TextPayload::from_utf8`, the generated admission oracle and a separate direct Exact call under equivalent bounds and storage. Kani needs one satisfied final cover. The resource fallback needs all 48 draw triples executed per profile and bound, including the repetitions introduced by unused indices, and a verified Verus theorem over the complete observed results. The record identifies the exact finite class and type. | Test |
| FR-035-AC-5 | Widening only the generated admission call or declared `TextType` yields a disagreement on a valid payload in the same class. Kani needs a falsified agreement assertion with concrete playback. In the resource fallback the actual widened call must disagree on a recorded input and its Verus coverage assertion must fail. Restoring the call verifies again using the same route and class. | Test |
| FR-035-AC-6 | A request outside the declared finite proof class has a typed unsupported or requires-bound disposition and no harness, and no caller-ingress claim is marked `ir_confirmed` or assigned a checked-package node id. The six attempted text-operand `numeric.convert` nodes remain Contract IR refusals and do not count as passing caller-admission coverage. | Test |

## Dependencies

- **Upstream**: filament-exact, the exact kernel this repository locks, which
  defines and exports `filament_exact::admit_text`, `filament_exact::TextPayload`,
  `filament_exact::TextType`, `filament_exact::Bounds` and
  `filament_exact::StorageBudget`. Exact exposes the bounded
  `TextPayload::from_utf8` byte constructor. The qualification scratch crate
  resolves the published revision containing that API and records its source.
- **Execution**: [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md)
  classifies and retains evidence for the generated caller harness.
- **Related**: [FR-014](./FR-014-exact-scalar-oracles.md) for checked-package
  text comparison. QSL-694 explores text-to-number parsing inside a term; it
  does not gate this caller-ingress operation.
- **Proof cost**: IR-796 records a proof-cost obstacle for the kernel and
  toolchain measured in that work. The historical measured disposition and its owners,
  IR-705 and IR-837, are recorded in
  [TC-050](../matrix/TC-050-caller-text-admission.md). The Meter comparisons
  from that historical run are retired. Current proof and mutation evidence
  must follow the measured backend disposition.
- **Verification**: [TC-050](../matrix/TC-050-caller-text-admission.md).
