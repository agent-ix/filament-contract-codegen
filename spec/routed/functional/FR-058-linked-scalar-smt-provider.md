---
id: FR-058
title: "Execute SMT obligations through the linked provider"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-026
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-045
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/ADR-002
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-1065
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-1064
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-950
    type: depends_on
  - target: ix://agent-ix/filament-contract-ir/FR-380
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-349
    type: depends_on
---
# FR-058: Execute SMT obligations through the linked provider

## Description

When an admitted item is negotiated to the SMT provider, CG SHALL obtain the
item's canonical query from FSL and run cvc5 through the existing bounded
solver mechanism. CG owns invocation and evidence association. FSL owns
query semantics, model decoding, native replay, core certificate checking
and final settlement for value, temporal, refinement and two-run items.

## Inputs

The FSL FR-950 request and paired target, IR's admitted typed projection,
the negotiated exact capability and mode, the obligation form and FSL's bound
query or query group. Execution uses the configured cvc5 executable, optional
Z3 configuration, caller deadline, cancellation and finite process limits.

## Outputs

One per-item disposition or CG-authenticated solver evidence, then the result
returned by FSL's owning settlement API. Retained evidence includes original
package/target/item/occurrence association, exact query bytes, distinct
invocation attempt, solver selection, limits, completion, bounded raw streams,
status and the model/proof bytes emitted by that invocation.

## Behavior

### Linked adapter and negotiation

CG SHALL place SMT orchestration in one linked adapter following
[FR-026](./FR-026-backend-adapter-contract.md) and
[ADR-002](../../decisions/ADR-002-backend-adapter-boundary.md) Q4's owning
closed-seam review. This requirement creates no new enum variant, provider
wire shape or generic process-provider host. `Process(BackendId)` remains
the driver's hosted provider and SHALL NOT become CG's linked solver arm.

