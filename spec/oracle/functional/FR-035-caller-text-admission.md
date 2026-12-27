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
calls the exact kernel's `filament_exact::admit_text` API with the caller's
value bounds and storage owner. Its evidence identifies the caller-declared
profile, inclusive length bounds, payload class and proof configuration,
without `ir_confirmed` provenance, a checked node id or a FSL term identity.

In this requirement, `rt::` denotes the public `filament_exact` API imported
by the generated oracle and harness. The earlier PR #381 draft used Contract
Runtime and Meter. The current admission evidence uses the public bounded
kernel interface.

[FR-014](./FR-014-exact-scalar-oracles.md) continues to own generated oracles
for admitted, catalogued text comparison nodes. A comparison's existing
agreement evidence does not establish that its operands were admitted by this
route. `filament.op.numeric.convert` has an `exact_numeric` operand and is never
the identity of caller Text admission. [ADR-006](../../decisions/ADR-006-caller-text-admission-boundary.md)
records the architecture boundary.

## Inputs

- A caller-supplied `TextType::new(min, max, profile)` with nonempty inclusive
  bounds and one of the six `TextProfile` values.
- A runtime `TextPayload` made by the public
  `TextPayload::construct(text, None, bounds, storage)` constructor from
  previously validated UTF-8, with caller-supplied `Bounds` and
  `StorageBudget`. Invalid bytes are refused at caller decoding before
  constructing a payload.
- For proof, a finite symbolic source class: zero, one or two Unicode scalars
  chosen independently from `e`, U+0301 COMBINING ACUTE ACCENT, U+00E9 LATIN
  SMALL LETTER E WITH ACUTE, and U+1F600 GRINNING FACE. The harness encodes
  the selected scalars as UTF-8 (at most eight bytes), validates the bytes,
  calls the public payload constructor, then passes the payload to the emitted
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
  pass the payload, type, original bounds and original storage owner once to
  `rt::admit_text(payload, text_type, bounds, storage)` and return its
  `Outcome<Text>` unchanged. The kernel owns normalization and length checks.
- When caller decoding rejects invalid UTF-8, the caller-ingress route shall
  expose that refusal before constructing a payload. The admission call
  has no outcome or storage activity for those bytes.
- When an admitted payload violates the declared profile length after any
  required normalization, the oracle shall return the exact refusal without
  a retained result. An actual value limit, cancellation or owner storage
  denial shall retain the direct kernel's typed stop and owner payload.
- When generating a Kani obligation, the generator shall draw a symbolic
  length in `0..=2` and symbolic alphabet indices for both positions, encode
  the selected scalars as UTF-8, validate the bytes and call
  `TextPayload::construct` with runtime provenance. It shall compare the emitted oracle with an
  independent direct call to `rt::admit_text` on that payload and type,
  including completion and typed stops, retained text and provenance on
  completion, and live storage charged to each equivalent caller owner.
  It shall have exactly one cover
  after the assertions, reached by a valid constructed payload.
- The supported proof class shall include all six profiles, a permissive type
  `Text[0,8]` and a restrictive type `Text[1,1]`. The proof claim shall name
  the exact class and type. No claim shall imply proof for arbitrary UTF-8
  bytes, more than two scalars, source-literal provenance, or a FSL term.
- If a caller proof lacks a required finite bound or the selected backend
  lacks the admitted encoding, then the generator shall return the
  corresponding typed refusal and emit no proof artifact.
- When testing invalid UTF-8, the test shall exercise caller decoding.
  Symbolic payloads enter through the public constructor.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-035-AC-1 | A generated caller-ingress oracle accepts `&TextPayload`, the declared `TextType`, the live `Bounds` and `StorageBudget`, and calls `rt::admit_text` once. The outcome, retained text, original runtime provenance and live storage agree with direct admission for all six profiles over representative empty, ASCII, combining, composed and supplementary payloads. | Test |
| FR-035-AC-2 | Caller decoding refuses invalid UTF-8 before constructing a payload or running admission and leaves the admission storage owner unchanged. | Test |
| FR-035-AC-3 | For each profile, `Text[1,1]` admits or refuses according to the profile length of the retained sequence, including `e` plus U+0301 under NFC and NFD. Length refusal retains no result. Actual limits and storage denials preserve the direct kernel stop and ownership effects. | Test |
| FR-035-AC-4 | For each of the six profiles and both `Text[0,8]` and `Text[1,1]`, a real Kani harness symbolically ranges over all 21 sequences of zero to two scalars from the four-scalar alphabet, constructs each runtime `TextPayload` after UTF-8 validation, compares generated and direct admission including outcomes and live storage, and ends with one satisfied cover after its assertions. The proof identity names this finite class and its type. | Test |
| FR-035-AC-5 | In a copy of the generated oracle with its admission call or declared `TextType` altered so the oracle accepts a payload the direct runtime call refuses, real Kani falsifies the admission agreement assertion with concrete playback; restoring the call verifies over the same symbolic class. | Test |
| FR-035-AC-6 | A request missing a necessary finite bound or backend encoding returns the corresponding typed refusal with no harness. Caller-ingress claims retain their own provenance. The six attempted text-operand `numeric.convert` nodes remain Contract IR refusals and do not count as passing caller-admission coverage. | Test |

## Dependencies

- **Upstream**: filament-exact, the exact kernel this repository locks, which
  defines and exports `filament_exact::admit_text`, `filament_exact::TextPayload`,
  `filament_exact::TextType`, `Bounds` and `StorageBudget`.
- **Execution**: [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md)
  classifies and retains evidence for the generated caller harness.
- **Related**: [FR-014](./FR-014-exact-scalar-oracles.md) for checked-package
  text comparison. QSL-694 explores text-to-number parsing inside a term; it
  does not gate this caller-ingress operation.
- **Proof cost**: IR-796 records a proof-cost obstacle for the kernel and
  toolchain measured in that work. FR-035-AC-4 and FR-035-AC-5 depend on exact
  admission and caller-owned storage completing in Kani within the
  published bound. [TC-050](../matrix/TC-050-caller-text-admission.md)
  retains the historical IR-705 and IR-837 measurements. These criteria
  remain planned pending execution at the current pins.
- **Verification**: [TC-050](../matrix/TC-050-caller-text-admission.md).
