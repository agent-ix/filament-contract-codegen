---
id: FR-019
title: "Settle every capability claim at one negotiation point"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-290
    type: references
  - target: ix://agent-ix/filament-specification/FR-838
    type: references
  - target: ix://agent-ix/filament-specification/FR-776
    type: references
  - target: ix://agent-ix/filament-specification/FR-272
    type: references
  - target: ix://agent-ix/filament-specification/FR-331
    type: references
  - target: ix://agent-ix/filament-specification/TC-271
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-288
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-029
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-335
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-036
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-029
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-018
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-019
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-020
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-021
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-022
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-023
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-025
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-026
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-027
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-008
    type: references
---
# FR-019: Settle every capability claim at one negotiation point

## Description

When a backend provider envelope requests claims of this generator, the
generator shall settle each requested item at exactly one point, a `negotiate_*`
arm over a closed backend kind, and shall settle no capability anywhere else.

For production FR-330 consumption, the typed IR form and item accounting used
by this arm come from the one admitted ContractPackage under
[FR-039](../../core/functional/FR-039-contract-package-consumption.md).
The original checked graph cannot override a package refusal or represented
form.

For a V2 scalar claim, form preflight is per driver item and per selected
result occurrence. Its typed input shall identify the admitted ContractPackage,
the requested scalar node, that node's exact `expression` application occurrence,
and its optional direct `numeric.narrow` conversion occurrence with the
conversion's context root. The ContractPackage's source package identity shall
match the admitted checked source; the selected occurrences shall be in its
source correspondence. This selection is the same one FR-022 later passes to
FR-049 result-context generation, not a package-wide search for a bound.

AD-016 places generic capability negotiation here. The linked implementation
path consumes the FSL validation and selection described below, with
Codegen checking the selected candidate's advertised domains and mode.
The closed dispatch boundary holds only
when adding a backend kind is a compile error everywhere the new kind must be
handled; an open set of negotiate functions gives the same behavior at run time
and none of the enforcement, because a new kind simply has no settlement and
nothing says so.

## Inputs

- The in-process CG view of the FR-331 envelope: its contract version, its
  capability vocabulary, the registered backend descriptors, and the request
  items. Each CG-owned `BackendDescriptor` carries a typed `ProviderOrigin`
  (`Linked` or `Process`)
  beside its identity, advertised (kind, mode) pairs, and the FR-331 manifest's
  advertised `domains` and optional `bounds`. The manifest's `bounds` are run-limit defaults, not
  admission limits; the process arm does not compare their numbers with item
  proof bounds (FSpec FR-331). An absent `bounds` member remains absent in the CG
  descriptor; a present empty map remains present and empty. The driver copies
  `domains` and `bounds` from the same FR-331 manifest descriptor as the advertised
  pairs; FSL's route descriptor carries
  advertised pairs but no `domains` or `bounds`. QSL-654 owns the matching
  PV-4 wording update.
  The FR-331 registry snapshot supplies unique backend identities; FR-290's
  registration stage establishes that invariant. At CG's public API, a
  caller-supplied manifest that repeats an identity violates this input
  precondition, even when the two descriptors are identical.
- Per request item: its one required FR-290 capability kind, its extent and
  that extent's `bounded` or `unbounded` classification, the backend the caller
  names when it names one, its typed IR tag/form, and its `candidates`. The
  typed IR tag/form is the form lowered from the admitted checked item; it is
  an in-process negotiation input, not a new FR-331 wire member. For a bounded extent the arm
  reads `extent.bounds[].kind`, the domain kind of each substituted `ProofBound`
  (FSpec FR-331; QSL-654 owns the producer); for an unbounded extent it reads
  `extent.domains[].kind` and `finite_bound_available`.
- `candidates` is read, never computed. The `filament-spec-language` registry
  computes it under FR-290's candidate-set rule; this generator is the consumer
  on the far side of that seam.
- On the admitted FR-330 package path, the full lowering-position sequence may
  include an excluded accounting-only position. The FR-331 envelope contains
  one item for each bound driver item only, in that order. Excluded positions
  keep their driver indexes but supply no envelope item or capability claim.

## Outputs

- One disposition per requested item: `supported`, `requires-bound`,
  `unsupported` (warned) or `invalid-request`.
- A typed cause for every disposition that is not `supported`, drawn from the
  FR-290 vocabulary and naming the offending backend or candidates where that
  vocabulary requires it.
- For a manifest that repeats a backend identity, a whole-envelope
  `EnvelopeRefusal::ManifestRepeatsBackendIdentity { identity: String }`.
  The refusing negotiation call returns no item settlements.
- For the Kani function-application preflight's internal FR-330 package read,
  a `Refused` or `Incomplete` result ends the whole negotiation with, respectively,
  `EnvelopeRefusal::ContractPackageReadRefused { refusal: ContractPackageRefusalProjection }`
  or `EnvelopeRefusal::ContractPackageReadIncomplete { incomplete: ContractPackageIncompleteProjection }`.
  The CG-owned projections retain the reader's public diagnostic data. The call
  returns no item settlements or artifact.
- A Kani arm that does not discharge an admitted IR form uses
  `unsupported_projection`/`unsupported-requested-capability` and names the
  typed form and Kani candidate.
- No artifact for an item settled `unsupported`, `requires-bound` or
  `invalid-request`.

For an unsupported IR profile entry, IR FR-029 owns the absence of an artifact,
`KaniOutcome` and `TerminalValue`; CG settlement emits no such result.

## Behavior

**Note:** FR-290:258-260 says that when an identity's admitted registrations
carry equal manifests, "the registry SHALL hold that identity once, with that
manifest" and "a repeat is not refused." FR-290:261-265 says that differing
manifests cause the registry to refuse every registration of that identity and
hold none of that identity; FR-290:274 and :315-316 leave other identities
eligible. FSL's registry snapshot therefore holds each backend identity at
most once (FR-290:258-265; FR-331:57), so no driver-built FR-331 manifest
repeats an identity. At CG's public API, a caller-supplied manifest can violate
that precondition; CG's typed refusal defends it rather than establishing it.

- If the manifest contains a second descriptor of any backend identity, then
  the generator shall refuse the whole envelope with CG-owned
  `EnvelopeRefusal::ManifestRepeatsBackendIdentity { identity: String }`.
  The generator shall compare identities as exact case-sensitive strings.
  The generator shall treat the entire CG `BackendDescriptor`, including `ProviderOrigin`,
  as the descriptor; both identical and differing descriptors repeat an
  identity. The generator shall return only the repeated identity in this
  refusal, with no string cause and no manifest or digest payload, and shall
  preserve `negotiate_backend_provider`'s
  `Result<Vec<ItemSettlement>, EnvelopeRefusal>`.
- If several identities repeat, then the generator shall report the
  bytewise-first repeated identity, independent of manifest order or
  adjacency. The generator shall check contract version and capability
  vocabulary before detecting repeats, so a bad vocabulary retains
  `EnvelopeRefusal::InvalidCapability` and no kind is read.
- For items reaching Codegen, the generator SHALL apply the selected
  registration's generic domain and mode checks under FSpec FR-711, then the
  backend-specific check where needed, dispatched through one `negotiate_*`
  arm per variant of a closed enum with no catch-all arm. A specific arm with no
  dispatch shall fail to compile. The public item entry `negotiate_item(manifest,
  item)` settles one item; the item carries a backend-specific form only when
  its single candidate's arm reads one.