CG SHALL construct the matched linked engine and FSpec FR-349 descriptor with
backend identity `smt` and FR-331 tool identity `filament-contract-codegen`
at the linked package version. Executable probes run only for selected
obligations. The descriptor advertises qualified capability, mode and
obligation-form combinations. Negotiation and FSL's checked target selection
test these combinations before encoding or launching. cvc5 is primary and Z3
is an optional same-query cross-check in that engine. The value subset is FSL
[FR-1065](ix://agent-ix/filament-spec-language/FR-1065)'s declared syntax.
It includes authentic div/rem/mod scalar-operation definedness with an
unbounded Integer result and total linear operands or guards, plus the exact
FR-346 universal integer-set fragment encoded and replayed by FSL. The same
descriptor SHALL advertise `value-validity` in both bounded and unbounded
modes. An authored finite claim in the encoded fragment SHALL retain the
original parameter or collection element bounds through encoding and replay.
A form outside the encoded fragment is unsupported with
the existing located cause and warning. Invalid package/item/target binding
retains invalid-request; a bounded-only candidate retains requires-bound for
unbounded Integer rather than inventing an interval. One unsupported item
does not rewrite another item's accounting or selection.

CG SHALL ask FSL to encode the exact request item and its authenticated target,
including its original profile, selected definitions, result context, path
guards and ordered parameters. A typed FSL refusal SHALL be returned unchanged
with no process invocation. CG SHALL NOT print its own scalar formula, duplicate
arithmetic/definedness semantics, import FSL's private spine or synthesize a
solver verdict.

The adapter SHALL dispatch each qualified temporal, refinement or two-run
target using its existing FSL query and settlement APIs. It retains each
query role, exact bytes and distinct invocation attempt with the checked source
or package binding. For temporal queries CG submits bounded or inductive
evidence to FSL's exact-query certificate checker. For refinement it uses the
FR-045 Base and Step handoff. For two-run work it carries the FSL-encoded
product and instance into the existing hyper settlement. An SMT SAT response
supplies candidate counterexample data to the appropriate native replay.
An outcome that requires a model or checker rule outside the qualified
fragment preserves the owning typed refusal or inconclusive result.

### Bounded invocation and immutable association

CG SHALL reuse [FR-045](./FR-045-hyper-smt-induction-map.md)'s
`run_solver_query` and existing bounded process mechanism. Scalar association
uses the existing original package/claim/occurrence identities and exact FSL
bytes, with a fresh attempt for each invocation. A scalar obligation SHALL NOT
be represented by a fabricated temporal product or induction depth: where the
current temporal selection shape cannot carry a scalar selection, its owning
typed API must be extended under the same runner, not copied into a second
launcher. Temporal and refinement handoffs retain their existing shapes.

CG SHALL invoke the selected executable directly with its retained argument
vector and exactly FSL's query on stdin. Model or Alethe capture SHALL be
selected in solver arguments without modifying the query or appending a second
script. A completed successful process with exactly one recognized status may
supply response evidence. Model/proof fields SHALL be slices or decoded framing
of that invocation's bounded stdout, with raw bytes retained for audit; no bytes
may be taken from stderr, caller assertions, fixtures or another attempt.
Malformed/truncated framing, contradictory statuses, error output, nonzero
exit or an absent response yields typed non-proof evidence. A present empty
proof remains distinct from an absent proof. FSL, not CG, interprets parameter
assignments and certificate rules.

Every handoff SHALL compare the expected package and dependency selection,
request position and exact requirement occurrence, scalar target/profile/law/
guard/parameter binding, query bytes and invocation attempt before FSL is
called. Caller-created records without CG's authenticated process association
are insufficient. A stale or swapped record, missing field or changed query
returns typed association failure and no proof-bearing handoff, including when
the formula bytes happen to match those of another claim.

### Limits, cancellation and settlement

The shared runner SHALL enforce FR-045's finite input-byte, wall-clock,
captured-output and hard memory limits for every owned solver process. The
effective memory ceiling is the smaller of 16,000,000,000 bytes and any caller
cap. It retains the original missing-tool, host refusal, stop, cancellation,
malformed or missing response, and process failure causes. Time, capture,
memory and cancellation stops terminate the owned child process group and
provide typed non-proof evidence. Input excess stops before spawn. The two
bounded version probes and their checked identity follow FR-045. Solver
process limits SHALL NOT become parameter domains or native scalar limits.
The original provider deadline bounds encoding, probes, primary execution,
optional cross-check and handoff. The same FSL query time allowance applies to
cvc5 and Z3 within that deadline. Only a qualified cvc5 resource-out response
under the configured step bound records `smt.max_solver_steps` as a named
stop. Linked execution does not reuse the separate plugin transport ceilings
as semantic bounds.

FSL retains its encoding, decoding, certificate and replay meters and
cancellation outcomes. CG SHALL preserve those causes on handoff instead of
reclassifying them as solver failure. In particular, the adapter SHALL carry
the original mutable request `OutputAdmission` through FSL
[FR-1065](ix://agent-ix/filament-spec-language/FR-1065)'s fallible provider
handoff without creating a fresh/default owner or resetting its counters. FSL
projected-node refusals SHALL propagate unchanged to the `AnalyzeRefusal`
boundary, preserving the `OutputAdmissionFailure` variant and exact `limit`,
`consumed` and `requested` fields. FSL now admits model bytes from its builder
storage owner before allocation. Its native storage stops remain distinct
from projected-node refusals and must not become partial assignments.
In particular `unknown` is inconclusive;
wall-clock/input/output stops remain incomplete; memory stop remains
inconclusive; missing tool is unavailable execution; mechanism failure is
failure. None is unsat. The ordinary FSL negotiation path, with no registered
scalar provider, retains pending/unsupported item accounting and never reaches
the solver runner.

CG SHALL submit `sat` with its same-invocation model only as candidate evidence
to FSL's scalar decoder and native replay. Only FSL's reproduced violation may
settle refuted; a replay mismatch retains replay-parity inconclusive. CG SHALL
submit `unsat` and optional emitted proof bytes as proof evidence, without
declaring certified. This initial scalar slice has no core certificate basis
and its successful unsat evidence remains uncertified. The ordinary route
accepts an unsat proof candidate only from the version-qualified cvc5 primary
invocation associated with that exact query. Existing temporal/refinement
certificate wrappers SHALL NOT be used as scalar certificates. FSL's
certificate and RequireCertified policies own the eventual proof label/result.

When the caller requests independent checking, configured Z3 SHALL receive
the exact same FSL bytes and scalar association with
its own process attempt, under the same configured process ceilings and the
remaining overall deadline. It SHALL NOT be another candidate, reconstruct a
formula, select a smaller domain, replace cvc5 or upgrade certification. The
full FSpec [FR-349](ix://agent-ix/filament-specification/FR-349) settlement table
applies: agreement preserves the eligible primary result; uncertified
proof/refutation disagreement is inconclusive; a core-certified proof retains
certification and the allowed cross-check field; certificate rejection and
replay mismatch retain their own causes regardless of Z3. Unconfigured or
probe-unavailable Z3 gives the absent-cross-check warning without holding or
turning the primary unsupported. A completed Z3 unknown remains an inconclusive
cross-check verdict, distinct from probe absence. Non-success primary results
are never rescued by Z3. CG SHALL retain raw run evidence while serializing
only the result/accounting fields the existing provider contract permits.

Ordinary execution SHALL skip optional alternate-solver runs. It SHALL
request proof bytes only on routes whose primary result requires proof
validation. The linked temporal and refinement routes that support a
native unchecked result retain the primary solver outcome without
requesting those optional bytes.

## Authored integer induction

The linked provider SHALL dispatch a selected authored induction through FSL's
induction query and settlement interface. Codegen SHALL pass the exact bytes
and typed part identity of each FSL query to the shared bounded cvc5 runner.
Proof invocations use strict Alethe rewriting and retain only proof or model
bytes from their own complete invocation. Each invocation has a fresh attempt.
FSL controls query eligibility, checks the complete Base and Step proof set,
and replays any property counterexample. A dedicated Base or Step witness
query can supply a model for replay, and cannot supply proof evidence.

Grouped proof and dedicated witness invocations for one item SHALL share fixed
input and captured-output allowances, the original caller cancellation and
one absolute deadline. Both output streams SHALL charge the same retained-byte
allowance during capture. The original absolute deadline applies before spawn.
FSL retains the request's value bounds, live builder storage, output admission
and witness limits across query preparation and settlement. Codegen SHALL hand
off the original cancellation cause and typed resource or process stops
without proof credit.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-058-AC-1 | A source-checked holding DIV-14 item and mutated-divisor violation pass exact negotiation, obtain distinct actual-obligation queries from FSL and execute real configured cvc5 through the shared runner; unsat is offered as proof evidence, sat only as candidate evidence and refuted is obtained only from FSL replay. A canned contradiction/model does not qualify. | Test |
| FR-058-AC-2 | Out-of-fragment quantifier/recursive/rational/object/state items, bounded results, nonlinear products and division-dependent operands/guards keep typed unsupported with no process; invalid binding keeps invalid-request; unbounded Integer against bounded-only support keeps requires-bound. A false reachability guard yields unsat, a source guard above 2^100 remains in the exact query, and unsupported accounting does not shift another request's target. | Test |
| FR-058-AC-3 | Captured stdin equals FSL's retained bytes exactly. A changed package, dependency, request index, occurrence, profile, law, guard, parameter selection, attempt or query fails handoff association; swapping two valid same-byte records cannot pass. No model/proof supplied outside the recorded successful invocation passes authentication. | Test |
| FR-058-AC-4 | Real solver captures with parameter entries reordered and magnitudes above 2^100 reach FSL unchanged; missing/malformed/nonintegral/duplicate model controls retain FSL's typed decoder failures. A model that replays holds produces replay-parity inconclusive. Saved replay succeeds with solver launch forbidden and tools absent. | Test |
| FR-058-AC-5 | Missing cvc5, unknown, no status, contradictory statuses, nonzero exit, input/time/capture/memory stop and cancellation preserve their typed outcomes and never prove/refute. Input excess launches nothing; cancellation/stop leaves no owned child running. Encoding/model/replay exhaustion retains its FSL owner. When a request already consumed its last projected node, the next query propagates FSL ProjectedNodes with the exact limit/consumed/requested fields through AnalyzeRefusal without replenishing funding or launching the solver. Model allocation belongs to the FSL builder storage owner. The whole call never resets its deadline between phases. | Test |
| FR-058-AC-6 | An opted-in Z3 comparison sees byte-identical query and original scalar binding with a distinct attempt. Every FSpec FR-349 cross-check table row is exercised, including missing/probe-failed Z3 warning, completed unknown/disagreement, certificate rejection, replay mismatch and a primary failure with successful Z3. No Z3 verdict rescues failure or certifies a proof. Ordinary execution does not launch the alternate. | Test |
| FR-058-AC-7 | Unsat without scalar core-checker acceptance remains uncertified and RequireCertified makes it inconclusive. A rejected certificate retains certificate-rejected despite Z3 agreement. Temporal depth/product certificate fabrication is refused; neither runner nor adapter constructs a terminal proof status independently. | Test |
| FR-058-AC-8 | Inspection finds one shared bounded launcher, FSL-owned scalar encoding/decoding/replay, one linked adapter seam and no CG Process execution arm or new provider wire member. Scalar evidence and source-backed parity are reported separately from the still-required unbounded-quantifier and broader parity obligations. | Inspection |
| FR-058-AC-9 | The registered linked provider runs the two FSL-owned authored induction parts using strict Alethe. The correct fixture and a broken fixture travel through source and compiled-package public requests. The correct case settles proved only after FSL checks both exact certificates. The broken case settles refuted only after native replay of a Base or strictly descending Step witness. Unsupported selected induction forms launch nothing. Ordinary scalar dispatch retains its existing selection and behavior. | Test |
| FR-058-AC-10 | Both grouped parts and any dedicated witness runs use distinct attempts and their exact typed FSL parts. A dedicated witness result or a malformed or incomplete process response cannot supply a proof part. Each selected scalar, authored induction, temporal, refinement or two-run item uses one input and capture allowance and one absolute deadline across primary and alternate probes, queries and continuations. Input admitted for an attempt and captured stdout and stderr consume the item's allowance even when the attempt fails. A remaining allowance that cannot fund the next invocation prevents its launch. The original cancellation applies throughout. | Test |
| FR-058-AC-11 | The registered adapter uses the FR-045 runner for both probes and queries. The checked primary and alternate solver versions are associated with their own executions, and a failed probe starts no query for its solver. A started query that fails still supplies a terminal item through the existing provider handoff. Its process failure remains distinct from a probe refusal, a named step stop and a bare unknown. For each linked SMT form, accounting carries the one unambiguous checked Z3 identity from the item's started query records, including when the terminal reports disagreement, stop or primary failure. Unconfigured, probe-refused and unstarted Z3 runs supply no alternate tool identity. The result comparison remains independent. | Test |
| FR-058-AC-12 | The `smt` linked engine and descriptor are constructed together. An authored bounded value claim in FSL's encoded fragment negotiates to the same descriptor as its unbounded counterpart and retains its exact finite domain. Checked value, temporal, refinement and two-run selections reach the corresponding FSL query and settlement APIs through that engine. Every advertised fragment has an actual configured-tool witness. A refused form launches neither solver, and a foreign query or attempt supplies no proof or counterexample evidence. | Test |

## Retired test cases

- `one_below_sat_model_funding_preserves_failure_after_solver_launch` depended
  on the removed FSL `OutputAdmissionFailure::OutputBytes` variant. Model
  bytes are reserved by the FSL execution context's storage owner, while
  request `OutputAdmission` now owns projected nodes. The linked-provider
  test `precharged_projection_limit_is_retained_before_solver_launch`
  covers unchanged propagation of the current request-owned failure.

## Dependencies

IR [FR-380](ix://agent-ix/filament-contract-ir/FR-380) owns typed admission;
FSL [FR-1065](ix://agent-ix/filament-spec-language/FR-1065) owns scalar
query/settlement and [FR-950](ix://agent-ix/filament-spec-language/FR-950)
owns request construction. FSL FR-315 and FR-314 own canonical temporal and
refinement queries and proof checks. FSL FR-182 owns two-run settlement.
