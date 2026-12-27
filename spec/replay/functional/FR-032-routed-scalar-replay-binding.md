---
id: FR-032
title: "Bind routed scalar lowering-parity witnesses to FSL replay"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/AD-002
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-029
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-024
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-016
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-357
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/ADR-013
    type: references
---
# FR-032: Bind routed scalar lowering-parity witnesses to FSL replay

## Description

When the driver requests replay of a routed scalar counterexample, CG shall bind the request
directly to its `ScalarObligationIdentity`, preserving the arithmetic-parity proposition the
actual generated harness checked. This requirement owns a public request builder and a public
settlement converter; the driver owns the intervening FSL replay call. FSL owns the operator-level
exact evaluation, envelope arm, evidence and terminal causes.

The full proof-driven replay pipeline remains Planned under IR-631. CG's
original scalar body/limits retention, checked plan completion, native
observation comparison and the full-claim report check
(`CompletedScalarReplay::settlement`, which replaced `settle`, FR-032-AC-20),
the typed settlement and its pairing with the Kani outcome (FR-032-AC-20 to
AC-25) are implemented. Native tests exercise the actual FSL
operator route; they do not establish execution of the same proved artifact
or supply a backend-success receipt.

## Scope

The slice is one routed exact-scalar Kani item, its retained assertion playback, its proved
generated oracle and its checked/emitted package. It includes typed setup refusals and conversion
to the settlement read by [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md).
It excludes driver orchestration and FR-331 serialization, source-predicate violation, a
function-level declared-parameter parity route, new operation-contract clause-kind generation,
moving existing replay calls, a local exact evaluator or direct exact-kernel dependency in CG,
copied FSL types, and conversion through `KaniObligationIdentity` or V1 `ReplayPackage`.

The scalar plan is constrained by
[AD-002](../../assurance/AD-002-cg-fsl-replay-seam.md), including R-6 and R-7. Their scalar
contract fit is supplied by the merged operator contract; native input-binding
controls do not close the full proof-driven pipeline. This document grants no exception to those
rules. Scalar lowering parity is never a source-property refutation.

## Inputs

- The `ScalarObligationIdentity` returned by
  [FR-022](../../routed/functional/FR-022-routed-generation.md), including the claimed node,
  catalogued operation identity, qualified harness name and ordered operand schema.
- The falsified run's retained assertion playback, which is the witness-phase playback of FR-017's two-phase run (FR-017-AC-63); a proof-phase failure without a reproducing witness phase is not a falsified run and supplies none. The scalar builder owns its decode byte
  ceiling: the same 8 MiB per-harness ceiling owned by
  [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md) AC-14 and the Kani capture
  adapter. Before adapter parsing, the builder checks the selected single-harness playback
  length against that ceiling. The grouped launcher limit remains 8 MiB times its harness
  count; that process bound does not authorize a larger selected scalar playback.
- The original scalar generation/proving context, retaining the renderer's own accounting
  limits alongside the generated source. CG's scalar generation authority records those
  original limits; the caller preserves that record through the proving run. The builder
  compares replay limits with that original context, not with a caller's new replay budget.
  The generated harness retains these limits through `original_scalar_limits()`
  alongside its original body and artifacts. The driver must preserve that
  authority through the proving run; this full pipeline remains IR-631 work.
  There is no missing-context default or inference from the current identity.
- The checked/emitted package used to derive this node's operand and result ranges, the proving
  context, and the original proving `call_site` package identity and source bytes needed by
  FSL's envelope. Locating the enclosing source function for compilation does not turn this
  scalar node into a function-contract obligation or predicate.
- The captured path and byte set of the **same proved generated oracle**. After building
  the plan, the driver executes that artifact natively over the plan's decoded operator operands
  with the harness's recorded limits and supplies its actual typed completed value, refusal,
  undefined/incomplete outcome or execution fault to the FSL request. Kani playback alone
  supplies no generated outcome. Executing a newly regenerated unmutated oracle is not an
  observation of the proved content.
- At conversion, the same scalar binding and falsified run, plus FSL's own scalar result or
  refusal from the driver's call, or the builder's typed setup refusal.

The driver is the native-observation authentication authority. CG supplies the retained
scalar generation/proving record and a checked plan-completion/conversion contract; the
builder makes no native execution or FSL replay call. The driver executes the **same proved
generated artifact** at the decoded operand vector and retained renderer limits, and authenticates
the typed outcome against that record's retained staged bytes, operands
and limits before completing the request. Missing evidence or a mismatch returns a typed
completion refusal, with no FSL evaluation or settlement. An unchecked caller echo of outcome
or a newly regenerated oracle does not meet this contract.

This boundary trusts the driver to execute and authenticate that artifact honestly. FSL does
not receive or execute the artifact; it compares exact semantics against the supplied typed
observation. CG's checked completion contract requires the driver's authenticated observation,
not a bare outcome. The driver compares its original generated artifacts, harness and record
byte for byte with the receipt's retained staged entries under FR-017-AC-45 to AC-49. The
producer/consumer wiring remains CODE-gated.

## Outputs

- A typed admitted scalar binding and FSL-owned replay plan for the operator-level
  lowering-parity arm, or a distinct typed setup refusal. The driver completes the plan with
  its actual native generated observation before calling FSL; it executes no regenerated oracle.
- A checked conversion to FSL's `TerminalValue` (see Settlement Contract below), or a typed binding
  refusal with no value when a result or run belongs to another obligation. The scalar
  terminal readings follow the measured FSL contract below. `ReplaySettlement` gains no
  scalar variant, and existing predicate replay causes do not substitute for scalar readings.
- For setup refusal caused by a named unavailable capability below, a typed converter refusal with no
  settlement. The named missing capability is not relabelled a CG defect or assigned a
  fabricated FSL code. The caller cannot manufacture a terminal record from that refusal;
  attempted terminal mapping without settlement remains governed by
  [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md) AC-15.

## Behavior

- The public scalar builder shall accept `ScalarObligationIdentity` directly.
- The builder shall select and decode playback through the Kani output adapter against the
  scalar identity's own qualified harness and persisted operand order, with one eight-byte
  `i64` value per symbolic operand and no function-identity coercion.
- When a scalar identity carries `guard_inputs` (FR-022), the builder shall decode one playback
  entry per guard input after the operand entries, in `guard_inputs` order: one eight-byte `i64`
  for an integer guard input and one byte for a Boolean guard input.
- If a decoded guard value lies outside its persisted `ScalarGuardDomain`, or a Boolean guard
  byte is neither `0` nor `1`, then the builder shall refuse the playback as
  `cg_scalar_witness_guard_out_of_domain` before replay.
- The builder shall not pass guard values to FSL as operands.
- When producing an admitted request, the builder shall validate the claimed node and
  catalogued operation against the proving package and every operand against its own declared
  bounds in persisted symbolic call order.
- The builder shall carry the operator, decoded operands, operand ranges, result range and
  harness accounting limits to FSL without replacing them with a selected function's arguments.
- The builder shall bind the replay plan to the operand vector, limits, node, operation and
  retained staged artifact bytes required of the driver's native observation.