- While settling an admitted FR-330 package, CG SHALL check the envelope item
  count against bound driver items (`DriverItem` positions), excluding
  accounting-only positions and context roots. CG SHALL settle only those bound
  items and SHALL put each item's original driver index in both the outer
  `ContractItemSettlement.request_index` and nested
  `ItemSettlement.request_index`, independently of its FR-331 envelope item
  position. CG SHALL NOT classify, run Kani preflight, negotiate or emit a
  disposition for an excluded position, even if its accounting record is
  `lowered`.
- The generator shall refuse an envelope whose `capability_vocabulary` is not
  exactly `filament.capability-kind/v1`, or is absent, as
  `invalid_capability`/`unsupported-version`, and shall read none of its kinds.
- For generic negotiation, the generator SHALL apply FR-290's rules in order.
  Check for an absent or unknown kind, then its applicability to the checked
  declaration family, then an absent extent classification. Apply the
  candidate table top row first. The first matching rule settles the item.
  The linked implementation path uses the FSL validation and selection below.
- In the generic candidate table, if an item names an unregistered backend,
  the generator shall settle it `invalid-request`
  with `invalid_capability`/`unknown-backend`, naming the backend.
- If an item's candidates include one absent from the registered descriptors, one that does
  not advertise the item's kind, or a set disagreeing with the named backend,
  then the generator shall settle it `invalid-request` with
  `invalid_capability`/`inconsistent-candidates`, naming each offending
  candidate.
- If an item's candidate set is empty, then the generator shall settle it
  `unsupported` with a warning naming the item's kind, and the named backend
  when the request names one, with cause
  `unsupported_projection`/`unsupported-requested-capability`.
- If an item has more than one candidate and the request names no backend, then
  the generator shall settle it `invalid-request` with
  `invalid_capability`/`ambiguous-backend`, naming every candidate in candidate
  order. The generator shall not select among several candidates, and
  registration order, display names and ambient state shall never change a
  candidate set, its order or a disposition.
- If an item has exactly one candidate, then that candidate's arm shall settle
  it under the advertised-mode rules.
- After the existing request and candidate checks select exactly one Kani
  candidate, the Kani arm shall inspect the item's typed IR tag/form before
  returning `supported` or allowing generation. A form outside Kani's
  capability shall settle `unsupported`, warned, with
  `unsupported_projection`/`unsupported-requested-capability`, naming the
  typed form and Kani candidate; it shall emit no artifact and reach no
  generator. A form Kani admits shall continue through the existing extent
  and advertised-mode rules. The form decision shall use the typed IR tag and
  form, never display or debug text. This form check follows request and
  candidate/manifest validation and precedes extent and advertised-mode
  settlement.
- For `V2ScalarClaim`, the Kani arm shall authenticate the typed selected
  application and optional direct conversion against the admitted source and
  ContractPackage before classifying the form. A missing, foreign, mismatched
  or unrepresented occurrence or conversion context root shall settle
  `invalid-request` with a typed form/context cause and no artifact. The Kani
  arm shall classify the selected result context used by generation. The Kani
  arm shall not classify only `[node_id]`, search the package for a narrow,
  infer a result bound from another occurrence or accept a caller-provided
  numeric maximum.
  This check follows request and candidate/manifest validation and precedes
  extent and advertised-mode settlement.
- For `V2ValueClause`, the form of FSpec FR-484 "Forms" (`clause` and
  `case-clause`: a Boolean `expression` node at a `claim` or `declaration`
  occurrence, including the body root of a Boolean function), the Kani arm shall
  authenticate the node and the selected occurrence against the admitted source
  package and shall not require the node to lie inside a function declaration.
  The same node is a scalar-operation claim at its `expression` occurrence and is
  read as `V2ScalarClaim` there, so the form carries the occurrence. A node absent
  from the package or not an `expression` node, an occurrence that is not a
  `claim` or `declaration` occurrence of the node, and a node with no Boolean
  result type each settle `invalid-request` with a typed form cause and no
  artifact. The form is what FSpec FR-484 "Forms" makes of a Boolean
  function's body root whatever its shape (FR-290's first row lists Boolean
  clauses over pure expressions), so a Boolean connective, `if` or `let` at a
  `claim` or `declaration` occurrence is a clause here; FR-484's "not a form" list
  and AC-5 name those nodes at `expression` occurrences, where they are
  scalar-operation claims or not claims. A renderable value clause with a finite, nonempty declared
  parameter population settles supported for bounded Kani. For a valid form outside this coverage,
  settlement reports a typed refusal and emits no artifact. A checked numeric narrowing whose
  operand or result domain the clause planner cannot admit reports the checked operator identity.
  Items over the same package share the owner and graph lookup under the caller's cumulative
  traversal allowance. A denial or cancellation stops settlement with the original typed cause.
  This check follows request and
  candidate/manifest validation and precedes extent and advertised-mode settlement.
- CG shall expose `BackendKind::from_descriptor(&BackendDescriptor) ->
  Option<BackendKind>` as its public descriptor-to-kind conversion. It shall
  dispatch on origin first. The linked-origin branch uses the built-in
  `BackendKind::from_identity` conversion (`kani` to `Some(Kani)`, `verus`
  to `Some(Verus)`, unknown to `None`). The process-origin branch returns
  `Some(Process(id))` with the exact descriptor identity, including `kani`
  or `verus` text.
- When a request names a registered process descriptor, CG shall classify that
  named candidate with `from_descriptor` and reach its `Process(id)` arm.
- CG shall not classify a named process descriptor with the built-in
  `from_identity` lookup.
- If an item's extent is unbounded and its one Kani candidate advertises `bounded`
  only, then the Kani arm shall settle it `requires-bound` when a finite bound
  is available.
- If an item's extent is unbounded, its one Kani candidate advertises `bounded`
  only, and no finite bound is available, then the Kani arm shall settle it
  `unsupported`, warned, with
  `unsupported_projection`/`unbounded-extent`.
- The generator shall settle an unbounded extent `supported` only on a
  candidate advertising `unbounded` for the item's kind.
- The generator shall never narrow an extent to reach a disposition.
- If an item carries no extent classification, then the generator shall settle
  it `invalid-request` with `invalid_capability`/`absent-extent`.
- The generator shall settle `requires-bound` only as a negotiation
  disposition.
- The generator shall never surface `requires-bound` as a verification result.

### Planned model-checking negotiation arms (IR-516)

The following arms are specification of future registered backends, not claims
that CG currently implements or advertises them. They extend the same
per-backend-kind dispatch above. Each arm reads the admitted item's recorded
property form and subject class after the existing request, candidate and
manifest checks; it never substitutes a form, subject, reduction or memory
model to obtain support. The existing FR-290 request and candidate checks run
first: a supplied candidate that lacks the item's kind settles
`invalid-request` with `invalid_capability`/`inconsistent-candidates`. After
those checks select a valid candidate, a form, reduction or resolved memory
model that its arm does not discharge settles `unsupported`, warned, with
`unsupported_projection`/`unsupported-requested-capability`, and emits no
artifact. An empty candidate set retains the existing unsupported disposition.
Settlement does not assert a verification result. The single
generator entry and generation routing remain AD-004's and FR-022's concern.

- The EN-1 explicit-state arm shall distinguish TP-1 through TP-4, TP-5's
  safety and optional liveness halves, SG-1 through SG-3, and HP-1's model
  claim, HP-2, HP-3 and HP-6, each on its admitted model or protocol subject.
  It shall settle a form only when its descriptor advertises the required
  capability and the form is one EN-1 discharges (FSL ADR-018, ADR-020,
  ADR-022 and ADR-023). HP-1's code claim and HP-5 do not become EN-1
  every-behaviour proofs through this arm.