- If an identity, schema, expected staged-byte tie or required upstream capability cannot be
  validated, then the builder shall return a distinct typed setup refusal before replay.
- CG's scalar builder and converter shall leave exact evaluation and replay execution to FSL
  through the driver's public-facade call.
- When asked to return a settlement or derive its terminal value, the converter shall compare
  the FSL report's full claim identity with the exact retained claim sent by the driver, and
  validate the retained run-to-binding tie. This check applies to **every** outcome, including
  `Diverged`, `Agrees`, `GeneratedFault`, `RefusedInput`, exact `Incomplete` and other `Refused`.
  Equality of the structural obligation identity alone, or identity present only on agreement, is insufficient.
  An absent report or different report claim yields a typed binding refusal with no settlement.
  The report `claim()` contract is measured in merged FSL change #650; the CG full-claim and
  sent-context checks are exercised by `tests/it/scalar_replay_binding.rs` (FR-032-AC-6, PARTIAL).
- The converter shall read FSL's typed result/refusal discriminants and catalog codes rather
  than infer a verdict or refusal code from message text.
- The converter shall preserve FSL's distinction between generated/native-exact divergence
  (CG lowering fault), agreement despite the Kani falsification (harness-defect inconclusive),
  out-of-operand-domain input (refusal), and an out-of-result-domain exact result (expected
  refusal that is not itself a falsification).
- The scalar converter shall never return `ReplaySettlement::Reproduced` for this
  lowering-parity proposition.

The scalar generation proposition is owned solely by
[FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) AC-37; its literal-operand rule
is AC-16. The replay projection refers to those criteria rather than redefining them. This
slice adds no refusal-cause equality, admitted-charge sequence or consumed-counter equality.
The original limits remain inputs so the driver and FSL execute the proving context.

The arithmetic profile covers `filament.op.integer.add`, `filament.op.integer.sub`,
`filament.op.integer.mul` and `filament.op.integer.negate` over the persisted `i64` operands.
These operations are mathematically defined for every admitted operand vector, so an observed
`Undefined` cannot agree. The same operator route carries checked `div`, `rem` and `mod`
under [FR-057](../../kani/functional/FR-057-integer-division-scalar-harnesses.md). That profile
can agree on an actual division-by-zero outcome. Incomplete execution or execution failure
remains a generated fault for both profiles.

`run_terminal_value` and absent-settlement behavior remain owned by
[FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md). CG-only malformed/decode
and assumption-domain setup failures retain its `CgDefect` reading (`Failed`) through
`ScalarBuildError::setup_settlement`; every other `ScalarBuildError` returns no settlement
(FR-032-AC-24). After successful full-claim comparison, FSL `Diverged` and
`GeneratedFault` read as `Failed`; `Agrees` reads as `Inconclusive(ScalarAgrees)`; `RefusedInput` reads as
`Inconclusive(ReplayRefused(invalid_runtime_input))`; exact `Incomplete` reads as
`Incomplete(ResourceExhausted)`; other FSL `Refused` follows the existing typed FSL refusal
mapping and preserves its catalog code for non-fault refusals. Source observation, owned by FSL: after context/site/identity verification, merged
`scalar.rs::compare` handles native `Incomplete` or `ExecutionFault`
as `GeneratedFault` before its operand-admission backstop. Thus a native fault plus an
out-of-range operand reaches `GeneratedFault`, not `RefusedInput`; CG setup still admits
operands before dispatch. This internal FSL ordering is attribution only, not a CG
acceptance obligation or a change to FR-357. Native `Incomplete` is not exact resource exhaustion. CG's scalar settlement representation must
preserve these distinctions; it must never yield `Reproduced`, `Refuted` or `Verified`.

## Scalar Obligation Identity

CG obtains the scalar claim identity from the admitted IR reader's FR-322 structural `NodeKey`/`CheckedNodeId` for the original application and retains the authentic expression occurrence from that read. CG typed generation supplies the scalar kind and positional operand identities, ranges and provenance; CG retains their complete checked claim body for comparison. The identity is compared as an exact string or structural value; CG does not derive an obligation hash or encode a parity preimage. QSL-1293 owns removal of the old shared mint and digest check. A different package, path, or producer ordinal yields a different structural identity; a body-only change under the same identity is refused by the retained-body comparison.
`operator_parity.rs` recompiles the original context, checks the application node/operator and
selected enclosing-function membership, authenticates the occurrence and positional operands,
then compares the claimed structural identity and complete retained claim body before scalar comparison. A mismatched identity or body refuses with the owning typed stale-dependency/revision-mismatch result; there are no claimed or recomputed digests. The native CG/FSL controls below exercise this boundary; the complete
same-proved-artifact pipeline remains Planned under IR-631. Function/clause
carry-only contracts and function/frame identity rules remain unchanged.

The following CG-owned allocation defines the closed scalar wire vocabulary.
CG retains it as `ScalarReplayKind` in the original `ScalarReplayBody`; it is
separate from the clause-role `ObligationKind`. FSL carries the wire string
opaquely.

| Scalar family actually minted by this route | O-09 `obligation_kind` wire value | Authority/source |
|---|---|---|
| Integer arithmetic lowering parity (`add`, `subtract`, `multiply`, `negate`) | `operator_parity` | CG generation retains `ScalarReplayKind::OperatorParity` in the original scalar body and generated record. Native public-accessor and replay tests exercise it; the full proved-artifact pipeline remains Planned under IR-631. |

This is the sole current scalar-family value. CG shall not derive it from `operation_identity`,
reuse a precondition/postcondition/invariant/frame role, or accept a caller-chosen free string.
Future parity families require their own owning allocation; the composite family is specified
separately. When original typed retention is unavailable,
`scalar_replay_body()` returns its typed authority refusal and the builder
refuses without minting an identity. This refusal remains required even though
the typed generation/accessor is implemented.

**Scalar identity conformance.** For an admitted current-run scalar claim, the replacement AC-15/AC-16 checks use the authoritative IR-read application identity and expression occurrence together with the CG-generated and retained scalar kind and ordered operand identities and ranges, then require the actual FSL operator route to accept the matching structural claim. The adverse controls change one included member at a time, retain
repeated operand positions and refuse invented occurrence or operand membership. A synthetic
encoding example alone is not evidence of authoritative membership, generated metadata retention
or passing routed replay.

The scalar subject is the claimed operator's FR-322 application node id and its authentic
O-07 occurrence key: that node id with the selected `CheckedOccurrence`'s role `expression`
and ordinal. The retained checked claim contains that subject, occurrence, the scalar obligation-kind value from the allocation above, and positional `arguments`. There is **one argument per operand position**, in operand/harness draw order.
Each argument contains its position ordinal, typed `OperandIdentity` and actual operand range
used by the harness. The identity is a tagged representation: `GraphChild { node_id }` for an
actual graph reference (including a parameter or subterm), or `InlineLiteral { node_id,
occurrence_key, position }` for an inline literal, using the authentic application node id,
selected occurrence key and operand position ordinal. An inline literal's singleton range
carries its value (FR-015 AC-16); FSL emits no extra literal node for it. A reference to an
existing literal node is a graph child. These are canonical representation fields: the measured
Rust enum is `GraphChild(WireNodeId)` or `InlineLiteral`; FSL's encoder expands the inline
arm using the application, occurrence and position retained by the claim. Neither tag
fabricates a checked node id.
Repeated independent draws of the same parameter remain distinct position entries. CG shall
neither sort these scalar entries by parameter identifier nor deduplicate their node ids.
Unrelated enclosing-function parameters are absent. This positional scalar rule does not
change function/frame identity members, encoding or their existing identifier ordering.

CG shall obtain the graph-child node ids, selected occurrence and positional operand correspondence
from the authoritative checked/emitted proving package and retain them through generation and
proving. No generated symbol, operand index used as a node id, chosen occurrence ordinal or
application id mislabeled as `GraphChild` substitutes for that metadata. Position is an argument
member; the typed operand identifier holds the valid tagged representation above. The persisted
draw order and operator operand order must correspond exactly to the retained positional arguments.

Under FR-022's one-item-per-distinct-node generation, an authentic occurrence means the sole
`expression` occurrence of that application in the proving package. Zero or multiple such
occurrences yields typed occurrence-unavailable/ambiguous setup refusal and no identity; CG
shall not pick the first or lowest ordinal. Replay of multi-occurrence nodes is CODE-gated on
an owning generation change that selects and retains the proved item's occurrence. A node's
having several valid FSL occurrences alone supplies no selection provenance.

CG shall take the application identity and authentic occurrence from the admitted IR reader.
CG typed generation shall supply and retain the scalar kind, positional operand identities,
ranges and proving metadata for the complete checked claim body. The closed claim members are the application `node`,
authentic `occurrence_key`, typed `obligation_kind` and ordered `arguments`; each argument
retains its position, tagged operand identity and actual harness range. A graph operand uses
its checked graph-child node; an inline literal uses the application, occurrence and position,
with its value in the singleton range. Position remains numeric and draw ordered; two draws
of one parameter remain distinct. CG compares this complete retained body structurally
against the sent claim and returned report. It does not sort or deduplicate positions, compute
canonical obligation bytes, or treat equality of the node identity alone as claim admission.
Source spans and native outcome are not members of the checked claim; the full report separately
carries operator, decoded values, result range, limits and same-artifact observation. A body-only
change with the same structural node identity must refuse at the body comparison.