- The SMT temporal arm shall read TP-1 through TP-4 and the subject class,
  selecting only EN-2 unrolling or EN-3 induction where FSL ADR-018 assigns
  that method. It shall not claim an EN-3 liveness proof or treat a
  bounded-to-`k` search as an exhaustive proof.
- For TP-5, the EN-1 arm shall retain both halves on the concrete subject;
  the SMT arm shall route ADR-020 RE-3 unrolling of the existing whole
  refinement `temporal-satisfaction` item for refutation, and shall route
  separately requested RE-2 per-step `operation-contract` records for their
  safety-half obligations. An RE-2 disposition shall not stand in for the
  whole refinement verdict.
- For HP forms, the EN-1 arm shall accept only HP-1 model, HP-2, HP-3 and
  HP-6; the SMT arm shall accept HP-2 only where its advertised EN-2 or EN-3
  method applies. HP-4 shall settle unsupported before reaching an engine;
  HP-5 belongs to FSL ADR-022's possible-property path. HP-1's code claim
  remains an `operation-contract` item for the Kani arm only if its typed
  lowering and advertisement admit it (FSL ADR-023 XC-1 to XC-5).
- For state-graph forms, the EN-1 arm shall accept SG-1, SG-2 and SG-3; the
  SMT arm shall accept SG-1 only, when advertised. SG-2 or SG-3 shall not be
  routed to the SMT arm (FSL ADR-022 GE-1 to GE-3).
- An arm receiving a selected reduction shall require the candidate to
  advertise that exact reduction and retain the selection in the routed
  request. Selected symmetry declarations and POR enter the obligation
  identity, so their reduced and unreduced requests have distinct obligation
  identities. A state constraint remains an EN-1 method parameter: it enters
  the request identity, not the obligation identity (FSL ADR-021 SC-3, RV-8).
  A selected POR without subject footprints shall settle unsupported. It
  shall never silently run unreduced or add a reduction (FSL ADR-021 RV-6,
  RV-8 and RV-9).
- An arm over a subject with a weak `parallel` shall read its resolved `tso`
  or `ra` model and require the candidate to advertise that model. The arm
  shall retain the resolved model in the routed obligation and never weaken
  it to fit a candidate (FSL ADR-025 MX-7 and MM-5). An `sc` subject is a
  separate strong-model control.
- Every model-checking arm shall read whether the admitted subject is a
  model or a protocol and route it only if that arm discharges the subject
  class under the candidate's advertised capability. A protocol subject shall retain its
  protocol transition-system identity; it shall not be treated as an
  ordinary model graph (FSL ADR-027 DS-2).

### The process-provider kind (FSL ADR-029 PV-4)

- The closed backend kind shall include `Kani`, `Verus` and `Process(BackendId)`.
- The generator shall list the finite built-in kinds in `BackendKind::ALL` in
  the order `[Kani, Verus]`. A process
  identity is data in `Process(BackendId)`, so the generator shall enumerate
  process candidates from the request's descriptors, not from `ALL`.
- CG shall represent the `BackendId` inside `Process(id)` with its own backend
  identity string, the same value held by `Candidate.identity`; it shall not
  import FSL's Rust `BackendId` type. `BackendKind::index` shall return `0`
  for `Kani`, `1` for `Verus` and `2` for any `Process` identity. These are
  category sort keys independent of registration order.
- The generator shall settle an item whose candidate is a process-provider backend in that variant's
  `negotiate_*` arm.
- The generator shall settle such an item in no other place.
- The process-provider arm shall settle an item from the candidate's descriptor
  in the envelope manifest and the requested item's capability kind and full `extent`.
- The process-provider arm shall compare the item's capability kind and extent
  classification with the descriptor's advertised (kind, mode) pairs.
- For a bounded extent, the process-provider arm shall compare every explicit
  `extent.bounds[].kind` with manifest `domains`, including when the descriptor
  advertises `unbounded` only for the item's kind. If such an admitted
  unbounded-only descriptor omits `domains`, the arm shall treat it as covering
  no bound kind for this check. An empty `bounds` passes this check (FSpec
  FR-290-AC-13; FR-331-AC-22).
- When a bounded extent has an unadvertised `bounds[].kind`, the process arm
  shall settle it `unsupported`, warned, with
  `unsupported_projection`/`unsupported-requested-capability`, naming the
  offending domain kind and candidate (FSpec FR-290-AC-13).
- When a bounded extent passes that check, the process arm shall settle it
  `supported` if the descriptor advertises `bounded` for its kind; otherwise
  it shall settle it `unsupported`, warned, with
  `unsupported_projection`/`unsupported-requested-capability`.
- When an unbounded extent's descriptor advertises `unbounded` for its kind,
  the process arm shall settle it `supported` without a domain-kind check.
- When an unbounded extent's descriptor advertises only `bounded` for its
  kind, the process arm shall compare only the boundable
  `extent.domains[].kind` values (`collection`, `population`, `integer`,
  `recursive`) with manifest `domains`, before the advertised-mode decision.
  It shall skip the non-boundable kinds (`quantity`, `loop`, `infinite-trace`)
  and leave them to the advertised-mode table (FSL ADR-014 §4; FSpec
  FR-290-AC-13).
- When that comparison finds an unadvertised boundable kind, the process arm
  shall settle the unbounded item `unsupported`, warned, with
  `unsupported_projection`/`unsupported-requested-capability`, naming the
  offending domain kind and candidate, regardless of
  `finite_bound_available`.
- When every compared kind is advertised and the item's
  `finite_bound_available` is true, the process arm shall settle an unbounded
  item on a `bounded`-only descriptor `requires-bound`.
- When every compared kind is advertised and the item's
  `finite_bound_available` is false, the process arm shall settle an unbounded
  item on a `bounded`-only descriptor `unsupported`, warned, with
  `unsupported_projection`/`unbounded-extent`.
- FSL supplies admitted descriptors (FSpec FR-290 "Advertised mode";
  FR-331-AC-22). When the process arm receives an admitted bounded-capable
  descriptor, it shall use its manifest `domains` and supply no
  missing-`domains` fallback. QSL-654 owns the admit-side `invalid-domains`
  enforcement.
- The process-provider arm shall compare domain-kind membership only. It shall
  neither derive a kind from `DomainKey` nor compare a proof-bound numeric value
  with a manifest run-limit default. It shall read the requested item's `extent`.
- The process-provider arm shall never settle an unbounded extent `supported` against a descriptor that
  advertises `bounded` only for the item's kind.
- The process-provider arm shall never narrow an extent.
- The process-provider arm shall never call, start, open or otherwise reach the plugin that
  descriptor stands for.
- The process-provider arm shall return a `Disposition` and nothing else.
- The generator shall never return a terminal value, a verification result or an artifact from settling.

### Provider origin at the FSL to CG boundary (IR-633)