Measured IR `CheckedPackageV2::graph()` exposes nodes with authoritative `node_id` and
`occurrences`, and `source_map()` exposes their source map; `CheckedOccurrence` supplies role
and ordinal. The current CG scalar record does not retain its selected expression occurrence
or typed operand identities. IR's public node `body` is still a JSON value; no public typed accessor
for the scalar application's ordered operands, their identities and ranges was measured.
The model-field accessor and wrapped optional operation-leaf walk do not supply that scalar
accessor. IR-648 (Done) exposes the same `GraphChild`/`InlineLiteral` identity distinction;
inline-literal identity uses the application/occurrence/position and requires no literal node.
[IR-648](https://linear.app/agent-ix/issue/IR-648), the typed scalar
operand accessor on `CheckedPackageV2`, is Done (the merged tests call `scalar_application_operands`), and CG retains the occurrence selected for the proved item. Missing or ambiguous occurrence, operand identity/range
or authoritative scalar kind yields typed setup refusal and no minted identity. The positional rule resolves
literal and repeated-parameter semantics; no ambiguity gate for those semantics remains.
The merged FSL verifier authenticates the occurrence against the application, operand count,
and each graph-child reference at its position. An inline literal must be the actual inline
integer at that position, with its observed value and singleton range; typed mismatches refuse
before structural claim comparison. A graph-child identity check does not itself validate that child's
claimed integer range against its declared proving domain. CG shall retain and validate the
actual harness ranges against the checked/emitted proving schema, retaining their positional
provenance. A parameter or subterm typed by its own `bounded_domain` uses that bound's
checked derived integer interval; its bound must belong to the lowered claim's checked bounds.
An inline literal or referenced literal-value node uses its actual singleton integer value.
For a subterm with no own bound and no literal value, the current generation authority uses
the enclosing scalar claim's first checked result bound, rather than infer a new subterm range.
The replay record must retain that exact result-bound provenance and interval. The same rule
applies to any other operand lowered through the result-bound case. No wider interval, caller
hint or freshly inferred child domain substitutes for the range the harness actually assumed.
If typed access cannot recover that provenance, the route refuses with a typed setup refusal;
this specification neither broadens generation nor changes its result-bound rule. IR-648's authentic metadata
access and CG retention are delivered (#481, #702). Missing or malformed authoritative identity or retained body returns typed setup refusal before replay; no invented identity or sentinel is admitted.

Decoder and original-limits context work can proceed independently.

## Converter Boundary and Original Context

The converter, `CompletedScalarReplay::settlement`, accepts the actual immutable public `OperatorParityReport` together
with CG's retained binding and checked driver-completion context; absent report means no
settlement under FR-029 AC-15. It reads `report.claim()`;
it does not construct, deserialize or alter FSL's private report fields. The retained binding
holds the expected sent `OperatorIdentity` separately, so mismatches are observable at this
public boundary without a fabricated report.

`OperatorIdentity` and the structural node identity alone do not bind the replay wire's package, selected function, source
bytes or dependencies. In addition to full-claim equality, the converter shall compare the
actual wire used for that run, recorded by checked driver completion, with the original
proving `call_site` context retained by CG: package identity/reference, selected enclosing
function, dependencies, source byte provision and original limits including `ReplayLimits`.
An equal claim replayed against another internally consistent package or enclosing function
must refuse with no settlement. The driver must record the actual sent context, not echo an
expected claim/context supplied afterward. This checked completion/retention representation
is a CODE gate; no new FSL identity field, tracking hash or public constructor is claimed.

## Settlement Contract

The driver calls FSL between `CompletedScalarReplay::request` and the converter, then pairs the
result with the Kani outcome. Every name below is public and owned by CG; no `fsl_replay` call is
made in the routed path.

| Step | Public item | Contract |
|---|---|---|
| Request | `CompletedScalarReplay::request()` | Returns the wire, `OperatorClaim` and `ReplayLimits` for `replay_operator_parity`; unchanged. |
| Verify sent | `CompletedScalarReplay::verify_sent(&ScalarSentRequest) -> Result<VerifiedScalarSend, ScalarBuildError>` | The sent-context and claim checks of FR-032-AC-6. |
| Convert | `CompletedScalarReplay::settlement(VerifiedScalarSend, Option<OperatorParityReport>) -> Result<TerminalValue, ScalarBuildError>` | Compares the report's claim with the verified one, then returns `OperatorParityReport::into_terminal_value()`. |
| Setup defect | `ScalarBuildError::setup_settlement(&self) -> Option<TerminalValue>` | The FR-032-AC-24 classification. |
| Pair | `scalar_run_terminal_value` and `scalar_ir_outcome_terminal_value` | Same shape as `run_terminal_value` and `ir_outcome_terminal_value` with `Option<TerminalValue>`; same `TerminalPairError`. |

The settlement is FSL's `TerminalValue`: FSL owns the reading of every `OperatorParityResult`
class, and CG declares no settlement type and no map of its own. A distinct pair of entry points,
as FR-029 requires for the composite route, keeps the ordinary six readings and FR-029-AC-15
unchanged. FSL's readings are:

| Source | `TerminalValue` |
|---|---|
| `OperatorParityResult::Diverged` | `Failed` |
| `OperatorParityResult::GeneratedFault` | `Failed` |
| `OperatorParityResult::Agrees` | `Inconclusive(ScalarAgrees)` |
| `OperatorParityResult::RefusedInput` | `Inconclusive(ReplayRefused)` with `invalid_runtime_input` |
| `OperatorParityResult::Incomplete` | `Incomplete(ResourceExhausted)` |
| `OperatorParityResult::Refused`, non-fault | `Inconclusive(ReplayRefused)` with the refusal's catalog code |
| `OperatorParityResult::Refused`, fault | `Failed` |
| CG-raised `ScalarBuildError` on a supported family per FR-032-AC-24 (`Playback`, `Staging`, `Identity`, `Authority` caused by `Operation`, `Ranges` or `Record`) | `Failed` |
| converter refusal, named unavailable capability (`Authority` caused by `Unavailable`, `Occurrence` or `Operands`; `ScalarBuildError::Operation`) and binding-mismatch `ScalarBuildError` per FR-032-AC-24 | none: `TerminalPairError::MissingSettlement` for a falsified run |

**Trust boundary.** Neither pair function checks that the settlement belongs to the obligation of the `KaniExecutionEvidence` or `KaniOutcome` it is paired with: the driver is the trusted pairing authority, as it is for `ScalarDriverObservation`. CG ties the report to the sent request and the completed plan inside `settlement` (FR-032-AC-6, FR-032-AC-20), and the evidence carries no scalar identity to compare. A tie checked by CG is a separate requirement with its own criterion, not claimed here.

Scalar lowering parity is never a refutation: this route yields no `Refuted`, `Proved`, `Tested`
or `Inconclusive(ReplayParity)`. Where the Kani run is falsified and FSL's replay agrees with the
generated oracle, the harness, not the source, is suspect, which is `ScalarAgrees`. The fault row
of `Refused` is verified by Inspection of the pass-through, because no public input induces it
(the approach of FR-029-AC-28).

## Setup Refusal Precedence

The builder uses the first applicable refusal in this order, even while the upstream gate holds:

1. Original proof-context, node/operator/schema, package/source and retained staged-byte
   coherence, including retention of the original scalar limits.
2. Selected playback byte ceiling, checked before parsing through the Kani output adapter.
3. Adapter selection and decoding: assertion block, qualified harness name, arity, byte width
   and persisted operand ordering.
4. Decoded operand-domain validation against the original schema.
5. Availability of the typed operand/provenance accessor (IR-648, Done), authoritative scalar-kind
   value/source, retained unique expression occurrence and proving-context/limits record,
   and checked driver observation/context-completion seam.

An otherwise valid request reaches unsupported-capability at step 5 only when at least one
named capability is unavailable. Today the typed IR-648 accessor and IR-940 projection exist (both Done), so
the capability is unavailable only for a family or node outside the supported profile: it surfaces as
`ScalarBuildError::Authority` caused by `Unavailable` (a routed `Implies` scalar), `Occurrence` or
`Operands`, or as `ScalarBuildError::Operation`, and `ScalarBuildError` has no separate
unsupported-capability variant. Once those capabilities are available and the prior setup
checks succeed, the builder shall return an admitted replay plan; completion with authenticated
observation and actual original context shall enable replay and conversion. A permanently
refusing builder after these conditions hold cannot satisfy this requirement.
A malformed request reaches its earlier typed refusal; the absent capability never hides it.
After plan completion, the native-observation/staged-byte tie is checked before FSL evaluation.
Cross-binding converter failures return no settlement rather than settling another obligation.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-032-AC-1 | IMPLEMENTED (IR-631): every plan() call in `tests/it/scalar_replay_binding.rs` and `tests/it/scalar_replay_residuals.rs` passes the routed `ScalarObligationIdentity` directly and is admitted, so the builder admits plans for the supported add, subtract, multiply and negate families, while a routed `Implies` scalar refuses as `ScalarAuthorityError::Unavailable` only after every earlier refusal (`scalar_replay_acceptance.rs`). A public consumer passes the routed harness's `ScalarObligationIdentity` directly to the scalar builder (the no-`KaniObligationIdentity`, no-V1-`ReplayPackage` clause is owned by FR-032-AC-25 alone). After the ordered setup checks, an otherwise valid request returns unsupported-capability only while a named step-5 capability is unavailable; when all are available it returns an admitted plan, and authenticated completion enables replay/conversion. Conversion of a capability refusal returns no settlement rather than a synthetic function request or invented terminal cause. | Test |
| FR-032-AC-2 | IMPLEMENTED (IR-631): decode order, harness name, arity, byte width, malformed assertion block and the 8 MiB ceiling are asserted by tagged `tests/it/scalar_playback.rs` tests, and the refusal precedence across the setup steps, including the absent capability last, by `tests/it/scalar_replay_acceptance.rs`. The builder decodes actual routed-harness playback in persisted symbolic call order through the Kani output adapter; another harness name, missing/extra operand, wrong byte width, playback above the builder-owned 8 MiB per-harness ceiling or malformed assertion block yields the distinct typed refusal under the stated precedence before replay. | Test |
| FR-032-AC-3 | IMPLEMENTED (#757, #481, IR-631): inclusive endpoints with adjacent refusals, operator/literal operand decode and retained original limits are asserted by tagged `scalar_playback.rs` and `scalar_literal_operands.rs` tests, and the full FSL-admitted request from a real Kani witness by the ignored Kani-lane test `a_real_falsified_native_mutant_plans_observes_and_settles_diverged_failed` (`scalar_replay_real_kani_private.rs`). Each operand at its own lower or upper bound is admitted and the adjacent out-of-domain value is refused before replay. The admitted FSL inputs preserve the catalogued operator, operands, operand ranges, result range and harness limits. Another node/operation, altered operand schema or replay limit differing from the retained original generation context refuses; operand correspondence uses [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) AC-16. The mutant is built inside the crate by re-sealing (a crate-private construction; the generator never emits a falsifiable harness), and the observer is the cfg(test) CG helper `observe_staged_native_for_test`, not the driver. | Test |
| FR-032-AC-4 | IMPLEMENTED (#702, #741, IR-631): `ScalarReplayPlan::complete` refuses a changed staged byte, identity, harness, record, operand order, limit, source or package, and refuses the observation of a compiled arithmetic mutant, in tagged `scalar_replay_binding.rs`; observation of the artifact a real Kani run falsified is asserted by `a_real_falsified_native_mutant_plans_observes_and_settles_diverged_failed`: the staged bytes the driver executes are the bytes the plan staged. The driver's actual native observation of the proved generated oracle is required and tied to this operand vector, limits and retained staged artifact bytes; checked completion requires driver authentication. A bare outcome echo, missing observation, another artifact's observation or fresh regeneration that removes the arithmetic mutation refuses before FSL evaluation. Playback bytes and Kani falsification alone cannot supply a generated outcome. The mutant is built inside the crate by re-sealing (a crate-private construction; the generator never emits a falsifiable harness), and the observer is the cfg(test) CG helper `observe_staged_native_for_test`, not the driver. | Test |
| FR-032-AC-5 | IMPLEMENTED (#741, IR-631): the genuine FSL facade returns `Agrees` over the retained observation for each of the four operators in tagged `scalar_replay_residuals.rs`; a FSL `Diverged` result from a changed generated artifact is asserted by `a_real_falsified_native_mutant_plans_observes_and_settles_diverged_failed`. The public consumer executes the same proved generated artifact and invokes FSL between the builder and converter. FSL compares its actual native observation with authoritative exact operator evaluation using the four-operator projection owned by [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) AC-37, without adding refusal-cause or accounting-counter equality; changing the generated arithmetic while keeping original node/operator identity changes the measured parity result. `Undefined`, `Incomplete` and execution faults cannot be agreeing outcomes of this profile. No CG-local evaluator or replay verdict replaces FSL. The mutant is built inside the crate by re-sealing (a crate-private construction; the generator never emits a falsifiable harness), and the observer is the cfg(test) CG helper `observe_staged_native_for_test`, not the driver. | Test |
| FR-032-AC-6 | IMPLEMENTED (IR-631): tagged `scalar_replay_binding.rs` asserts that an absent report, an equal-claim report for another function, byte provision or replay budget, and a single changed native outcome, operand value, limit, occurrence or result range each refuse; tagged `scalar_replay_acceptance.rs` holds the genuine report fixed and changes the obligation, node, kind, operator and operand identity one at a time. For every `Diverged`, `Agrees`, `GeneratedFault`, `RefusedInput`, exact `Incomplete` and other `Refused` outcome, the converter compares the report's full claim to the retained sent claim and actual sent wire against the original proving context before conversion; a changed package/function/source/dependency or original limit refuses even with an equal claim. At the immutable-report/retained-binding boundary, an absent report, another result/run, or changing only the obligation, node, occurrence, kind, operator, operand identity/value/range, result range, limits or native outcome yields typed binding refusal and no settlement. Obligation identity equality or agreement alone cannot pass. | Test |
| FR-032-AC-7 | IMPLEMENTED (IR-631): the conversion is delivered by FR-032-AC-20 to FR-032-AC-24 (which own the mapping table below) and asserted over genuine FSL reports in `tests/it/scalar_settlement.rs` (tagged AC-7); the ignored Kani-lane test `a_real_falsified_native_mutant_plans_observes_and_settles_diverged_failed` (`tests/it/scalar_replay_real_kani_private.rs`, tagged AC-7 and AC-8) falsifies the re-sealed native `x + 1` arithmetic mutant with real Kani, plans its real playback, observes the same staged bytes natively, replays through the genuine FSL facade and asserts the FSL `Diverged` report settling to `Failed` (record: `docs/qualification/ir631-scalar-replay-real-kani-evidence.md`). FSL's divergence between generated and authoritative exact outcomes becomes a CG lowering fault and `Failed`; agreement despite Kani falsification becomes `Inconclusive(ScalarAgrees)`; native `Incomplete`/execution fault becomes `GeneratedFault` and `Failed` while exact `Incomplete` becomes `Incomplete(ResourceExhausted)`. `RefusedInput` preserves `invalid_runtime_input`; other typed FSL refusals follow the existing refusal map and non-fault refusals retain their code. This scalar route never returns `Reproduced`, `Refuted` or `Verified`. | Test |
| FR-032-AC-8 | IMPLEMENTED (IR-631): `scalar_settlement.rs` runs the `x + 1` fixture (input `Int[0,9]`, result `Int[0,10]`) through routed generation, plan, native observation and FSL with the arithmetic-mutant control, and derives the reachable exact sums from the generated identity's argument ranges and the result range from the generated harness, so it asserts that no out-of-result-range value exists; the real-Kani falsification, plan, same-staged-bytes native observation, FSL `Diverged` and `Failed` of the arithmetic mutant are asserted by the same ignored Kani-lane test (record: `docs/qualification/ir631-scalar-replay-real-kani-evidence.md`). `kani_obligations.rs` asserts the descriptor-level `[-1000,1000]` check described below over a synthetic transcript of a chosen pair; it reads no retained Kani playback. The real FSL-emitted `x + 1` with input `Int[0,9]` and result `Int[0,10]` exercises routed generation, actual Kani arithmetic-mutation playback and same-proved-artifact native observation, and its generated ranges and the absence of an out-of-result-range exact value are asserted. The bounded-addition case is the descriptor-level check on `kani_obligations::scalar_package`: it asserts operand bounds and the harness's checked result domain of `[-1000,1000]`, decodes a playback of an in-domain operand pair, refuses the adjacent out-of-domain operand, and derives that pair's exact sum outside the result range, which is never labelled a source violation. A FSL-emitted package for the `[-1000,1000]` sum is not constructible, because FSL's checker correctly refuses that source with `Unproved(Range)`, so native observation, FSL parity and a harness-assertion mutation of that case are neither required nor claimed. The mutant is built inside the crate by re-sealing (a crate-private construction; the generator never emits a falsifiable harness), and the observer is the cfg(test) CG helper `observe_staged_native_for_test`, not the driver. | Test |
| FR-032-AC-9 | ~~Retired hash-preimage criterion.~~ Its authoritative member-selection, positional-order, distinct-draw, missing-provenance and changed-member checks are carried by FR-032-AC-15. The retired identity-digest oracle is not reused. | Inspection |
| FR-032-AC-10 | ~~Retired shared-mint criterion.~~ IR-reader structural identity and actual FSL route conformance are carried by FR-032-AC-16. The retired parity encoder is not called. | Inspection |
| FR-032-AC-11 | ~~Retired claimed/recomputed-digest criterion.~~ Exact identity and retained-body mismatch refusal before comparison is carried by FR-032-AC-17. | Inspection |
| FR-032-AC-12 | IMPLEMENTED (IR-631): `tests/it/scalar_replay_acceptance.rs` remints the identity of a claim under the public owning mint and sends it to the real operator facade with an invented occurrence or graph child and with a false inline-literal value or singleton range; each is refused with the typed membership variant, never the obligation comparison. When a structurally self-consistent claim invents an application occurrence or operand child, or misstates an inline literal's value/singleton range, the consumer observes the corresponding merged typed membership refusal before structural claim comparison; a self-consistent string cannot admit invented metadata. | Test |
| FR-032-AC-13 | ~~Retired preimage-encoder failure criterion.~~ Missing or malformed authoritative identity/body refusal with no fabricated identity is carried by FR-032-AC-18. | Inspection |
| FR-032-AC-14 | IMPLEMENTED (IR-631): the function value-parity replay of `skeleton_spine.rs` and the frame and contract identity and replay tests of `state_frame_obligation_identity.rs` carry this criterion and pass unchanged with the scalar builder present. Adding the scalar builder/converter preserves existing function/clause carry-only behavior and function/frame identity encoding; none is redirected through scalar parity or changed by its positional argument rule. | Test |
| FR-032-AC-15 | IMPLEMENTED (IR-631; IR-648 and IR-940 Done): the AC-15-tagged `original_scalar_driver_executes_independent_repeated_draws_and_binds_real_qsl` asserts the body equals the IR reader's `scalar_application_operands`, two draws of one parameter stay distinct, and a changed operand range refuses with `BodyMismatch`; `scalar_actual_sent_context_and_every_driver_tie_are_independently_checked` asserts the changed package, path and producer-ordinal refusal; source-span invariance and missing or changed occurrence are asserted by `scalar_replay_residuals.rs`; `scalar_replay_acceptance.rs` asserts draw order that differs from identifier order and an unrelated enclosing parameter contributing no position. The admitted IR reader supplies the original application structural identity and authentic expression occurrence. CG typed generation supplies and retains the scalar kind and one argument for each operand position in actual draw order, with typed graph-child or inline-literal provenance and the harness range. Two draws of one parameter remain two entries. Changing a package, path or producer ordinal changes the structural identity; changing an included body member while the identity stays equal is caught by complete retained-body comparison and refuses. A source-span or native-outcome change alone does not alter the claim identity. Missing or ambiguous occurrence, operand provenance or scalar-kind retention refuses before replay; no identifier sort, node deduplication, invented ordinal or unrelated enclosing parameter passes. | Test |
| FR-032-AC-16 | IMPLEMENTED (IR-631): tagged `scalar_replay_binding.rs` asserts that the genuine FSL operator facade returns `Agrees` for the matching claim over the `x + x` fixture, and refuses a claim with a changed range or kind; `scalar_replay_residuals.rs` asserts acceptance of the matching claim for the other three operators and the inline literal. An independent fixture obtains the same application `NodeKey`/`CheckedNodeId` from IR admission and CG retention, checks the exact structural identity and complete positional body, and the actual FSL operator route accepts the matching claim. No CG-local identity derivation, copied encoder, stand-in verifier or synthetic acceptance passes. | Test |
| FR-032-AC-17 | IMPLEMENTED (IR-631): tagged `scalar_replay_binding.rs` asserts that a changed package, path or producer ordinal, or a changed body member under an equal identity, returns `ScalarBuildError::BodyMismatch`; `scalar_replay_acceptance.rs` asserts FSL's own `stale_dependency` refusal at the facade for a changed package, path or ordinal and for an identity FSL does not recompute. With a valid original claim retained, altering only the claimed package, path or producer ordinal, or changing one otherwise membership-valid retained body member while reusing the old structural identity, produces a typed stale-dependency/revision-mismatch refusal before scalar comparison. A body-only edit cannot pass because the node identity is equal. No claimed or recomputed digest is required. | Test |
| FR-032-AC-18 | PARTIAL (#702, IR-631): `core/scalar_authority.rs` asserts that zero or several expression occurrences refuse without inventing one, tagged `scalar_replay_binding.rs` asserts the plan refusals for a changed body, and `scalar_replay_acceptance.rs` asserts that a caller body missing a retained operand is refused against the retained body and that a record missing its kind or an operand identity is refused by the generator seal. The seal does not distinguish a missing member from any other record edit, and the typed single-variant `ScalarReplayBody.kind` has no absent state, so a generation-time absent kind or operand provenance (`ScalarAuthorityError::Operands`) is not driven (PLANNED). If the admitted IR read lacks a valid application identity or authentic occurrence, or CG typed generation lacks a required retained body member, the CG builder returns typed setup refusal without replay or fabricated identity. A caller string or usable sentinel cannot replace the absent authority. | Test |
| FR-032-AC-19 | IMPLEMENTED (IR-304 slice (b)). For a scalar identity with `guard_inputs`, the expected playback entry count is the operand count plus the guard-input count, and the guard entries follow the operands in `guard_inputs` order: an integer guard as one eight-byte `i64` and a Boolean guard as one byte. A short playback refuses as `kani_witness_arity_mismatch`; a four-byte integer guard entry as `kani_witness_width_mismatch`; a Boolean byte `2` or an integer guard value one outside its narrowed domain as `cg_scalar_witness_guard_out_of_domain`. The decoded operand vector sent to FSL excludes the guard values. An identity without `guard_inputs` decodes exactly as before. | Test (TC-047) |
| FR-032-AC-20 | IMPLEMENTED (IR-631; amended by QSL-4959). When the driver passes the genuine `OperatorParityReport` that `replay_operator_parity` returned, with the `VerifiedScalarSend` that `verify_sent` returned for the `ScalarSentRequest` it actually sent, to `CompletedScalarReplay::settlement`, the converter returns that report's `into_terminal_value()`. A missing report, another run's report, or a wire or replay budget different from the retained original context returns `ScalarBuildError::Report` or `ScalarBuildError::SentContext` and no terminal value. `CompletedScalarReplay::settlement` replaces `CompletedScalarReplay::settle`, which is removed with no retained alias or shim. Neither the converter nor any public scalar type names `KaniObligationIdentity`, builds a synthetic one or takes CG's V1 `ReplayPackage`. | Test |
| FR-032-AC-21 | IMPLEMENTED (IR-631; amended by QSL-4959). FSL owns the reading of `OperatorParityResult`: CG holds no `match` over it and no scalar settlement type, so no CG arm can relabel a result class. For every genuine report, the value equals `OperatorParityReport::terminal_value()`: `Diverged` and `GeneratedFault` give `Failed`; `Agrees` gives `Inconclusive(ScalarAgrees)` carrying that report's agreement; `RefusedInput` gives `Inconclusive(ReplayRefused)` carrying the refusal's own code (`invalid_runtime_input`); `Incomplete` gives `Incomplete(ResourceExhausted)`; `Refused` gives what `TerminalValue::from_replay_refusal` gives, which is `Failed` for a fault and `Inconclusive(ReplayRefused)` with the refusal's catalog code otherwise. Native `Incomplete` or an execution fault is `GeneratedFault`, never exact `Incomplete`. The route never yields `Refuted`, `Proved`, `Tested` or `Inconclusive(ReplayParity)`, which are predicate-route readings. | Test, Inspection |
| FR-032-AC-22 | IMPLEMENTED (IR-631). `scalar_run_terminal_value(&KaniExecutionEvidence, Option<TerminalValue>)` and `scalar_ir_outcome_terminal_value(&KaniOutcome, Option<TerminalValue>)` pair the settlement with the Kani outcome. A `Falsified` run or a `Counterexample` outcome with a settlement gives that value; an outcome of any other kind with a settlement returns `TerminalPairError::UnexpectedSettlement` and no value; an outcome with no settlement gives the same value as the ordinary entry point. `ReplaySettlement` and the ordinary map are unchanged. | Test |
| FR-032-AC-23 | IMPLEMENTED (IR-631). For a falsified run (`KaniRunOutcome::Falsified` evidence and a `Counterexample` IR outcome), omitting the settlement returns `TerminalPairError::MissingSettlement` and no terminal value from both `scalar_run_terminal_value` and `scalar_ir_outcome_terminal_value`. A converter refusal (AC-20) leaves no terminal value: the result of `settlement(...).ok()` for a missing report or another run's report, passed to either pair function, yields `MissingSettlement`; a refusal cannot be turned into a terminal record. | Test |
| FR-032-AC-24 | IMPLEMENTED (IR-631). `ScalarBuildError::setup_settlement` is an exhaustive `match` over every variant and, for `Authority`, over every `ScalarAuthorityError` cause. It returns `None` for a named unavailable capability, which FR-032 says is not relabelled a CG defect and gets no settlement: `Authority` caused by `Unavailable` (a routed `Implies` scalar, which has no operator-parity route: `src/kani/generate/scalar.rs` returns it), `Occurrence` (no unique expression occurrence; multi-occurrence replay awaits an owning generation change) and `Operands`, `ScalarBuildError::Operation` (a family with no integer operator-parity route), and `ScalarBuildError::UnavailableFamily` (a refusal on a family with no operator-parity route, wrapping the earlier cause: `plan` raises it for a body, artifact or playback refusal of such a family, so even a malformed playback of a routed `Implies` scalar gives no `Failed` record, while the capability refusal itself stays `Authority(Unavailable)`). It returns `None` for a binding mismatch against independently retained or driver-asserted context, where a `Failed` record could be written for the wrong obligation: `Authority` caused by `GeneratedArtifactChanged`, `BodyMismatch`, `Context`, `Artifacts`, `Observation`, `Report` and `SentContext`. It returns `Some(TerminalValue::Failed)`, returned unchanged by both pair functions, only for a failure this repository raised on a supported scalar family: `Playback` (decode, byte-width, arity and assumed-domain failure of the falsified run's own playback), `Staging`, `Identity`, and `Authority` caused by `Operation`, `Ranges` or `Record`. `Authority(Operation)` fires only when the generated node is not an application with an operation identity (`scalar_authority.rs`) or when the harness's operation differs from the admitted node's (`generate/scalar.rs`), an internal CG/IR inconsistency on a supported family, so its run must still reach a terminal record. A `None` leaves a falsified run with `MissingSettlement`. `BodyMismatch`, `Context`, `Artifacts` and `Observation` arise from `plan` or `complete` before the driver calls FSL; `Report` and `SentContext` arise from `settlement` after it. | Test |
| FR-032-AC-25 | IMPLEMENTED (IR-631): `src/replay/scalar_builder.rs` names neither `KaniObligationIdentity` nor CG's `ReplayPackage` (its `raw_package` parameter is `fsl_replay::ReplayPackage`), and `tests/it/scalar_settlement.rs` asserts both halves. A compiled end-to-end call of `generate_routed`, `OriginalScalarContext::plan`, `ScalarReplayPlan::complete`, `CompletedScalarReplay::request`, `CompletedScalarReplay::settlement` and `scalar_run_terminal_value` uses only `ScalarObligationIdentity`, and a source scan finds no `KaniObligationIdentity` or CG `ReplayPackage` token, and no `settle` method, in the scalar builder module or its public re-exports. | Test |
| FR-032-AC-26 | When a retained division-family identity is replayed, the builder checks source recompilation using the original root lock's division selection through FSL's checked selection owner. The builder carries the selected operator, law where required, operand order and result bounds to the existing FSL operator parity request. The driver retains an observed domain refusal's original kind, selected member where applicable and both endpoints in the native observation. After admitting the operands, FSL binds that payload to the authenticated claim before projecting it. A mismatched kind, member or endpoint produces a generated execution fault on admitted inputs. The existing report binding and terminal conversion apply. | Test (TC-047) |

## Intent and Existing Coverage

This table separates delivered native input-binding evidence from complete
proof-driven pipeline qualification; it is not a computed test matrix.

| Intent | Existing authority and measured tests | Remaining gap |
|---|---|---|
| Real routed scalar generation | [FR-022](../../routed/functional/FR-022-routed-generation.md) AC-2/10/13/15; `tests/it/routed_generation.rs` carries those trace tags | `OriginalScalarContext` binds the retained body; the same-proved-artifact pipeline remains Planned under IR-631 |
| Typed ordered playback and domain validation | [FR-016](./FR-016-witness-native-replay.md) AC-1/2/5/8; surviving `skeleton_spine.rs` tests exercise native replay with a direct identity fixture. The removed `kani_witness_join.rs` and `kani_argument_order.rs` were V1-only historical controls. | Native scalar schema/operator inputs are exercised in `scalar_replay_binding.rs` and `scalar_replay_residuals.rs`; full proof-driven qualification remains Planned under IR-631 |
| FSL refusal and terminal reading | [FR-016](./FR-016-witness-native-replay.md) AC-9/10/11/12 and [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md) AC-1/10/13; `skeleton_spine.rs` and `terminal_map.rs` cover existing replay paths; AC-12 remains planned in the replay index | Native actual-sent/report ties are exercised in `scalar_replay_binding.rs`; complete scalar vector coverage remains Planned under IR-631, and predicate violation/parity does not establish it |
| Missing settlement produces no terminal value | [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md) AC-15; `tests/it/terminal_map.rs` | Scalar route: `scalar_run_terminal_value` and `scalar_ir_outcome_terminal_value` with no settlement (FR-032-AC-23, implemented in `tests/it/scalar_settlement.rs`); FR-029-AC-15 itself is unchanged |
| Driver calls FSL between public typed builder and converter | `scalar_replay_binding.rs` and `scalar_replay_residuals.rs` execute the native observation and real FSL operator entry | The complete same-proved-artifact pipeline in [TC-047](../matrix/TC-047-routed-scalar-replay-binding.md) remains Planned under IR-631 |

## Prerequisites and Implementation Status

The generation authorities are [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md)
AC-37 and AC-16. Existing source-inspection and real-backend tests of those criteria are not
new scalar-replay coverage. The input limits-context record and scalar decode ceiling are new
adapter obligations; no such context is claimed present in `ScalarObligationIdentity` today.

The emitted increment fixture's result range is `Int[0,10]`, as
[FR-022](../../routed/functional/FR-022-routed-generation.md) AC-15 and
`tests/it/routed_generation.rs` record. It supplies no result-range-refusal witness. The separate
addition descriptor already accepted by `tests/it/kani_obligations.rs::scalar_package` has
operand/result bounds `[-1000,1000]`, and `(600,600)` giving `1200` illustrates an exact result
outside the result range. FSL's checker refuses the source
the equivalent FSL function (two parameters and a result each declared `Int[-1000, 1000]`, with the body `x + y`) with
`Unproved(Range)`, and a result range wide enough to compile leaves no operand pair outside it, so
no FSL-emitted package carries an admitted pair with an out-of-result-range exact sum. That case
is therefore the descriptor-level decoder and harness check of FR-032-AC-8 only; no hand-edited
emitted package or fabricated source identity substitutes for the admission, and no native
observation of that case is claimed.

The merged FSL `FR-357` and `fsl-replay/src/scalar.rs` expose
`replay_operator_parity`, `OperatorClaim`, `OperatorParityReport`, `NativeOutcome` and the
scalar result/terminal readings above. The public facade call is
`replay_operator_parity(wire, claim, replay_limits)`, with `ReplayLimits` last as amended
by merged FSL change #645. That input-byte guard is separate from the claim's `ScalarLimits`
for exact evaluation; `ReplayLimits` is not an `OperatorIdentity` member. Retain both original
contexts rather than invent a claim field or use an unretained default. The operator entry recompiles the original source,
checks `package_id`, and validates scalar-node/operator membership in the selected enclosing
function; it does not replay that function as a predicate. `OperatorClaim.identity` carries the obligation identity; the driver separately retains
the staged artifact bytes used to authenticate its native observation.
On measured merged FSL change #650, `OperatorParityReport::claim()` exposes
`OperatorIdentity` on every outcome and `ValueParityReport::claim()` exposes `ValueIdentity`;
FR-357 AC-13 specifies full-claim retention. The
operator report retains the obligation, node, operator, operands/ranges, result range, limits,
occurrence and kind even when request decoding or context validation refuses. The current full claim also retains the native outcome; an obligation-only
comparison cannot pass. The native binding tests below exercise these public
interfaces; they do not supply proof-driven pipeline qualification.

The complete proved-artifact route has these explicit **CODE gates**. Native
constructor/replay controls exercise the CG seams without closing that pipeline:

1. CG's consumer must conform to the merged full-claim report API. For this operator slice
   the full claim is the retained obligation identity, scalar node/occurrence, kind,
   operator, ordered operands with identities/ranges, result range, retained limits and native
   outcome. Compare it before settlement on every outcome. The driver separately compares its
   original artifact bytes with the receipt before checked completion; FSL never receives them.
   The merged function-parity report does not authorize CG function-parity implementation here.
2. CG generation must retain the authoritative scalar metadata needed by the positional
   checked claim body and original renderer-limit/proving record. Unique authentic occurrence, typed positional operand identity/range/provenance access
   (IR-648, Done) and the typed scalar-family implementation/retention are delivered (#481, #702); only their full-pipeline use remains a gate.
   CG must take the structural application identity and authentic occurrence from the IR reader,
   retain the typed scalar kind and positional body from CG generation, and compare the complete body even when the node identity is unchanged, and prove matching-claim
   acceptance and mismatch refusal with actual FSL. CG must validate retained graph-child ranges
   against the proving schema.

3. The driver must implement same-proved-artifact execution and observation authentication;
   CG must supply the retained generation/proving record and checked completion/conversion seam,
   including the actual sent original replay wire/context, independently of full-claim equality.
   FSL never sees or authenticates the artifact; carried structural identity equality alone is insufficient.
4. CG's converter/settlement representation must consume the measured legal scalar terminal
   readings only after full-claim and retained-run comparison. Existing predicate disagreement
   or a fabricated scalar cause must not stand in for that conversion.
5. AD-002 R-7 stays in force: retain the **original** proving `call_site` package identity and
   source bytes; FSL recompiles them, checks the same `package_id`, and validates scalar
   node/operator membership in the selected function. Retain the proving source/package tie;
   neither fresh oracle generation nor a synthetic predicate selection substitutes for it.

AD-002's existing CG replay-call list still constrains CG: the planned builder makes no execution
call, and the driver executes the generated artifact and separately calls FSL's public scalar replay
facade. This contract neither adds a fourth CG executor nor claims a new call-site selection. The merged operator facade retains R-6/R-7; actual CG and driver conformance remains gated,
and this document grants no architecture exception.

Status is stated per criterion. AC-18 is **Partial**: the merged
native tests (#702, IR-631) assert the CG-side checks its row names, and the
rest of the row stays Planned. AC-1 to AC-8, AC-12, AC-14 to AC-17 and AC-20 to AC-25 are **Implemented** (IR-631; AC-3 to AC-5, AC-7 and AC-8 including the real-Kani half), as is AC-19 (IR-304 slice (b)); AC-9 to AC-11 and AC-13 are retired. The IR-648 and IR-940 gates are closed (both
Done); the remaining gate for the whole route is the driver's same-proved-artifact execution
(the driver's E9 run, IR-610), which calls FSL between the builder and converter. `ScalarBuildError` has no unsupported-capability variant of its own; a family outside the profile surfaces as `Authority` caused by `Unavailable`, `Occurrence` or `Operands`, or as `ScalarBuildError::Operation`, and any earlier refusal on a family with no operator-parity route is wrapped in `ScalarBuildError::UnavailableFamily`, which settles nothing. The merged function-level declared-parameter parity route is outside this operator-level CG contract.

The builder's operand-domain check precedes every replay, as
[FR-024](./FR-024-counterexample-envelope-intake.md) already requires. A decoded value outside
the Kani assumed domain is a CG setup defect and `Failed`. FSL's own range validation is an
envelope backstop whose non-fault refusal keeps its FSL code; it does not authorize bypassing
the CG check. The existing envelope and architecture requirements remain authoritative while the
scalar route is gated.

## Dependencies

- **Upstream**: [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) owns the proved
  projection and literal bindings; [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md)
  owns capture bounds; [FR-022](../../routed/functional/FR-022-routed-generation.md) supplies scalar
  identities; [FR-024](./FR-024-counterexample-envelope-intake.md) owns FSL envelope submission;
  [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md) owns terminal readings;
  CG owns the scalar structural claim retention and producer/converter contracts; the driver owns observation
  authentication; QSL-641 owns the amended full-report claim API. Measured FSL FR-357 owns exact
  evaluation, original-package validation and scalar terminal causes. IR-648 in Contract IR
  owned the typed `CheckedPackageV2` scalar operand accessor and is Done.
- **Related**: [FR-016](./FR-016-witness-native-replay.md) owns existing playback/function replay
  rules; [AD-002](../../assurance/AD-002-cg-fsl-replay-seam.md) retains FSL evaluation ownership.
- **Downstream**: [TC-047](../matrix/TC-047-routed-scalar-replay-binding.md), planned public
  consumer and real-backend evidence for IR-631; driver E9 calls the admitted FSL seam once
  its prerequisites are resolved.

## Native Input-Binding Evidence

`tests/it/scalar_replay_binding.rs` exercises repeated parameter draws and
actual driver/FSL ties. `tests/it/scalar_replay_residuals.rs` adds every current
integer operator, distinct parameters, an occurrence-qualified inline literal,
source-span invariance, independently observed result changes and missing-body
refusals. The subtract and multiply paths consume the catalogue identities
`filament.op.integer.sub` and `filament.op.integer.mul` stated above.

These are real native executions and owner replay calls, not proof receipts.
The complete same-proved-artifact falsification pipeline remains Planned under
IR-631. The AC-15 through AC-18 requirement text remains unchanged; native
input-binding evidence alone does not upgrade whole-pipeline status.