The driver shall make one projection from each descriptor in `Registry::descriptors()` to this
crate's `BackendDescriptor` for the FR-331 envelope. It copies the registry descriptor's `id`, advertised
(kind, mode) pairs and `origin()` into CG's corresponding typed members without changing their
meaning. At registration, the driver's manifest-to-FSL-descriptor conversion supplies
`ProviderOrigin::Linked` for a compile-time provider or `ProviderOrigin::Process` for a plugin
`hello` to FSL `BackendDescriptor::new` or `admit` (FSL ADR-029 PV-1). The FSL registry holds that
typed value and checks conflicting registrations; neither the manifest nor the plugin supplies
the origin. CG shall preserve that value and shall not derive or override it from the backend
identity, executable or provider bytes, or a second identity-to-origin side map. A
built-in Kani descriptor supplied by the driver has origin `Linked`; its existing Kani
classification remains the built-in path. A process descriptor's origin is the sole fact that
permits the planned `Process(id)` classification, including when its identity text resembles a
built-in identity. FSL's registry conflict rule removes registrations with one identity and
different origins before this projection (ADR-029 PV-1).

This is a Rust input boundary, not a new FR-331 wire member. FSL layer R owns the closed,
two-valued origin vocabulary and descriptor semantics (FSL FR-288; ADR-029 PV-1); its registry
holds the authoritative value. CG's enum is a local typed projection of those meanings and
defines no independent origin category. FSL ADR-013 T-7 requires separate native representations
across this boundary, so the driver maps FSL `ProviderOrigin` to CG `ProviderOrigin` in one exhaustive match
with no wildcard arm and tests both values. A new FSL variant fails the driver build until that
projection is updated. CG takes no direct `fsl-route` dependency (FR-022 "Where the input type
lives"). The IR-633 origin slice did not add `BackendKind::Process`, change its
serialization or settle a process item; IR-629 owns those behavioral changes.

Measured present fact: `BackendKind::from_identity` (`src/routed/capability.rs`) returns
`Some(Kani)` for `kani` and `None` for every other identity. IR-629 keeps it as
the built-in lookup; the behavior above owns the origin-aware conversion.

Adding the variant breaks the public `BackendKind` enum for every exhaustive match outside this crate. The
filament-driver lane's pre-negotiation conversion is the paired adaptation (FSL ADR-029 Amendments, ADR-012
§7.2); this repository edits no other repository. Adding
`EnvelopeRefusal::ManifestRepeatsBackendIdentity` likewise breaks filament-driver's exhaustive
`EnvelopeRefusal` matches in `src/refusal.rs`. The driver needs a paired change to classify
and render this variant. Because a driver-built manifest comes from FSL's unique registry
snapshot, receiving this refusal is a broken internal invariant; the driver should report
FR-272's `runtime_invariant` code, consistent with its existing internal faults.

IR-892 adds `EnvelopeRefusal::ContractPackageReadRefused` and
`EnvelopeRefusal::ContractPackageReadIncomplete` to that same public enum without
changing `negotiate_backend_provider`'s result type. The locked Contract IR
reader's `CheckedPackageRefusal` has public `code`, nonempty ordered typed `loci`,
`cause`, `locus`, `contract_version`, `document_pointer`,
`extension_detail` and `protocol_detail` fields. Each locus retains its
optional RFC 6901 path and optional admitted source region; the first locus is
primary. `CheckedPackageIncomplete` has public `limit_kind`, `limit`,
`consumed` and `path` fields. Neither reader outcome struct implements
`Serialize`. The reader's code and cause enums implement `Serialize` with
stable `snake_case` and `kebab-case` string names respectively; neither exposes
`as_str` or `Display`. The limit-kind enum implements `Serialize` with stable
`snake_case` names. `JsonPointer::as_str` exposes pointer text.

CG SHALL define serializable `ContractPackageRefusalProjection` and
`ContractPackageIncompleteProjection` and construct them through named adapters
`project_contract_package_refusal` and `project_contract_package_incomplete`
from the respective reader outcomes. The refusal projection SHALL have fields
`code: CheckedPackageRefusalCode`, `loci: Vec<CheckedPackageRefusalLocation>`,
`cause: Option<CheckedPackageRefusalCause>`, `locus: Option<CheckedNodeId>`,
`contract_version: Option<String>`, `document_pointer: Option<String>`,
`extension_detail: Option<CheckedExtensionRefusalDetail>`,
`protocol_detail: Option<CheckedProtocolRefusalDetail>`.
Contract IR admits several terminal nodes per model node, so the reader's
refusal carries no terminal-duplicate detail and the projection has no
member for one.
The incomplete projection SHALL have fields `limit_kind: CheckedPackageLimit`,
`limit: u64`, `consumed: u64` and `path: Option<String>`. These are the stable
wire member names inside the existing `EnvelopeRefusal` adjacent-tag shape
`{"code":"contract_package_read_refused","cause":{"refusal":{...}}}`
or `{"code":"contract_package_read_incomplete","cause":{"incomplete":{...}}}`.
Optional fields serialize as explicit JSON `null` when absent; pointers use
their RFC 6901 text, typed node identities and refusal details retain their reader
serialization, and no debug-string cause is added. The adapters SHALL copy all
listed public fields without deriving a backend cause. The two variants SHALL
carry these projections so the existing `EnvelopeRefusal: Serialize` derive
remains satisfiable.

The filament-driver handling of `ContractPackageReadRefused` and
`ContractPackageReadIncomplete` is tracked by IR-896. Its owner
SHALL choose the FR-272 code for these reader variants and extend the
exhaustive `DriverRefusal::code` and `envelope_message` matches in
`src/refusal.rs`; `src/upstream.rs` already returns `EnvelopeRefusal`.
A search of `filament-spec-language` Rust sources found no direct
`EnvelopeRefusal` match; FSL consumes the result through the driver. Those
repositories are outside this spec PR.

On the current oracle-function path,
`checked_integer_function_application_is_supported` re-lowers a
`CheckedPackageV2`, calls `ContractPackageWireV1::read`, and preserves `Refused` and `Incomplete`
as typed whole-envelope outcomes under FR-019-AC-49. On the
FR-330 production path, only an `Admitted` package reaches CG after the
caller's single authoritative read; `Refused` and `Incomplete` stop before
negotiation. The code PR SHALL use that admitted result without a re-read,
re-lowering or checked-graph fallback. FR-039-AC-5 remains the governing
single-read rule.

When several request items can fail preflight, the generator SHALL select the
first item in manifest/item request order whose reader outcome is not
`Admitted`, regardless of whether it is `Refused` or `Incomplete`, and return
only that outcome as a whole-envelope refusal. Item order is used because
these outcomes belong to request items; FR-019-AC-46 instead chooses a
bytewise-first repeated identity because duplicate manifest identities have
no unique offending item position. Earlier successful item work SHALL NOT
leak settlements or artifacts from the refused request.

For an `Admitted` reader result whose exact generator emits no claim, or a
structural preflight rejection before the reader, the Kani arm SHALL retain
item-level `KaniFormRefused { OperationNotRendered }`; it SHALL NOT promote
those genuine backend refusals to either reader envelope refusal.

IR-629 follow-on decisions (the process-provider criteria remain planned; IR-633 implements none
of their arms):

1. FSL ADR-029 PV-4 requires the process arm to read advertised domains and
   (kind, mode) pairs from the manifest. FSpec FR-290-AC-13 owns the domain-kind
   check; QSL-654 owns admit-side enforcement. FSpec FR-331 defines manifest `bounds` as
   run-limit defaults, so they are not admission inputs. FSpec's required
   `ProofBound.kind` is merged; QSL-654 owns its producer and the PV-4 wording.
   The arm reads that kind instead of deriving one from a `DomainKey` (AC-12,
   AC-19 and AC-23).
2. FSL ADR-029 PV-1 and PV-4 make the descriptor's typed origin the classification input;
   `Process(BackendId)` carries the plugin identity as data and `from_identity` remains the
   built-in lookup. IR-629 owns that variant and its exhaustive dispatch (AC-11).
3. FSL ADR-029 PV-4 now assigns CG an empty process generation output and assigns execution,
   replay and terminal settlement to the driver. IR-629 owns the corresponding exhaustive arms;
   this slice adds none.
4. PV-4 names `Process(BackendId)` but does not state a serialized label for the data-bearing
   variant. IR-633 defines no serialization. `BackendKind::ALL` cannot enumerate
   dynamic process identities; CG enumerates those from descriptors.
5. PV-4 states the bounded and unbounded mode decisions from the process manifest. IR-629
   owns the concrete arm and tests (AC-12, AC-16 and AC-17); the Kani arm is unchanged here.
6. FSL ADR-029 PV-1 withdraws linked and process descriptors that conflict on one `BackendId`,
   regardless of registration order. Neither reaches CG as a candidate; CG does not resolve that
   conflict from identity text.

Every criterion below that needs the new variant, FR-019-AC-11 to AC-13 and AC-16 to AC-23, remains IR-629 work and
requires its exhaustive arms to compile. FR-019-AC-14 is a property of the return type.

### Linked implementation items

FSL applies FSpec FR-290 and FR-838 once before dispatch for a linked
implementation obligation. FSL checks kind admission, checked declaration-family
applicability and extent classification in that order before candidate
selection. Automatic selection prefers Kani for a
qualified exhaustive finite check within its admitted envelope, including
an inductive control for which both methods cover the same finite domain.
FSL selects an eligible Verus candidate for a Verus-only universal or
inductive obligation. A machine-range check cannot discharge the original
universal obligation.
Codegen SHALL consume the selected candidate FSL supplies and preserve the
backend, checked occurrence, claim extent and request index. Codegen checks
that candidate's advertised domains and mode and applies its typed
backend-specific scope. The
`crate` and `toolchain` options do not select a candidate. FR-776 still governs
narrowing by a producer's published claim-form rule. The generic FR-290 table
still governs generic items, including TC-271 NG-02 for an unnamed item with
several candidates.

TC-271 NG-28's explicit Kani selection for a Verus-only obligation stops in
FSL before Codegen dispatch. FSL owns the `unsupported` disposition with
`unsupported_projection`/`unsupported-requested-capability`, `backend: kani`
and `required_backend: verus`. The Codegen consumer does not substitute a
provider or turn a finite search into proof of the original universal claim.
The automatic finite and inductive handoffs remain planned until those routes
are qualified. The explicit `VersionAdvances` control remains available.

When the negotiated registration is linked Verus, the closed-kind arm SHALL
apply the typed item scope of [FR-059](FR-059-linked-verus-operation-contract.md)
to the selected implementation `operation-contract` request after the shared
capability checks. Under FSpec FR-483, the arm admits the exact FR-485
`clause`/`postcondition` occurrence that meets FR-059's initial scope, and
refuses other well-formed claim forms before generation. It retains the
FR-485 extent and checks the `operation-contract` and `unbounded` descriptor
pair. The local Rust loop annotation request is handled at FR-059's local
generation boundary. The entry representation interval belongs to the artifact's proof
premises and supplies no substitute for an FR-331 proof bound. Negotiation
preserves an existing typed binding or option refusal on its own item and
produces no artifact or run evidence.

### Planned bounded code refutation (IR-1462)

For an admitted Kani code item requiring bounded temporal, fairness or
state-graph search, preserve the checked subject, property class, observation
profile, declared bounds and the supplied positive transition bound. The
Kani arm SHALL use the existing typed disposition for an ineligible
combination or missing required bound. An eligible item routes to
[ADR-008](../../decisions/ADR-008-one-bounded-code-transition-product.md)'s
one FR-839 product. FSL ADR-018, ADR-019, ADR-022 and ADR-026 govern
temporal, fairness, graph and timing observations.

A supported disposition admits generation. A completed search may return
a replayed `Falsified` or `BoundReached`. Exact finite one-step
operation-contract items keep their separate coverage and proof semantics.
Universal model theorem and transfer results remain with their owning paths.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-019-AC-1 | At the Codegen boundary, settlement runs the selected registration's shared domain and mode checks and dispatches each backend-specific check after them through one `negotiate_*` arm per variant of a closed enum. A registered backend never settles `unknown-backend`. FSL has already validated and selected the linked implementation item before this boundary. | Test (TC-030) |
| FR-019-AC-2 | Every requested item receives exactly one of `supported`, `requires-bound`, `unsupported` and `invalid-request`, settled from its `candidates` and extent classification, and `candidates` is read from the request rather than computed here. | Test (TC-030) |
| FR-019-AC-3 | On the Kani arm, an unbounded extent against a `bounded`-only advertisement settles `requires-bound` when a finite bound is available, rather than `unsupported`; with no finite bound available it settles `unsupported`, warned, with `unsupported_projection`/`unbounded-extent`; and it never settles `supported`. | Test (TC-030) |
| FR-019-AC-4 | A generic item with more than one candidate and no named backend settles `invalid-request` with `invalid_capability`/`ambiguous-backend`, naming every candidate in candidate order, identically under every registration order. | Test (TC-030) |
| FR-019-AC-10 | Only an item settled `supported` routes. | Analysis (filament-driver FR-001-AC-3, Test TC-003, calls `route` only after negotiation and only for `supported` items; FSL FR-057-AC-6, Test TC-155, routes only the `supported` item from mixed settled dispositions; CG has no `fsl-route` dependency under FR-019's Rust input boundary paragraph, which cites FR-022 "Where the input type lives", and `generate_routed` accepts routed items, not settlements) |
| FR-019-AC-45 | A manifest with a second descriptor of one backend identity causes a whole-envelope `EnvelopeRefusal::ManifestRepeatsBackendIdentity { identity: String }`, whether the descriptors are identical, differ in `ProviderOrigin` alone, or differ in any other CG descriptor field, and whether adjacent or non-adjacent. The call returns no item settlements. The variant has no string cause, manifest or digest payload; `negotiate_backend_provider` keeps its return signature. | Test (TC-030) |
| FR-019-AC-46 | With several repeated identities, the refusal names the bytewise-first repeated identity independent of manifest order; identities differing only in case are distinct. An invalid contract version or capability vocabulary is refused as `EnvelopeRefusal::InvalidCapability` before repeat detection or any kind read. | Test (TC-030) |
| FR-019-AC-47 | FSL's registry snapshot holds each backend identity at most once (FR-290:258-265; FR-331:57), so no driver-built FR-331 manifest repeats an identity. | Analysis (FR-290:258-265; FR-331:57; CG takes no `fsl-route` dependency under FR-019's Rust input boundary paragraph, which cites FR-022 "Where the input type lives", and `generate_routed` accepts routed items rather than settlements) |
| FR-019-AC-49 | An `Incomplete(incomplete)` outcome from the current Kani oracle-function preflight read produces `Err(EnvelopeRefusal::ContractPackageReadIncomplete { incomplete: ContractPackageIncompleteProjection })` for the whole request, with the reader's `limit_kind`, `limit`, `consumed` and `path` copied into the named CG projection. No item settlement or artifact is returned. | Test (TC-030) |
| FR-019-AC-50 | An `Admitted` Kani function-application preflight read whose exact generator produces a claim for an otherwise supported item retains the existing `supported` settlement. | Test (TC-030) |
| FR-019-AC-51 | Among several request items with non-`Admitted` preflight outcomes, the first failing item in manifest/item request order determines the whole-request `ContractPackageReadRefused` or `ContractPackageReadIncomplete` variant and projection, irrespective of outcome kind. Earlier successful items contribute no returned settlement or artifact. | Test (TC-030) |
| FR-019-AC-52 | An `Admitted` Kani function-application read whose exact generator emits no claim, and a structural preflight rejection before any read, each retain item-level `KaniFormRefused { OperationNotRendered }` without a reader envelope refusal. | Test (TC-030) |
| FR-019-AC-53 | Given an admitted package with bound driver items at driver indexes 0 and 2 around an excluded accounting-only position at index 1 whose accounting is `lowered` with a Kani-supported form, an FR-331 envelope with exactly two items settles the bound items without an `EnvelopeItemCount` refusal. Both `ContractItemSettlement.request_index` and its nested `ItemSettlement.request_index` equal 0 and 2 respectively, not envelope indexes 0 and 1. The excluded position produces no settlement or claim, and its own classifier-call and Kani-preflight-read counts are both zero. An envelope with fewer or more than two items returns the typed `EnvelopeItemCount` refusal. A context-only root changes neither count nor driver indexes. | Test (TC-030) |
| FR-019-AC-54 | A `Refused(refusal)` outcome from the Kani oracle-function preflight reader produces `Err(EnvelopeRefusal::ContractPackageReadRefused { refusal: ContractPackageRefusalProjection })` for the whole request, copying the reader's `code`, nonempty ordered typed `loci` including paths and source regions, `cause`, `locus`, `contract_version`, `document_pointer`, `extension_detail` and `protocol_detail` without loss or reinterpretation. The obsolete `path`, `expected` and `actual` projection members are absent. No item settlement or artifact is returned. Distinct extension and protocol refusals retain their exact detail payloads. | Test (TC-030) |
| FR-019-AC-55 | Over the checked package of `function Small using v(n: Int[0, 9]): Boolean pure { n <= 9 }` under the routed lowering profile, a `V2ValueClause` item for the function's body root at its `claim` or `declaration` occurrence settles `supported` for bounded Kani; the same node as a `V2ScalarClaim` item keeps its scalar-form `invalid-request` refusal, and as a `V2ValueClause` at its `expression` occurrence, or at a `claim`/`declaration` ordinal the node does not carry, settles `invalid-request` `ValueClauseOccurrenceMismatch`. A node absent from the package settles `invalid-request` `UnknownNode`, a node that is not an `expression` node (a function declaration, for one) settles `ValueClauseNotExpression`, and a function whose body root is not Boolean settles `invalid-request` `ValueClauseNotBoolean`. | Test (TC-030) |
| FR-019-AC-56 | The exact admitted FR-485 `VersionAdvances` `clause`/`postcondition` item explicitly selecting `backend: "verus"` with its linked descriptor settles `supported`, preserves its unbounded extent, occurrence and request index, and produces no artifact or run. For an unnamed item with a candidate set already supplied by FSL, Codegen retains that set when only `crate` or `toolchain` changes. The built-in lookup maps `verus` to `Verus`, while the descriptor conversion independently maps process-origin `verus` to `Process("verus")`. The category order is Kani, Verus, Process for either registration order. | Test |
| FR-019-AC-57 | PLANNED (IR-1691, TC-271 NG-28 consumer). From FSL-selected singleton candidates, a qualified exhaustive finite implementation item keeps its Kani identity and bounded extent, and an eligible Verus-only inductive implementation item keeps its Verus identity and original extent. Each item settles `supported` through its ordinary backend arm with its original occurrence and request index. Codegen neither reranks candidates nor narrows the extent. FSL/Driver owns the zero dispatch refusal and the one dispatch per positive item through its combined route. | Test (TC-030) |
| FR-019-AC-58 | PLANNED (IR-1462). Admitted TP-1 through TP-4, fairness and SG-1 through SG-3 Kani code searches carry their checked identities and extent to the same product. A missing required bound settles `requires-bound` and a disallowed property/profile pairing refuses before generation. A decisive replayed violation settles `Falsified`. An open prefix, loop or graph frontier without a decisive violation settles `BoundReached`. A replay disagreement, resource stop or cancellation retains its typed outcome. The exact finite one-step HP-1 proof control retains the FR-838-AC-11 result. | Test (TC-030) |
| FR-019-AC-7 | An envelope whose `capability_vocabulary` is not exactly `filament.capability-kind/v1`, or is absent, is refused as `invalid_capability`/`unsupported-version` with none of its kinds read. | Test (TC-030) |
| FR-019-AC-8 | A generic item with an absent extent classification settles `invalid-request` with `invalid_capability`/`absent-extent` after kind and declaration-family validation. An absent or unknown kind precedes the applicability check, and an inapplicable kind settles before the absent-extent check or candidate table. FSL applies that ordering before linked candidate selection. | Test (TC-030) |
| FR-019-AC-9 | A backend kind added without a negotiation arm does not compile: the dispatch is an exhaustive `match` over the closed kind with no catch-all arm. | Analysis |
| FR-019-AC-11 | PLANNED (IR-629). `BackendKind` has `Process(id)` beside `Kani`; `ALL` lists finite built-in kinds only, while CG enumerates process candidates from descriptors. CG's descriptor-to-kind conversion returns `Process(id)` exactly when a descriptor has process origin, including identity text `kani`. A named, registered process backend reaches that arm and receives one disposition; no process item disappears for being absent from `ALL`. | Test (TC-046) |
| FR-019-AC-12 | PLANNED (IR-629; non-empty bounded rows depend on QSL-654's producer and admit-side enforcement). A bounded process item with an uncovered `extent.bounds[].kind` settles `unsupported`, warned, with `unsupported_projection`/`unsupported-requested-capability` naming the offending domain kind and candidate (FSpec FR-290-AC-13). An item that passes the domain check, including one with empty `bounds`, settles `supported` exactly when its descriptor advertises `bounded` for its kind; otherwise it settles `unsupported`, warned, with `unsupported_projection`/`unsupported-requested-capability`. | Test (TC-046) |
| FR-019-AC-16 | PLANNED (IR-629). An unbounded process item settles `supported` when its descriptor advertises `unbounded` for its kind, regardless of whether any `extent.domains[].kind` belongs to manifest `domains`. | Test (TC-046) |
| FR-019-AC-17 | PLANNED (IR-629). On a `bounded`-only process descriptor, an unbounded item settles `requires-bound` exactly when `finite_bound_available` is true and every boundable `extent.domains[].kind` is in manifest `domains` (FSpec FR-290-AC-13). | Test (TC-046) |
| FR-019-AC-18 | PLANNED (IR-629). Given the same process advertisements and item extent, changing only backend identity, manifest position, manifest run-limit defaults or ambient state leaves the disposition and cause unchanged apart from the backend named in the output. | Test (TC-046) |
| FR-019-AC-19 | PLANNED (IR-629; bounded row depends on QSL-654's producer). The process arm reads each explicit `extent.bounds[].kind` and never derives a domain kind from `DomainKey`; two otherwise equal bounded items with the same `DomainKey` and different explicit kinds can settle differently under one manifest `domains` set. | Test (TC-046) |
| FR-019-AC-20 | PLANNED (IR-629; driver projection remains paired work). CG's process descriptor retains the FR-331 manifest's advertised (kind, mode) pairs, `domains` and optional `bounds` beside the IR-633 `id` and `origin` projection. | Test (TC-046) |
| FR-019-AC-42 | Two otherwise equal CG Process descriptors with absent and present-empty manifest `bounds` remain distinct typed values. Changing only between those forms leaves process settlement's disposition and request-validation precedence unchanged; run-limit defaults are not proof bounds. | Test (TC-046) |
| FR-019-AC-21 | PLANNED (IR-629). On a `bounded`-only process descriptor, an unbounded item with any unadvertised boundable `extent.domains[].kind` settles `unsupported`, warned, with `unsupported_projection`/`unsupported-requested-capability` naming the offending domain kind and candidate, regardless of `finite_bound_available`; non-boundable kinds are not compared (FSpec FR-290-AC-13). | Test (TC-046) |
| FR-019-AC-22 | PLANNED (IR-629). On a `bounded`-only process descriptor, an unbounded item with every boundable `extent.domains[].kind` advertised and the item's `finite_bound_available=false` settles `unsupported`, warned, with `unsupported_projection`/`unbounded-extent`. CG reads that flag from the item and does not derive it from the domain kinds (FSpec FR-290-AC-13). | Test (TC-046) |
| FR-019-AC-23 | PLANNED (IR-629; bounded row depends on QSL-654). Changing only a bounded item's proof-bound numeric maximum leaves its process-provider `supported` or `unsupported` disposition and cause unchanged. | Test (TC-046) |
| FR-019-AC-13 | Settling a process-provider item reaches no plugin: a descriptor whose identity names a non-existent executable settles identically to one with an ordinary identity, apart from the backend each names, and starts nothing, and a descriptor whose identity names an executable that records its own start leaves no record. A mutant arm that starts or resolves the identity as a process either changes the first disposition or leaves the record, and fails this. | Test (TC-046) |
| FR-019-AC-14 | The process-provider arm's return type is `Disposition`, which has no terminal-value, verification-result or artifact member, so settling returns none of them. A change that returns one does not compile against that type. | Analysis |
| FR-019-AC-15 | PLANNED (IR-633). CG's `BackendDescriptor` has a typed `ProviderOrigin` projecting exactly FSL layer R's `Linked` and `Process` meanings (FSL FR-288, ADR-029 PV-1); layer R owns that vocabulary. The driver projects each descriptor from `Registry::descriptors()` once into CG's descriptor, copying `id` and advertised pairs unchanged and mapping `origin()` exhaustively, `Linked` to `Linked` and `Process` to `Process`, with no wildcard or origin inference from identity, manifest or provider bytes or a side map. Two registry descriptors identical except for origin produce CG descriptors identical except for origin; a linked Kani descriptor remains `Linked`. The CG dependency graph adds no direct `fsl-route` edge and the FR-331 wire gains no origin field. | Test (TC-030) |
| FR-019-AC-24 | PLANNED (IR-338). Given FSL FR-335's `value-validity` claim rooted at an unbounded `s: Set<Int[0,9999]>`, an empty candidate registry settles `unsupported` with a warning naming `value-validity` and emits no artifact or Kani outcome; one linked Kani candidate advertising (`value-validity`, `bounded`) with `finite_bound_available=true` settles the unbounded item `requires-bound` without substituting a bound or emitting an artifact; a separately requested bounded `ProofBound::Cardinality{maximum: 8}` item with that same sole candidate settles `supported` under its own request index, while the unbounded item remains `requires-bound`; and an unboundable added root with `finite_bound_available=false` against that candidate settles `unsupported`, warned, with `unsupported_projection`/`unbounded-extent`. The bounded disposition alone claims no Kani execution outcome. | Test |
| FR-019-AC-25 | OPEN for surviving typed V2 forms; deprecated `V1BoundClause` roles retire under the 2026-10-27 owner ruling on IR-348. Original criterion retained for traceability: The normative Kani form set is the complete V1 proof set defined by IR-269 and FR-015: scalar families Boolean, integer, rational, decimal, IEEE float, text, enum and quantity; record and tuple composite equality; function application; precondition, postcondition and invariant `BoundClause` roles; and bounded collection and graph forms. V1 `ClauseKind` has no frame variant. State before/after and frame obligations are typed V2 `StateFrame` items with the `contract` or `frame` role, included where FR-015 defines their typed lowering. Each item is identified by its typed IR tag/form, family, operation identity and obligation role as applicable. Implementation status is recorded per family in TC-030's status register and does not narrow this normative set. A legal in-set form with a valid finite extent and one Kani candidate settles `supported` when the candidate advertises the required mode; an unbounded in-set form with a bounded-only candidate follows AC-31; malformed forms and forms outside this V1/V2 set are refused before generation with their typed FR-015 cause. No form is inferred from display or debug text. | Inspection (TC-030) |
| FR-019-AC-26 | OPEN for surviving forms; a `V1BoundClause` candidate is no longer supported after IR-348. Original criterion retained for traceability: For any form in FR-019-AC-25 with one validated Kani candidate, a bounded extent settles `supported` exactly when the form's FR-015 lowering succeeds and the candidate advertises the bounded mode; negotiation creates no artifact as part of settlement. | Test (TC-030) |
| FR-019-AC-27 | With one Kani candidate, a typed form outside the normative set in FR-019-AC-25 settles `unsupported`, warned, with `unsupported_projection`/`unsupported-requested-capability` naming its typed tag/form and Kani; no artifact is emitted and no generator is invoked. A malformed in-set form settles with the applicable typed FR-015 validation refusal. | Test (TC-030) |
| FR-019-AC-33 | OPEN for surviving Planned forms; V1-only subpaths retire under the 2026-10-27 owner ruling on IR-348. Original criterion retained for traceability: For a valid bounded typed form inside FR-019-AC-25 that matches one specific Planned subpath in TC-030's status register and does not match an Implemented subpath, negotiation returns `unsupported` with that subpath's single exact typed refusal cause, emits no artifact, and never settles `supported` before its renderer is implemented; this refusal remains distinct from the out-of-V1 refusal in AC-27. | Test (TC-030) |
| FR-019-AC-28 | A form refusal under FR-019-AC-27 is distinct from an empty candidate set, which retains the missing-capability cause, and from multiple candidates without a named backend, which retains `invalid_capability`/`ambiguous-backend` naming each candidate in candidate order. | Test (TC-030) |
| FR-019-AC-29 | After request and candidate/manifest validation select one Kani candidate, the generic arm of FSpec FR-711 settles first (domain kinds, advertised modes, then the item's other requirements) and Kani checks the typed IR form only after it passes; if both the mode/extent and the form are unsupported, the generic disposition settles the item. | Test (TC-030) |
| FR-019-AC-30 | For the same typed IR tag/form, changing only its display or debug text leaves Kani's disposition, cause and named form identity unchanged. | Test (TC-030) |
| FR-019-AC-31 | For a Kani-supported unbounded form against a `bounded`-only advertisement, `finite_bound_available=true` settles `requires-bound`, with no substituted bound and no artifact. | Test (TC-030) |
| FR-019-AC-32 | When a caller supplies a finite bound in a new bounded request for a Kani-supported form, negotiation settles `supported` and preserves the exact supplied proof-bound value, domain kind and domain identity. | Test (TC-030) |
| FR-019-AC-34 | PLANNED (IR-516). With one EN-1 candidate, an advertised admitted TP-1 through TP-4, TP-5, SG-1 through SG-3, or HP-1 model/HP-2/HP-3/HP-6 form settles through its explicit-state arm with the recorded form and model-or-protocol subject intact; an unadvertised form or HP-1 code claim does not settle `supported` through EN-1. | Test (TC-030) |
| FR-019-AC-35 | PLANNED (IR-516). With one SMT temporal candidate advertising the item's kind and form, TP-1 through TP-4 route only to an EN-2 or EN-3 method ADR-018 assigns to that form and subject; TP-4 does not route to EN-3, and a form absent from the candidate's advertised form set settles `unsupported` with no engine request. | Test (TC-030) |
| FR-019-AC-36 | PLANNED (IR-516). A TP-5 whole-refinement `temporal-satisfaction` item retains its safety and optional liveness halves on the concrete subject through EN-1, and the same whole item reaches an advertising SMT arm for RE-3 refutation; a separately requested RE-2 `operation-contract` item reaches the SMT arm for per-step safety checking, but its disposition cannot substitute for the whole-refinement item. An arm lacking the required TP-5 form settles the item `unsupported`. | Test (TC-030) |
| FR-019-AC-37 | PLANNED (IR-516). HP-1 model, HP-2, HP-3 and HP-6 reach an advertising EN-1 arm; only HP-2 reaches an advertising SMT arm under its applicable EN-2 or EN-3 method. HP-4 and an unadvertised HP form settle unsupported before an engine, HP-5 stays on its possible-property path, and an HP-1 code claim is not settled as an EN-1 model claim. | Test (TC-030) |
| FR-019-AC-38 | PLANNED (IR-516). An advertised SG-1, SG-2 or SG-3 item reaches EN-1 with its recorded form; only advertised SG-1 reaches an SMT arm. SG-2 or SG-3 against an SMT-only candidate settles unsupported and reaches no SMT engine. | Test (TC-030) |
| FR-019-AC-39 | PLANNED (IR-516). A selected reduction reaches only a candidate advertising that exact reduction, with the selection preserved in the routed request. Symmetry declarations and POR enter the obligation identity, so their reduced and unreduced requests for one claim have distinct obligation identities; a state constraint changes request identity but leaves obligation identity unchanged. An unadvertised selection or POR on a subject with no footprints settles `unsupported` without an artifact, and no arm drops or adds a reduction. | Test (TC-030) |
| FR-019-AC-40 | PLANNED (IR-516). For an item over a weak `parallel`, a candidate advertising the subject's resolved `tso` or `ra` model receives that exact model; a candidate lacking it settles `unsupported` with no artifact, and no arm weakens the resolved model. An `sc` subject is a separate strong-model control and does not take the weak-memory branch. | Test (TC-030) |
| FR-019-AC-41 | PLANNED (IR-516). With otherwise equal form and kind advertisement, model and protocol subject classes are read separately; an arm that discharges only one class settles the other `unsupported`, while a supported protocol item retains its protocol transition-system subject identity through routing. | Test (TC-030) |
| FR-019-AC-43 | Two driver items selecting distinct `expression` occurrences of one checked `integer.add` node and different direct `numeric.narrow` occurrences in one admitted ContractPackage settle independently under the same Kani descriptor. Each preflight result is classified from its own selected result context; changing the selected narrow changes that item's typed result identity or refusal without changing the other. A node-only classifier or package-wide choice of either bound fails this control. | Test (TC-030) |
| FR-019-AC-44 | For a V2 scalar claim, an absent `OwnResult`, an application occurrence absent from the admitted source, a conversion occurrence from another source or unrelated to the application, a missing conversion context root, or a ContractPackage source identity different from the checked source settles `invalid-request` with a typed form/context cause and no artifact or harness. Request and candidate/manifest defects retain their earlier precedence; for a valid candidate this selected-form refusal precedes extent and advertised-mode refusal. Neither a source message nor a caller maximum repairs the selection. | Test (TC-030) |

## Coverage triage

IR-1316 owns these remaining non-Kani coverage gaps. AC-3 concerns negotiation,
so it needs no installed prover: `bounded_only_kani_requires_a_bound_or_warns_without_one`
in TC-030 checks both finite-bound cases, exact dispositions, cause code and warning.
No Kani execution outcome is claimed.

| Criteria | Status | Concrete reason |
|---|---|---|
| FR-019-AC-9 | Planned (IR-1316) | `negotiate_arm` is an exhaustive closed-kind match, but no retained compile-fail control proves a newly unhandled kind fails compilation. The source-level analysis alone has no criterion-bound evidence in strict coverage. |
| FR-019-AC-10 | Planned (IR-1316) | CG generation takes already routed items. The supported-only routing decision belongs to filament-driver/FSL; a CG generation test cannot prove that upstream filter. Composed routing evidence is not retained here. |
| FR-019-AC-14 | Planned (IR-1316) | `negotiate_process` returns `Disposition` without result/artifact fields, but no criterion-bound compile-fail evidence proves an added terminal/artifact return is rejected. |
| FR-019-AC-15 | Planned (IR-1316; driver work IR-633) | CG already has typed `ProviderOrigin` and consumes it. Its local descriptor tests do not establish the driver's one-time exhaustive projection from FSL `Registry::descriptors()`, unchanged advertisements, or the wire/dependency boundary. Full cross-repository projection evidence is missing. |
| FR-019-AC-24 | Planned (IR-1316; composition IR-338) | Generic extent tests do not admit FSL FR-335's concrete collection claim and its distinct bounded/unbounded driver requests. The source-to-driver composition remains untested here. |
| FR-019-AC-34 through FR-019-AC-38 | Planned (IR-1316; implementation IR-516) | `BackendKind` has only Kani and Process variants. No EN-1 explicit-state or EN-2/EN-3 SMT temporal settlement arm exists for the specified TP/HP/SG form, subject and advertisement controls. Existing SMT execution helpers do not supply negotiation arms. |
| FR-019-AC-39 | Planned (IR-1316; implementation IR-516) | The settlement request/descriptor has no selected reduction advertisement or POR-footprint negotiation input. Reduction preservation and request/obligation identity controls cannot run through this seam. |
| FR-019-AC-40, FR-019-AC-41 | Planned (IR-1316; implementation IR-516) | Negotiation has no resolved weak-memory model or separate model/protocol subject-class input. Neither memory-model preservation nor class-specific engine admission is implemented at this boundary. |
| FR-019-AC-47 | Planned (IR-1316; FSL producer evidence) | CG refuses repeated manifest identities under AC-45/46, but this does not prove FSL's registry snapshot never produces them. The upstream registry invariant has no criterion-bound evidence retained in CG. |

AC-48 is retired in favor of AC-54 and earns no implementation credit. This
triage does not add installed-Kani evidence for surviving Kani-form obligations.

## Dependencies

- **Upstream**: [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md), the
  `filament-spec-language` registry that computes `candidates`, and QSL-654's
  FSpec FR-290-AC-13 domain-kind rule and FR-331/schema addition of required
  `ProofBound.kind` (merged); QSL-654 owns the producer, admit-side
  `invalid-domains` enforcement, and ADR-029 PV-4 reword of the domain-check
  scope and bounded admission rule.
- **Downstream**: [TC-030](../matrix/TC-030-capability-settlement.md),
  [TC-046](../matrix/TC-046-process-provider-settlement.md); filament-driver
  IR-609's pre-negotiation conversion and adaptation to the new variant;
  [FR-022](./FR-022-routed-generation.md), the generation arm of the same seam.
- **Boundary**: FSL FR-335/TC-845 owns the source-to-claim fixture and request writer;
  filament-integration owns the composed CG and driver run. IR FR-036 owns the absent-capability
  warning and IR FR-029 owns unsupported entries without artifact or Kani outcome.
