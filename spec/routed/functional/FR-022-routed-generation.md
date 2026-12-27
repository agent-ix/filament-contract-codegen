---
id: FR-022
title: "Generate for routed items per backend kind without re-negotiating"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-039
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-002
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-032
    type: references
  - target: ix://agent-ix/filament-specification/FR-838
    type: references
  - target: ix://agent-ix/filament-specification/FR-841
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-180
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/ADR-023
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-026
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-252
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-255
    type: references
---
# FR-022: Generate for routed items per backend kind without re-negotiating

## Description

When the orchestrating driver hands this generator the items that FR-019
settled `supported` and that FSL `route` then routed, each with its request
index, its routed backend and that backend's closed backend kind, together
with one admitted IR `ContractPackageV1` and the complete lowering-position
mapping, the generator shall run the
generation arm of each item's backend kind and return that arm's output keyed
by the item's request index. It shall not settle, select or route a backend
again.

This is the CG generation arm of seam S9 (FSL ADR-012 §5 and §7.2 step 4;
ADR-011 T-13 driver step 7 and §9 scenario 7). FR-019 is the `negotiate_*`
arm of the same seam. The two are separate requirements because settling a
disposition and generating for a settled item are different claims: a
settlement names a backend, and generation returns the backend kind's output.
The linked Kani and planned linked Verus arms may produce artifacts. The
process-provider arm produces none (FSL ADR-029 PV-4).

### Accepted proof-spine preparation

The accepted proof architecture supersedes any interpretation of this
requirement as permitting a second preparation route for Kani, Verus, or a
property family. Codegen's `rule-function` boundary performs one checked
preparation from FSL's borrowed job and retained source snapshot. It resolves
the Rust function once and derives the target, ordered reads, domains,
representations, invocation and emitted template from those checked facts.
Kani and Verus consume the same prepared member; they may render and execute
their own target-specific artifacts, but may not independently resolve the
function, rebuild input facts, negotiate again, or provide distinct semantic
routes.

The preparation selects `Exact` unless Codegen's private constructor can
produce `Qualified(&AgreementRow)` from current evidence for the exact
catalog operation and law, all positional input domains, intermediate and
result ranges, representation, refusal semantics, production definition,
emitted template, matching proof dependencies and controls. Missing or stale
evidence yields public `Exact` or a named refusal. The row is owned by the
Codegen core and qualification evidence; this requirement defines no parallel
row, selector, or approval type. Cost remains a separate admission decision
and cannot establish semantic agreement.

The prepared facts are borrowed for the complete job and are not copied into
a second request. The Driver's captured `UserSourceSnapshot` is the source
authority for resolution, emission and later playback. A provider receives
inputs, not predicted results or post-state. The real function is invoked at
most once when the selected target requires it, and FSL evaluates the
observed return and images against the original obligation. A missing
declaration, stale source, unsupported projection or failed evidence check
stops before proof credit and reports a named refusal.

For the production FR-330 boundary,
[FR-039](../../core/functional/FR-039-contract-package-consumption.md) makes
the one admitted `ContractPackage` authoritative for this arm's item meaning,
accounting and source correspondence. No checked-graph decision or fallback
is part of this routed entry point.
When a routed operation needs its admitted mode, law definitions or member
target, the package shall come through Contract IR's source-authenticated V1
read (FR-035-AC-25/26). A plain strict V1 read remains valid input for a
view-independent route. If a request reaches an operation view whose accessor
returns `NotAdmitted`, `generate_routed` returns the whole-call typed
`RoutedGenerationError::UnauthenticatedOperationView { request_index, node_id }`
for the lowest `request_index` among such routed items, after the existing
routing-input checks and before generation, independent of the routed-item
slice order (FR-014-AC-55).

On that package path, FR-039's exact driver-position accounting and selected
application/conversion pair are checked before FR-014 claim generation or
FR-015 Kani negotiation. A repeated selected pair receives FR-039's typed
`DuplicateRequest` claim refusal at each repeated position. When those claims
reach FR-015, its second-item `DuplicateItem` record still names the driver's
first request index; it does not erase the earlier claim refusals. Harness byte comparisons hold
the admitted package and selected occurrence fixed; changing the complete
FR-330 root request can change package identity and therefore generated bytes.
For V2 scalar claims, the routed item shall retain the typed application and
optional direct conversion occurrence that FR-019 preflight authenticated.
Generation shall compare that retained selection with the same driver's
lowering position and use it in the claim and harness identity. If the pair
differs or no longer resolves against the admitted package and context roots,
generation shall refuse the whole call with a typed selection error before
emitting any harness. It shall not find a replacement narrow elsewhere in the
package.

For a routed scalar claim, the driver also hands CG the originating FSL
`RequirementItem`'s occurrence key, result-bound type node, direct conversion
occurrence and ordered path condition (as a `RoutedRequirement` on the item),
together with the checked package's requirement records keyed by occurrence
(as `RequirementRecords` on the Kani context). CG binds the item to the record
at that exact key, compares the key with the authenticated application
occurrence, and compares the record's result bound, direct conversion
occurrence and path condition with the item's projection and the
authenticated selection for the same request index. A missing record or any
disagreement is a typed whole-call refusal naming the request index and
occurrence before an oracle, harness or obligation identity is produced. CG
does not choose a record by node id or infer a guard or result bound from
another occurrence. The driver projects FSL's checked values into CG's typed
input at this boundary; CG does not acquire a new FSL library dependency.
The record's path condition then becomes assumptions of the item's scalar
harness, and its occurrence key becomes part of the harness identity
(see "Per-occurrence requirement records" below).

### What "without re-negotiating" means

The router's results are inputs and are taken as given:

- that the item settled `supported` (only `supported` items route, FR-019-AC-10);
- which backend the item routed to;
- that backend's closed backend kind;
- the extent and advertised-mode settlement FR-019 made for the item.

This generator does not receive a backend registry, a candidate set, an extent or a
capability kind on this path, so it cannot recompute any of them. It
constructs no FR-019 `Disposition` here.

Two checks remain, and neither is a settlement. First, the routed backend
kind must agree with the routed identity: a built-in kind uses
`BackendKind::from_identity`, while `Process(id)` carries the same identity
string as the routed backend (FR-019, FSL ADR-029 PV-4). An item is never sent to
another kind's arm.
Second, the kind's generation arm still accounts every item it is given with
its own typed per-item record. For Kani that record is FR-015's
`ObligationRecord`: a routed item can still be refused at lowering, for
example an IR node with no finite encoding or an unknown node. That record
says what generation did. It does not change the FR-019 settlement, and the
item is never handed to another backend kind's arm instead.

### How the existing Kani generator composes

`negotiate_kani_obligations` selects no backend. Its per-item dispositions are FR-015's lowering accounting
under the Contract IR FR-036 vocabulary. So nothing in it re-runs FR-019, and
it is not split. The Kani generation arm calls it unchanged, once, with one
FR-015 `ObligationItem::ScalarClaim` per routed Kani item in ascending
request-index order, and maps each FR-015 position back to the driver's
request index. `negotiate_kani_obligations` stays public as the direct FR-015
entry point for callers that are not the driver.

### Where the input type lives

The routed-item type is this crate's. It carries the backend as this crate's
`Candidate` (the FR-331 `backend` wire value),
the kind as this crate's `BackendKind`, and the node as the IR
`CheckedNodeId`. A V2 scalar routed item also carries its authenticated typed
result selection, bound to its admitted source package. The driver converts its own routed value into it, as it
already does for the FR-331 envelope.

For that envelope, the driver projects each descriptor from FSL `Registry::descriptors()` once
into CG's own `BackendDescriptor`, copying identity, advertised (kind, mode) pairs,
optional manifest `bounds` and `origin()` without changing their meaning (FR-019-AC-15,
FR-019-AC-20). In particular, absent and present-empty `bounds` remain distinct in the
descriptor passed to routed construction; neither changes its backend-kind decision.
FSL layer R owns the closed origin vocabulary (FSL FR-288, ADR-029 PV-1); CG's type is
its local projection under ADR-013 T-7. The
driver's registration conversion supplies the origin to FSL's descriptor; its registry
holds and conflict-checks that value. Neither this routed-item conversion nor CG infers one from
the backend identity, provider bytes or a side map. The current built-in
Kani route remains linked. Process-kind classification and its empty generation
output belong to IR-629; they do not change this crate boundary.

- Not `filament-driver`: the driver depends on this crate, so the reverse edge is
  a Cargo package cycle.
- Not `fsl-route`'s `BackendId`: FSL ADR-011 §2.1 and ADR-013 T-7 put no
  shared Rust crate between FSL and CG for these types; each side converts
  its data at the driver boundary. Taking it would also widen this crate's FSL edges
  (`fsl-replay` and `fsl-package`, for `ObligationIdentity`, and no other FSL crate)
  that filament-driver FR-001-AC-1 asserts.
- Not the IR model crate: the IR is target-neutral and cannot name a CG
  backend kind, and this crate depends on the IR, not the other way round.

### Per-occurrence requirement records (IR-304)

One application node can carry several FSL occurrences, each with its own
result bound and path condition (FSL FR-062, ADR-011 E7). The node id alone
therefore cannot say which claim an item makes. CG takes those facts from the
FSL requirement record the driver projects, in CG-owned types:

- `RequirementOccurrence { node_id: CheckedNodeId, role:
  CheckedOccurrenceRole, ordinal: u64 }` is CG's key for one FSL
  `OccurrenceKey`. `node_id` is in the authenticated V2 source frame, the frame
  of `RoutedGenerationItem.node_id` and of `ContractDriverResultSelection`'s
  occurrences; the driver maps FSL's `NodeKey` into it as it already maps an
  item's node. Its three fields correspond to those of the IR
  `ContractOccurrenceKeyV1`. It derives `Ord` and `Serialize`, which the IR type
  does not, so it can key a map and appear in a persisted harness identity. It
  carries the key itself, never a hash or digest of it.
- `RequirementGuard { occurrence: RequirementOccurrence, holds: bool }` is one
  FSL `PathGuard`: the guard node's `expression` occurrence and its required
  outcome.
- `RequirementRecordInput { result_bound: CheckedNodeId, conversion_context:
  Option<RequirementOccurrence>, path_condition: Vec<RequirementGuard> }` is
  the projection of one FSL `RequirementRecord`. `result_bound` is FSL's
  `ResultBound` type node in the same V2 frame: the semantic type of the
  selected narrow, or of the application when there is none. The path
  condition keeps FSL's outermost-first order.
- `RequirementRecords` wraps a `BTreeMap<RequirementOccurrence,
  RequirementRecordInput>` for the whole checked package. It is built with
  `RequirementRecords::new(map)`, so one key has at most one record by type.
  It is carried on `KaniGenerationContext.requirement_records`.
- `RoutedRequirement { occurrence: RequirementOccurrence, result_bound:
  CheckedNodeId, conversion_context: Option<RequirementOccurrence>,
  path_condition: Vec<RequirementGuard> }` is the projection of the FSL
  `RequirementItem` at one request index, in the same frame. The driver
  attaches it with `RoutedGenerationItem::with_requirement(self, requirement)
  -> Self` into a private `requirement` field.

The record carries these four FSL facts and no others. FSL's `requirements`
labels, `references`, `owner`, `extent_roots` and the item's `unbounded`
DomainKeys, `proof_bounds`, `kind` and `candidates` stay out of this input:
FR-019 settles extent, mode and backend from them, and this generator takes
that settlement as given (see "What without re-negotiating means"). CG derives
each operand's domain from the admitted package and still refuses an unbounded
one as `requires_bound`.

**Frames.** Every comparison below is made in the authenticated V2 source
frame and never compares raw ids across frames (FR-039). Two V2 node ids are
equal when `PackageItems::same_source_node` holds for them, the comparison
`selected_scalar_key` already uses; roles and ordinals compare by value. The
admitted package's result bound for a selection is the
`ContractResultBoundV1.node` of its `DirectBounded` or `Narrowed` result
context, which is in the represented V1 frame. CG translates it to V2 with
`PackageItems::original_represented_node`, the translation that publishes
`GeneratedScalarClaim.checked_bounds` in V2 identities (FR-022-AC-23). An
`Unnarrowed` or `MissingBound` context resolves no bound, and a `NotApplicable`
selection makes no result-context query, so in those cases `selected` is
`None`. `IncompleteContext` never reaches these checks, because
`ScalarSelectionMismatch` refuses it first.

**Which items need a record.** An item *has records* when `requirement_records`
holds a key whose `node_id` is the same source node as the item's `node_id`.
An item with an `OwnResult` selection must carry a `RoutedRequirement`. So must
an item with a `NotApplicable` selection that has records: FSL writes a record,
with its path condition, for every scalar application occurrence, comparisons
included. Only an `OwnResult` selection authenticates one occurrence of the
node, so CG binds a requirement only through it. A `NotApplicable` item that
has records, or that carries a requirement, is refused; the driver routes such
an item with an `OwnResult` selection. A `NotApplicable` item with no records
and no requirement (a node FSL wrote no claim for) keeps today's unguarded
behaviour.

A record mismatch is the whole-call
`RoutedGenerationError::RequirementRecord { request_index, occurrence,
mismatch }`, where `occurrence` is the item's `RequirementOccurrence`, or `None`
when the item carries no requirement, and `mismatch` is one
`RequirementRecordMismatch`, held in a `Box` to keep the whole-call error small:

- `RequirementMissing`: an `OwnResult` item carries no `RoutedRequirement`.
- `OccurrenceNotSelected`: a `NotApplicable` item has records or carries a
  `RoutedRequirement`.
- `RecordMissing`: `requirement_records` has no entry at the item's occurrence.
- `ApplicationMismatch { selected }`: the item's occurrence is not the
  authenticated `OwnResult.application` occurrence `selected`.
- `ResultBoundMismatch { item, record, selected }`: the item's and record's
  result-bound nodes differ, or `selected` is `Some` and differs from the
  record's.
- `ConversionContextMismatch { item, record, selected }`: the item's, record's
  and authenticated `OwnResult.conversion` occurrences are not all equal.
- `PathConditionMismatch { item, record }`: the two guard sequences differ in
  length, order, any guard occurrence or any `holds` value.
- `GuardContextMissing { guard }`: a guard's node is not a context root in the
  item's contiguous FR-039 context span (`PackageItems::has_context_root`), so
  the admitted package holds no accounting for the guard.

**Where the checks run.** `generate_routed` checks, in order: kind
disagreement, duplicate request index and missing context; FR-039 package
correspondence (`Package`); `ExcludedDriverIndex`; `ScalarSelectionMismatch`
over every routed Kani item; then these record checks over every routed Kani
item in ascending `request_index`; then per-item package positions (`Package`)
and `UnauthenticatedOperationView` (FR-022-AC-30). Each loop reports its first
failure, so a `ScalarSelectionMismatch` at any index precedes a record
refusal at a lower one. These checks compare against an already authenticated
selection and do not replace it: `ScalarSelectionMismatch` still reports a
selection that disagrees with the admitted lowering position (FR-022-AC-24);
`RequirementRecord` reports a FSL record that disagrees with the authenticated
selection or with the item's projection.

### Path conditions in the scalar harness (IR-304)

The driver passes each guard's node as a `ContextRoot` position in the item's
contiguous context span, after any conversion context root, so the admitted
package holds the guard's accounting and, when lowered, its expression and
references (FR-039). CG reads the guard from there and does not reparse source
text. Contract IR lowers each root on its own and has no restriction on the tag
of a root beyond the lowering profile's `supported_tags`. The routed profile
admits `Value` and `Expression` and sets `require_bounds: false`. A parameter
node (the node of a Boolean guard `if p`) and a comparison over a plain-Integer
parameter therefore both lower. No Contract IR change is needed. A guard root
can still have a non-`lowered` accounting record, for example `unsupported`
for a tag outside the profile, `invalid_body`, or a work or byte `failed`.

A guard is lowerable in one of two forms:

- a direct reference to a Boolean parameter (`if p`), whose guard node is the
  parameter node;
- an IR-confirmed `filament.op.integer.{lt,le,gt,ge,eq,ne}` comparison whose two
  operands are each a direct reference to an integer parameter typed by a
  bounded domain, or an integer literal that fits `i64`, with at least one
  parameter reference. A literal that FSL widens through a
  `filament.op.numeric.narrow` conversion (as it does for `=` and `!=`) is read
  as that literal, and a literal outside `i64` keeps its `GuardLiteralNotI64`
  reason. FSL admits the conversion only after proving the literal lies in its
  target range, so no range check is repeated. A conversion over a parameter is
  not read as that parameter and refuses as `UnsupportedGuardForm`.

Otherwise the item settles `unsupported` with no harness, as
`UnsupportedObligation::PathGuardNotLowered { guard, reason }` (wire code
`path_guard_not_lowered`). `guard` is the guard's `RequirementOccurrence`, and
`reason` is one `PathGuardRefusal` (snake-case wire names):

- `GuardRootNotLowered` (`guard_root_not_lowered`): the guard's node is not an
  admitted `lowered` context root of the call: its context root has a
  non-`lowered` accounting record, or, for a direct FR-015 caller, the node
  is not admitted at all or lies inside an admitted closure without being a
  requested root, for example a guard whose closure reaches a
  node tag outside the routed profile's supported tags.
- `UnsupportedGuardForm` (`unsupported_guard_form`): the lowered guard is
  neither form, for example arithmetic inside the guard, a call or a negation
  node.
- `UnboundedGuardOperand { parameter }` (`unbounded_guard_operand`): a lowered
  comparison reads an integer parameter with no bounded domain.
- `GuardLiteralNotI64 { value }` (`guard_literal_not_i64`): a lowered
  comparison's literal does not fit `i64`.

CG never drops a guard instead, because a harness without the guard would
test the claim off its path and misreport why it fails.

The IR-304 guarded package is one FSL-checked package holding the
functions the guard criteria route together:
`f(p: Boolean, x: Int[0, 9]): Int[0, 10] { if p then x + 1 else x + 1 }`,
`g(x: Int[0, 9]): Int[0, 10] { x + 1 }` (unguarded),
`h(x: Int[0, 9]): Int[0, 200] { if x > 5 then x + 100 else 0 }`,
`k(p: Boolean, x: Int[0, 9], m: Integer): Integer { if p then x + m else 0 }`,
`c(flag: Boolean, n: Int[0, 9]): Boolean { if flag then true else n >= 0 }`
and `j(x: Int[0, 9]): Int[0, 200] { if x > 20 then (if x + 1 > 5 then x + 100 else 0) else 0 }`.

**Per-item precedence.** An item can meet several per-item refusals at once.
The generator reports the first that applies, in this order:

1. an FR-014 claim refusal (`requires_bound`, `oracle_refused` or
   `no_derivable_claim`), including `unsatisfiable_bound` while the claim's bounds are
   derived, and `caller_declared_operation`, which is settled from the operation's provenance
   before any guard is considered;
2. `operation_not_rendered` (FR-015 has no scalar renderer for the operation,
   for example an integer comparison claim);
3. `path_guard_not_lowered`, for the first guard in outermost-first order that
   is not lowered, with reasons checked in the order `GuardRootNotLowered`,
   `UnsupportedGuardForm`, `UnboundedGuardOperand`, `GuardLiteralNotI64`;
4. `domain_not_representable_in_i64` for an operand bound or literal, or for the
   declared domain of a guard parameter that does not fit `i64`;
5. `path_condition_unsatisfiable`;
6. `result_bound_unreachable`.

A claim that cannot be generated or rendered is reported for that cause,
whatever its guards, so its reason does not change between slices. Narrowing
needs every guard lowered and every range in `i64`, so it follows steps 3
and 4.

Each parameter a guard reads is bound to a harness variable. When an operand
position of the claimed application directly references the same parameter
(its FR-014 operand range is `Bound`), the guard reads that operand's symbolic
input; when several positions reference it, the guard applies to each of
them. Otherwise the harness draws one guard input for the parameter over its
own declared domain, which no operand reads. A guard therefore never narrows
an operand ranged by inference or by the result bound. That is sound: such an
operand keeps its wider range, so the proof covers a superset of the guarded
executions. The harness draws the operand inputs in call order and then the
guard inputs in `guard_inputs` order: by first read in the path condition,
outermost guard first, left operand before right.

A narrowed harness keeps the replay body of the admitted claim: the retained body carries the
admitted operand ranges FSL's operator parity runs over, and each narrowed operand range of the
harness lies inside the matching admitted range, so a falsifying witness of the guarded harness is
an input of the admitted claim and reaches parity like an unguarded one. An unguarded harness
keeps equal ranges.

Every lowered guard is emitted as one `Statement::Assume` in outermost-first
order, after all symbolic inputs and before the oracle call. `holds = false`
assumes the comparison's negation. An empty path condition adds no input and
no assumption.

Interval narrowing is an analysis of those same assumptions, not a second
mechanism. A comparison written with its literal on the left is first
mirrored so that the parameter is on the left: `c < x` becomes `x > c`, `c <= x`
becomes `x >= c`, `c > x` becomes `x < c`, `c >= x` becomes `x <= c`, and `eq`
and `ne` are unchanged. A guard with `holds = false` then takes the negated
operator (`lt`/`ge`, `le`/`gt` and `eq`/`ne` swap). For the resulting
`parameter <op> c`, CG intersects the parameter's interval `[min, max]` with
the interval the comparison admits: `lt c` gives `[min, c - 1]`, `le c` gives
`[min, c]`, `gt c` gives `[c + 1, max]`, `ge c` gives `[c, max]`, `eq c` gives
`[c, c]`, and `ne c` removes `c` only when it is an endpoint. A Boolean guard
keeps only its required value. A comparison between two parameters narrows
nothing. Guards on one parameter intersect in order. Every value removed
falsifies an assumed guard, so the harness drops no execution the claim covers.
The narrowed interval is the symbolic range of each operand bound to that
parameter (still one range per operand, as FR-022-AC-13 requires) and of its
guard input, and it is the input to FR-015's reachable-result check. The
`Statement::Assume` for a narrowing guard is still emitted, so the harness
text states every guard whether or not narrowing captured it.

If a parameter's domain becomes empty, the occurrence lies on a path no input
reaches. FSL accepts such a dead branch, so CG neither proves its claim
vacuously nor reports `result_bound_unreachable`. It settles the item
`unsupported` with no harness as `UnsupportedObligation::PathConditionUnsatisfiable
{ guard, parameter, declared }` (wire code `path_condition_unsatisfiable`).
`guard` is the guard at which the domain became empty, `parameter` is the
parameter node, and `declared` is its declared `ScalarGuardDomain`:
`Integer { minimum, maximum }` or `Boolean` (for example
`if p then (if p then 0 else x + 1) else 0`, whose `x + 1` requires `p` and
`!p`). This check runs before the reachable-result check. A guard set that is
infeasible but not detected by narrowing (for example two parameters compared
against each other) still yields a harness. Its existing `completed` cover lies
after the assumptions, so Kani reports the cover unsatisfied and FR-017
records `CoverUnsatisfied`, never `Verified`.

FR-015 owns the closed `UnsupportedObligation` vocabulary; it lists both new
codes and points to this requirement for when they arise. Both widen the
reason vocabulary a driver reads under the unchanged `unsupported` disposition.

The harness identity `ScalarObligationIdentity` gains three fields:

- `requirement_occurrence: Option<RequirementOccurrence>`, the item's
  occurrence key, set on the routed path. It is serialized as its node, role
  and ordinal fields and omitted when `None`, so the records of a direct
  FR-015 caller keep their bytes.
- `path_condition: Vec<RequirementGuard>`, in outermost-first order, omitted
  when empty.
- `guard_inputs: Vec<ScalarGuardInput>`: each guard input's identifier,
  parameter node and narrowed `ScalarGuardDomain`, in draw order, omitted when
  empty.

FR-032 decodes a falsified guarded harness's playback with these guard inputs
(FR-032-AC-19).

This is the interim structural identity the ADR-013 obligation identity needs.
It carries typed fields, not text. IR-815 owns the canonical `qocc2_`/`qpkg2_`
text renderings of FR-002-AC-25/26 for the tri-state proptest harness. When
that lands, a text form of a scalar harness occurrence is rendered from
`requirement_occurrence` alongside the typed field, so IR-304 does not wait for
IR-815.

## Inputs

- The admitted IR `ContractPackageV1`, by reference, from the strict FR-330
  reader, with source-authenticated operation views for any route requiring
  mode, law-definition or member-target facts. This generator does not re-check
  the package identity the driver expected; that is the IR reader's.
- The complete `ContractRequestPosition` lowering sequence, one entry per
  admitted accounting record. A bound driver item is the `DriverItem` position
  defined in FR-039; it carries the original node key and
  caller-authored `ContractDriverResultSelection`; an excluded accounting-only
  position carries its original key and occupies a driver index but is never
  routed; a `ContextRoot` carries a context-only key and belongs to the
  preceding bound driver item's contiguous context span. Driver indexes count
  bound driver items and excluded positions, but not context-only roots (FR-039).
- For every routed Kani item with an `OwnResult` selection, the driver's
  `RoutedRequirement` projection of FSL's `RequirementItem::{occurrence,
  result_bound, conversion_context, path_condition}` at that request index,
  and, in `KaniGenerationContext.requirement_records`, the originating
  checked package's `RequirementRecords` keyed by occurrence. The record map is
  in-process E7 input (FSL ADR-011), not a member of v2 package bytes. Each
  path-condition guard's node is a `ContextRoot` in the item's context span.
  A `NotApplicable` item carries no requirement and is valid only when the map
  holds no record for its node.
- The routed items, each a `RoutedGenerationItem` made by the CG-owned public
  constructor `RoutedGenerationItem::from_descriptor(request_index, node_id,
  backend, descriptor) -> Result<RoutedGenerationItem,
  RoutedItemConstructionError>`:
  - `request_index` (public): the bound driver's index in the full request,
    including excluded accounting-only positions but not context roots, as
    recorded in both FR-019 settlement `request_index` fields; it is not the
    FR-331 envelope item index;
  - `node_id` (public): the IR `CheckedNodeId` of the item's checked node. The driver
    reads it from its own request item at that index;
  - `backend` (private): the routed `Candidate` fixed by the constructor;
  - `kind` (private): a `BackendKind` field set by the constructor through
    `BackendKind::from_descriptor` (FR-019). The driver passes the same CG
    descriptor it projected for negotiation and cannot supply a hand-built
    `Process(id)` as an item's kind.
  - `scalar_selection` (private): for a Kani scalar route, the driver binds the
    authenticated `ContractDriverResultSelection` with
    `with_scalar_selection(&contract_package, selection)`. Generation compares
    the package identity and selection with the admitted driver
    position and validates the selected occurrence/context before producing
    any oracle or harness artifact.
  - `requirement` (private): the `RoutedRequirement` the driver binds with
    `with_requirement(requirement)`; `None` until bound.
  - `verus_selection` (private): for `Verus`, the original checked package
    and exact FR-483 routed postcondition occurrence, with the identity of the
    original FR-833 target and verifier admission. The driver attaches this
    typed selection with `with_verus_selection`. CG checks it against the
    admitted bound position and source correspondence. The context map
    supplies the matching data and cannot select a different claim or target.
  The constructor refuses a backend identity different from
  `descriptor.identity` as typed
  `RoutedItemConstructionError::DescriptorBackendMismatch { backend,
  descriptor }`. A linked descriptor with no built-in kind refuses as
  `RoutedItemConstructionError::UnknownLinkedBackend { backend }`.
- `GenerationContexts`: the optional `kani` and `verus` generation contexts
  and exhaustive kind handling required by this entry point. The `kani` field holds a
  `KaniGenerationContext`:
  - `ceilings` and the FR-015 unwind policy: an explicit numeric bound in
    `1..=1024` retains its numeric identity encoding and `--unwind N` in both
    proof and witness vectors; `toolchain_default` is an allowed policy whose
    stable identity encoding is the string `toolchain_default` and whose proof
    and witness vectors omit the unwind option. An explicit bound outside the
    range refuses the whole request as FR-015 specifies;
  - `requirement_records`: `&RequirementRecords` for the checked package. An
    empty map is the explicit statement that no record exists.

  The `verus` field holds a `VerusGenerationContext` keyed by the original
  driver request index. Each entry supplies the original checked package and
  occurrence, the owner-admitted checked clause and complete FSL FR-307
  binding projection for that occurrence, and the original owner-admitted
  FR-833 library target and verifier entry point. These are typed in-process
  inputs. An entry with no full projection holds explicit absence. A
  membership-only answer cannot fill the projection.

  The caller supplies the Kani context when routing Kani items. `Process` needs
  no generation context because its output is empty. Adding a `BackendKind`
  variant without an arm in generation dispatch or `GenerationContexts::has`
  does not compile.

## Outputs

- `RoutedGeneration`:
  - `items`: one `RoutedItemOutput` per routed item, in ascending
    `request_index`, each carrying its `request_index`, routed `backend`, exact
    admitted record and source occurrences, and a `KindOutput`;
  - `rejected`: the backend kinds whose arm rejected its whole group; only
    Kani can reject its group in this version, so this list is empty or `[Kani]`;
  - `claim_map`: `Some` when a Kani group ran, holding the FR-014
    `ClaimMap<ExactScalarClaim>` the arm derived for that group, and `None`
    otherwise;
  - `oracle_artifacts`: `Some` when a Kani group ran, holding the FR-014 oracle
    crate (`Cargo.toml`, `src/lib.rs`, `claim-map.json`) that
    package-backed scalar generation returned for the group's lowered items,
    and `None` otherwise. A `Generated` claim's oracle symbol is
    defined in that `src/lib.rs`, which is the standalone FR-014 oracle crate
    source. Each harness embeds its own oracle's source (FR-015), including
    that oracle's definition and a `use filament_contract_runtime::exact
    as rt;` line, so it needs a crate that depends on `filament-contract-runtime`.
    The load-bearing returned artifact is `Cargo.toml`, which carries that
    dependency (with `features = ["exact"]`) and
    `[workspace]`. To run a harness the driver writes the returned `Cargo.toml`
    and the harness's `rust.contents` as `src/lib.rs`, because
    `execute_kani_obligation` refuses with `HarnessNotInCrate` unless the
    crate's `src/lib.rs` contains the harness source byte for byte.
    `execute_kani_obligation` accepts this `KaniScalarObligationHarness`
    directly (FR-017-AC-11): the driver assembles the request the same way
    for either harness kind, and runs it through the one execution path
    FR-017 owns. The driver
    does not write the returned `src/lib.rs` as well: appending the harness to
    it duplicates the `use ... as rt` line and the oracle definitions. The
    `claim-map.json` equals the complete in-memory `claim_map`, including typed
    refused claims. `oracle_artifacts` is `Some` even when the Kani
    arm rejected the whole group (`rejected` lists `Kani`, no harness exists),
    matching `claim_map`.
- `KindOutput` has a `PackageRefused` outcome for an IR-refused position, plus
  one variant per `BackendKind`. `KindOutput::Process` is empty.
  `KindOutput::Verus` carries one FR-059 `VerusArtifact` or typed item-local
  refusal. The owning `RoutedItemOutput` retains the route's original index,
  backend and admitted source correspondence in either case.
  `KindOutput::Kani` carries
  the item's FR-015 `ObligationRecord` and its
  `Option<KaniScalarObligationHarness>`. Every request index inside that
  record, meaning `request_index` and a `DuplicateItem`'s `first_index`, is
  the driver's request index, not a position in the Kani group. A routed
  scalar harness's `ScalarObligationIdentity` carries the item's
  `requirement_occurrence`, `path_condition` and `guard_inputs`.
- Or one `RoutedGenerationError` for the whole call, including `ContractScalar`
  when package-backed scalar generation fails as a whole.

## Behavior

- The generator shall dispatch generation through one arm per variant of
  `BackendKind`, with no catch-all arm, so that a backend kind with no
  generation arm fails to compile.
- The generator shall group routed items without relying on `BackendKind::ALL`
  to enumerate dynamic `Process(id)` values. The category order is Kani,
  Verus, then Process, with process identities ordered bytewise within their
  category. It shall produce the specified
  request-index-ordered output for every permutation of the routed-item slice.
- The generator shall take each item's backend and backend kind from its
  routed input.
- CG SHALL verify before dispatching any generation arm that each routed
  item's `request_index` names a bound driver item in the complete lowering
  sequence and that its `node_id` matches that position. CG SHALL refuse a
  routed item naming an excluded accounting-only driver index as
  `RoutedGenerationError::ExcludedDriverIndex { request_index, node_id }` for
  the whole call, before any oracle or harness is produced.
- CG shall make `RoutedGenerationItem.backend` and `.kind` private.
- CG shall leave `RoutedGenerationItem.request_index` and `.node_id` public.
- CG shall require the public constructor above for a caller to create a
  routed item.
- For a linked descriptor named `kani`, CG's constructor shall select `Kani`.
- For a linked descriptor named `verus`, CG's constructor shall select `Verus`.
- For a process-origin descriptor, CG's constructor shall select
  `Process(descriptor.identity)`, regardless of identity text.
- For a linked descriptor whose identity has no built-in kind, CG's
  constructor shall refuse with `UnknownLinkedBackend`.
- The generator shall compute no candidate set, read no backend registry, settle no
  disposition and choose no backend.
- If an item's routed kind does not match its routed backend's identity under
  the built-in lookup or `Process(id)` identity comparison, then the generator shall refuse
  the whole call with `BackendKindDisagrees`, naming the request index, the
  routed backend, the routed kind and the converted kind or its absence, with
  nothing generated. For a crate-internal `Process(id)` mismatch, `converted` shall
  be `Some(Process(item.backend.identity))`; for a built-in lookup miss it is
  `None`.
- If two routed items share one request index, then the generator shall
  refuse the whole call with `DuplicateRequestIndex`, naming that index,
  with nothing generated.
- If any routed Kani item lacks its `GenerationContexts` field,
  then the generator shall refuse the whole call with `MissingKindContext`,
  naming that kind, with nothing generated.
- The generator shall check the three refusals above in that order and report
  the first failing check. The first two name the lowest offending request
  index; `MissingKindContext` names a kind and no request index.
- The generator shall ignore a context whose kind has no routed item.
- When no item is routed, the generator shall return an empty
  `RoutedGeneration`.
- When generating for the Kani kind, the generator shall consume each admitted
  lowered item through the selected FR-049 result context and generate one
  scalar claim or typed refusal for that driver position. A package-refused
  position does not enter the Kani group. It shall order the claims by node id
  and selected occurrence key within an equal node id.
- When generating for the Kani kind, the generator shall return the artifacts
  package-backed scalar generation produced, unchanged, in
  `RoutedGeneration.oracle_artifacts`, including when no node of the group is
  derivable and when the group is rejected.
- When generating for the Kani kind, the generator shall call
  `negotiate_kani_obligations` exactly once, with one
  `ObligationItem::ScalarClaim` per routed Kani item in ascending
  `request_index` order, over the package, the claim map so built and the
  item's `node_id`, and with the context's subject path and unwind. The caller
  supplies no claim map.
- If `negotiate_kani_obligations` refuses the Kani group as a whole, then the
  generator shall refuse the whole call with `Kani`, carrying that
  `KaniObligationError` unchanged, with nothing generated.
- If the Kani group is rejected because an item is `invalid_request`, then the
  generator shall list `Kani` in `rejected` and return every Kani item's record
  with no harness.
- The generator shall join each Kani harness to its item through the record's
  `harness_symbol` and never by position.
- If the Kani arm emits two harnesses with one `harness_symbol`, then the
  generator shall refuse the whole call with `DuplicateHarness`, naming the
  `module::harness` path of the second, with nothing generated.
- If FR-015 reports a number of records other than the number of items in
  the Kani group, then the generator shall refuse the whole call with
  `RoutedGenerationError::KaniRecordCountMismatch { records, items }`, with
  nothing generated, and shall not pair the shorter of the two (NFR-005).
- The generator shall rewrite every position FR-015 reports into the driver's
  request index.
- If FR-015 reports a `DuplicateItem` whose `first_index` is not a position in the Kani group, then
  the generator shall refuse the whole call with
  `RoutedGenerationError::KaniDuplicatePositionOutOfRange { first_index, items }`, with nothing
  generated, and shall not index the group by it. `generate_kani` pairs, rewrites and joins the
  records through `route_records`, which rewrites each position with `rewrite_duplicate_position`
  (NFR-005-AC-6).
- The generator shall report every routed item exactly once, under its routed
  backend and the `KindOutput` variant of its routed kind. An item the arm
  refuses keeps its typed refusal and no artifact, and no other kind's arm is
  invoked for it.
- When generating for a process-provider kind, the generator shall return an
  empty `KindOutput::Process` for each routed item, with no CG artifact or CG
  adapter, execution or terminal-record call. The driver's plugin host owns
  the process adapter and terminal result (FSL ADR-029 PV-4).
- If a routed Kani item's requirement or its keyed record fails a check of
  "Per-occurrence requirement records", then the generator shall refuse the
  whole call with `RequirementRecord { request_index, occurrence, mismatch }`
  before any oracle, harness or obligation identity is produced.
- The generator shall run the requirement-record checks after the
  `ScalarSelectionMismatch` check of every routed Kani item and before any
  per-item package-position or `UnauthenticatedOperationView` check.
- The generator shall run the requirement-record checks for routed Kani items
  in ascending `request_index` and report the first failing item.
- The generator shall check one item in the order `RequirementMissing` or
  `OccurrenceNotSelected`, `RecordMissing`, `ApplicationMismatch`,
  `ResultBoundMismatch`, `ConversionContextMismatch`, `PathConditionMismatch`,
  `GuardContextMissing`.
- The generator shall look up a record only at the item's exact
  `RequirementOccurrence` key.
- The generator shall compare node identities of a requirement, a record and a
  selection in the authenticated V2 source frame, translating an admitted
  result-bound node with `original_represented_node`.
- If a routed Kani item with a `NotApplicable` selection has records for its
  node or carries a requirement, then the generator shall refuse the whole
  call with `RequirementRecord` and `OccurrenceNotSelected`.
- The generator shall emit each lowered guard of an item's path condition as
  one `Statement::Assume`, in outermost-first order, after every symbolic input
  and before the oracle call.
- When a guard compares a parameter with a literal, the generator shall range
  each symbolic input bound to that parameter over the parameter's declared
  interval intersected with the interval the guard admits.
- If a guard's context root is not lowered or the guard is not one of the two
  lowerable forms, then the generator shall settle the item `unsupported` as
  `PathGuardNotLowered` with the matching `PathGuardRefusal` and no harness.
- If narrowing empties a parameter's domain, then the generator shall settle
  the item `unsupported` as `PathConditionUnsatisfiable` with no harness.
- The generator shall report one per-item refusal, the first in the
  "Per-item precedence" order.
- The generator shall set `ScalarObligationIdentity.requirement_occurrence` of
  a routed scalar harness to the item's occurrence key.
- The generator shall return byte-identical output for equal inputs,
  whatever the order of the routed-item slice.
- The generator shall render a harness whose bytes and identity are
  independent of the item's request index and of which candidate of its backend routed it.

### Linked Verus generation

The `generate_routed` Verus arm SHALL look up its own context by the route's
original driver request index. Missing context or row yields local
`MissingVerusContext`. Missing full projection, including membership-only
input, yields local `MissingVerusBindings`. A different checked package,
occurrence or admitted target association yields local `VerusContextMismatch`.
These refusals name the original index, selected occurrence and available
source locus. They produce no artifact and leave siblings' outputs intact.
Optional Verus context is checked inside its item arm. It does not trigger
the whole-call Kani `MissingKindContext` check.

With matched context, the arm SHALL pass the original route and its exact
checked projection and admitted Rust target to
[FR-059](FR-059-linked-verus-operation-contract.md) in `Postcondition` mode.
The arm SHALL preserve the route's request index and backend with the artifact
or the typed refusal. Generation produces no verifier verdict or new
disposition.

### HP-1 two-call Kani operation contract

For a routed finite HP-1 code item, Codegen SHALL consume the genuine FR-180
checked step-relation occurrence and its two ordered execution bindings.
Preserve the original source snapshot, obligation and occurrence identities,
per-lane representations and domains, and declared finite scope through
emission and evidence binding. The model `temporal-satisfaction` obligation
and code `operation-contract` obligation have distinct identities and each
settles on its own evidence. Use the shared prepared-member and AD-004
`HarnessSpec` renderer.

Draw the full Cartesian product of the two lanes' declared pre-state types
and argument domains. For each lane, check that each demanded premise is
defined under its preceding premises before filtering on truth. Apply all
declared model invariants and the effective precondition. Reachability does
not restrict this domain. Check feasibility of the joint premise separately
with a cover after the premises and before the calls. An empty joint premise
settles `inconclusive` with `KaniVacuousProof`. An undefined demanded premise
retains its own violation and locus.

Execute each original bound Rust body once from its own admitted state and
arguments, with disjoint state and independent choices. Include every admitted
outcome, including nondeterministic and error outcomes. Assert that the checked
relation is defined and true on the ordered pair of actual observations.
The implementation's claimed posts and frames cannot filter an actual
outcome. Retain the declared domain and finite unwind bounds. Preserve the
first stop and all caller bounds through preparation, execution, confirmation
and teardown in one proof budget, with maxima of 300 seconds and
16,000,000,000 bytes under FSpec ADR-005 §9.

Only a nonvacuous, complete check of the exact finite one-step domain can
settle `proved` with its `Checks` extent. This result applies to that
operation contract. A separately requested bounded-depth transition search
keeps its bounded-refutation outcome. A candidate refutation carries, in
binding order, each execution's typed pre-state, arguments, reported result
and post-state. Pass the candidate pair with its original obligation,
prepared members and emitted artifact identity to the existing E9/FR-841
confirmation. Admit both pre-states and argument vectors against the original
scope. Under the same proof budget, execute each original bound Rust operation
once from its admitted input and retained source snapshot, independently for
each lane. Authenticate each execution's typed pre-state, arguments, result
and post-state against the candidate using the actual outcomes and effects.
Any disagreement in claimed result or post-state retains the existing typed
`ReplayParity` inconclusive cause. Once both executions agree, FSL's native
clause evaluator checks the exact FR-180 relation once over the confirmed
pair. False reproduces the violation. True retains `ReplayParity`.
Evaluating a supplied model tuple alone supplies no code refutation.
Replay needs no reachability prefix.

Genuine producer integration and executable renderer coverage are planned
under IR-1466.

### Timing agreement obligations

For a routed timing obligation, Codegen SHALL consume the exact
`TimingObligation` variant that FSL supplies under FR-252. Resolve plan and
contract identities, clock, epoch, interval, rate and observation identities
from the checked plan or contract and its existing bindings. Keep the original
occurrence, domain, source and selected tool through the shared proof program,
renderer, evidence and replay boundaries. Missing or mismatched checked
bindings take the owning typed refusal.

- **KG-1** `MonitorAgreement { plan, events }` checks every admitted
  observation sequence of length zero through `events`, retaining symbolic
  integer timestamps and the plan's declared domains. Execute the production
  monitor and compare the typed observation for every prefix and every
  authorized closing operation against the independent layer-5 TemporalTrace
  reference. Include demanded faults and unresolved positions. An open prefix
  remains open when its event horizon is reached. The producer's default
  agreement horizon is eight events. This horizon is distinct from the
  transition-product bound `k`.
- **KG-2** `TickArithmetic { plan, width_bits, buffers, rate }` checks
  the selected production arithmetic over the plan's exact admitted tick,
  width, epoch, rate, interval and maximum reading-gap premises. Check that
  demanded computations are defined and avoid panic and unintended overflow.
  Compare modular differences, including wrap, against exact elapsed ticks
  under the declared maximum gap. Check each declared buffer capacity under
  the admitted rate, including simultaneous endpoints and the burst
  allowance. Preserve the plan's endpoint and ordering rules and compare
  with exact arithmetic.
- **KG-3** `TimestampContract { contract }` uses the exact checked
  `ClauseId` and at least two named integer timestamp parameters selected
  for that contract. Preserve the clause's checked role and its domains,
  relevant premises and goals. When the selected role owes an executable
  observation, execute the original resolved Rust body once per single-step
  execution and check the clause against the demanded typed observations.
  For a selected timeout postcondition, for example, the timeout branch
  must actually be taken when the checked predicate over `now` and `start`
  requires it. Preserve applicable safety and frame obligations and retain
  every admitted outcome.

A completed exact finite agreement theorem applies only to its stated
domain and horizon. Finite exact one-step arithmetic and timestamp contracts
retain their operation-contract result semantics. Multi-step searches use
the existing bounded transition product and its bounded-refutation outcomes.
Disagreement supplies a typed candidate for the existing native confirmation
path, with the original plan or contract and observation identity. The same
proof budget covers all phases, with maxima of 300 seconds and
16,000,000,000 bytes. A reached limit retains the original FR-255 stop and
setting instead of a completed result.

KG-4 is the boundary for physical elapsed time and worst-case execution
time. Those claims require measured evidence and FSL supplies no code proof
obligation for them. Schedulability remains with FSL's scheduling engine and
measured premises. Production timing generation and qualification remain
planned under IR-1467.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-022-AC-1 | Generation dispatches one arm per variant of the closed `BackendKind` through an exhaustive `match` with no catch-all, and `GenerationContexts::has` handles each variant; adding a variant without either arm does not compile. `Process` requires no context. | Analysis |
| FR-022-AC-2 | For a set of routed Kani items, each record and harness in the output equals what `negotiate_kani_obligations` returns for the same items in ascending request-index order with the same context. The one difference is that every index inside a record is the driver's request index, and each harness is paired with the record whose `harness_symbol` names it. | Test (TC-033) |
| FR-022-AC-3 | The entry point accepts no backend registry, candidate set, extent or capability kind, and constructs no FR-019 `Disposition`. | Test (TC-033) |
| FR-022-AC-4 | PLANNED (IR-629 internal-invariant test migration). A crate-internal malformed routed Kani item whose private backend identity has no CG built-in kind, or converts to a kind other than Kani, refuses the whole call as `BackendKindDisagrees`, naming the request index, backend, routed kind and converted kind or its absence, with no artifact. | Test (TC-033) |
| FR-022-AC-5 | Two routed items with one request index refuse as `DuplicateRequestIndex` naming it. A routed Kani item without Kani context refuses as `MissingKindContext` naming Kani. Each returns no artifact. | Test (TC-033) |
| FR-022-AC-6 | A Kani group-level refusal (for example an unwind outside `1..=1024`, or an unparsable subject path) is returned as `Kani` carrying the unchanged `KaniObligationError`, with no artifact. | Test (TC-033) |
| FR-022-AC-7 | A Kani group containing an `invalid_request` item is listed in `rejected`, and every Kani item's record is returned with no harness. A `DuplicateItem` reported by FR-015 has `first_index` rewritten to the driver's request index of the first occurrence. On the FR-330 package path, an identical selected scalar occurrence pair also retains FR-039's earlier typed `DuplicateRequest` claim refusal at both positions. | Test (TC-033) |
| FR-022-AC-8 | Every routed item appears exactly once in `items`, in ascending request index, under its routed backend and the `KindOutput` variant of its routed kind. An item the arm refuses at lowering keeps its typed FR-015 refusal and no harness. An empty routed set returns an empty result. | Test (TC-033) |
| FR-022-AC-9 | Regeneration from equal inputs is byte-identical, and a permutation of the routed-item slice yields an identical result. The same node routed at a different request index or under another candidate of the same backend yields a byte-identical harness when the admitted FR-330 package and selected occurrence are the same. | Test (TC-033) |
| FR-022-AC-10 | The Kani arm derives each item's operation and domain from the package alone; the caller supplies no claim map, and `x + 1` over a parameter `Int[0, 9]` routes to a supported `filament.op.integer.add` harness with arguments `[0, 9]` and `[1, 1]` (the literal at its own value, FR-015-AC-16). | Test (TC-033) |
| FR-022-AC-11 | An item with no derivable descriptor keeps its typed refusal and no harness, and its siblings' records and harnesses are unaffected. On the FR-330 package path, an absent root retains its exact admitted `InvalidInput` accounting and `PackageRefused` output before Kani. On a direct FR-015 request, a node absent from the graph is `invalid_request` and rejects the group. A node that does not lower or has a refused bound keeps the FR-015 disposition it has when its claim is generated by FR-014 (`requires_bound`, `blocked_on_upstream`, `unsatisfiable_bound`). A repeated selected pair on the FR-330 path retains FR-039's earlier `DuplicateRequest` claim refusal at both positions, while FR-015 reports `duplicate_item` for the second item. | Test (TC-033) |
| FR-022-AC-12 | `RoutedGeneration.claim_map` is `Some` after a Kani group and contains one claim per selected node/occurrence admitted past FR-039 accounting, retaining any earlier typed `DuplicateRequest` refusal; an underivable node has one refused claim of provenance `underived`, ordered by node id and then selected occurrence key. | Test (TC-033) |
| FR-022-AC-13 | The Kani arm routes an integer node over bounded parameters to a supported harness whose arguments are one range per operand and whose result assertion uses the result bound: `a + b` over `[0, 9]` and `[10, 20]` with result `[0, 29]` has arguments `[0, 9]` and `[10, 20]`; `-e` over `[1, 9]` with result `[-9, -1]` and `e * f` over `[1, 9]` and `[100, 200]` with result `[100, 1800]` are supported; a node with a plain-typed `reference` operand beside bounded typing (FR-014-AC-25) settles `requires_bound` and has no harness. | Test (TC-033) |
| FR-022-AC-14 | `RoutedGeneration.oracle_artifacts` is `Some` after a Kani group and `None` when nothing is routed. Its `claim-map.json` equals the complete package-derived claim map, including typed refused items; a group with no generated claim still returns its crate. For `x + 1` over a parameter `Int[0, 9]`, each `Generated` claim's oracle symbol is defined in the returned `src/lib.rs` and appears in the supported harness's Rust source. | Test (TC-033) |
| FR-022-AC-15 | The Kani arm routes the packages FSL emits for `x + 1` over `x: Int[0, 9]` into `Int[0, 10]`, `x + y` over `Int[0, 9]` and `Int[10, 20]` into `Int[10, 29]`, and `-z` over `Int[0, 9]` into `Int[-9, 0]` (a literal as a reference to its own `value` node, the declared bound on a narrowing `conversion` consuming the plain-typed arithmetic node) to supported harnesses with arguments `[0, 9]` and `[1, 1]`; `[0, 9]` and `[10, 20]`; and `[0, 9]`, each asserting the result against the conversion's bound (`[0, 10]`, `[10, 29]`, `[-9, 0]`). In that shape a plain-Integer parameter beside a bounded one, and a reference to a `value` node whose body is not a literal, settle `requires_bound` without a harness. On the FR-330 package path, a node consumed by two distinct conversions uses the caller's exact selected conversion; the direct checked-package FR-014 path retains its `AmbiguousBound` refusal when no conversion is selected. | Test (TC-033) |
| FR-022-AC-16 | Two Kani harnesses with one `harness_symbol` refuse the call as `DuplicateHarness` naming the second harness's `module::harness` path, and no harness is overwritten or dropped. | Test (TC-033) |
| FR-022-AC-17 | PLANNED (IR-629). A routed `Process(id)` item appears exactly once with its own identity and empty `KindOutput::Process`, without a generation context or membership in `BackendKind::ALL`. | Test (TC-046) |
| FR-022-AC-18 | PLANNED (IR-629). A crate-internal routed `Process(id)` item whose private backend and kind disagree refuses the whole call as `BackendKindDisagrees` with `converted=Some(Process(item.backend.identity))` and no generated output. | Test (TC-046) |
| FR-022-AC-19 | PLANNED (IR-629). Permuting a routed-item slice containing Kani and multiple process identities leaves its request-index-ordered output unchanged. | Test (TC-046) |
| FR-022-AC-20 | `RoutedGenerationItem.backend` and `.kind` are private while `request_index` and `node_id` remain public; external callers cannot create an item with a hand-built `Process(id)` or reassign its backend after `from_descriptor` construction. | Analysis |
| FR-022-AC-21 | PLANNED (IR-629). `from_descriptor` constructs Kani for a linked `kani` descriptor and `Process(id)` for a process descriptor with the same identity text. An unknown linked identity never produces Process. | Test (TC-046) |
| FR-022-AC-22 | PLANNED (IR-629). `from_descriptor` rejects a backend identity different from the descriptor identity as `DescriptorBackendMismatch`, naming both; it rejects an unknown linked identity as `UnknownLinkedBackend`, naming the backend. Neither refusal produces a routed item. | Test (TC-046) |
| FR-022-AC-23 | After FR-019 authenticates two `integer.add` driver items on one admitted ContractPackage with distinct selected application/direct-`numeric.narrow` pairs, routed generation retains the pair for each item in its claim and harness identity and asserts against its own selected result bound. The two generated harnesses have distinct identities and expected ranges; a fresh settlement of a changed selection changes or refuses only that item, without borrowing the other bound. | Test (TC-033) |
| FR-022-AC-24 | A routed scalar item's retained authenticated selection and its driver lowering position must name the same application/conversion pair in the same admitted ContractPackage. A changed pair, missing conversion context root or occurrence absent from that package refuses the whole call with a typed selection error before any harness. No package-wide bound search, source-text reparse or copied FSL context supplies a replacement. | Test (TC-033) |
| FR-022-AC-25 | The public CG API exposes the concrete `ContractScalarError` carried by `RoutedGenerationError::ContractScalar`, so an external driver can match `ContractScalarError::Oracle(OracleGenerationError::SourceTooLarge { bytes, limit, setting })` and distinguish the scalar source ceiling from request-accounting and other oracle failures without parsing text or naming a private module. | Test (TC-033) |
| FR-022-AC-26 | Given the checked FSL RR-16 package with two `x + 1` occurrences of one application node, directly narrowed to `Int[0, 10]` and `Int[0, 20]`, each routed item carries the `RoutedRequirement` projected from its FSL `RequirementItem` in the V2 frame, and `KaniGenerationContext.requirement_records` holds both records. Both items are `Supported` and each harness asserts its own result bound (`[0, 10]` at the first occurrence's request index, `[0, 20]` at the second); reversing the routed-item slice leaves every per-request-index result unchanged. In this fixture each admitted `ContractResultBoundV1.node` differs from the record's V2 `result_bound` until translated with `original_represented_node`, so a raw cross-frame comparison would refuse this valid input as `ResultBoundMismatch`. Exchanging only the two items' `RoutedRequirement` values refuses the whole call as `RequirementRecord` with `ApplicationMismatch` at the lower request index, so the pairing follows the occurrence key and not the node id or slice position. | Test (TC-033) |
| FR-022-AC-27 | For FSL-emitted `if p then x + 1 else x + 1` over `p: Boolean` and `x: Int[0, 9]` into `Int[0, 10]`, the two `x + 1` occurrences of one application node have path conditions `[(p, holds=true)]` and `[(p, holds=false)]`. Each harness draws one Boolean guard input for `p` and contains exactly one `Statement::Assume` of it before the oracle call: `p` for the then item and `!p` for the else item. Each identity's `path_condition` and `guard_inputs` list that guard and input. A nested path `[(p, holds=true), (q, holds=true)]` assumes `p` before `q`. Exchanging the two records' path conditions together with the items' projections exchanges the two assumptions. An item with an empty path condition has no guard input and no guard assumption. | Test (TC-033) |
| FR-022-AC-28 | Starting from the valid FR-022-AC-26 input, each single change below refuses the whole call as `RequirementRecord` naming the changed item's request index and occurrence, with no `RoutedGeneration`, oracle artifact, claim map or harness: removing the item's `RoutedRequirement` (`RequirementMissing`, `occurrence: None`); removing its record from `requirement_records` (`RecordMissing`); changing the item's occurrence ordinal to one with a record but not the authenticated application (`ApplicationMismatch`); replacing the item's or the record's result bound with the other occurrence's (`ResultBoundMismatch`); replacing the item's or the record's conversion context with the other occurrence's (`ConversionContextMismatch`); and adding a guard to the record only (`PathConditionMismatch`). The other occurrence's record of the same node stays present throughout, so a lookup by node id would generate instead of refusing. With two items failing, the lower request index is reported. | Test (TC-033) |
| FR-022-AC-29 | Given an admitted package whose complete lowering sequence has bound driver items at indexes 0 and 2 and an excluded accounting-only position at index 1, a routed item with `request_index` 1 and the excluded position's exact `node_id` refuses the whole call as `ExcludedDriverIndex { request_index: 1, node_id }` before any generation arm, oracle or harness. The same routed backend and descriptor at indexes 0 and 2 remain valid controls, and CG never substitutes an envelope position or the next bound item's selection for index 1. | Test (TC-033) |
| FR-022-AC-30 | For a plain reader-admitted V1 package, a routed item requiring an operation mode, law-definition or member-target view whose accessor returns `NotAdmitted` makes `generate_routed` refuse the whole call as `UnauthenticatedOperationView { request_index, node_id }`, identifying the lowest `request_index` among such routed items regardless of routed-item slice permutation, with no oracle, settlement or harness output. A view-independent integer route over the plain read retains its existing result. The same view-dependent route over the matching source-authenticated V1 package retains its ordinary generated oracle and capability disposition (FR-014-AC-55), including integer division's admitted law profile and quantity conversion's exact oracle and `OperationNotRendered` settlement. | Test (TC-033) |
| FR-022-AC-31 | Each routed scalar harness of FR-022-AC-26 has `ScalarObligationIdentity.requirement_occurrence` equal to its item's `RequirementOccurrence` node, role and ordinal, and the two identities and persisted records differ in that field. The record serializes the occurrence as those three fields, not a hash, digest or text rendering. A harness generated through direct `negotiate_kani_obligations` for `x + 1` over `x: Int[0, 9]` into `Int[0, 10]` has `requirement_occurrence: None`, and its persisted record equals byte for byte the committed golden `tests/fixtures/kani-scalar/direct-increment-record.json`, captured by slice (a) from the generator before the identity fields exist and updated by IR-1022 only in the option vectors: `options` is the proof vector and the new `witnessOptions` is the vector the golden recorded before (FR-015-AC-9). | Test (TC-033) |
| FR-022-AC-32 | A routed item whose guard is a lowerable form (a Boolean parameter reference, or an integer `lt`/`le`/`gt`/`ge`/`eq`/`ne` comparison between bounded-integer parameter references or such a reference and an `i64` literal) generates a harness with that guard's `Statement::Assume`. Otherwise the item settles `unsupported` as `path_guard_not_lowered` naming the guard occurrence, with no harness and its sibling item unaffected, and with reason: `UnsupportedGuardForm` for `x + 1 > 5`; `UnboundedGuardOperand` naming `n` for `n >= 0` over a plain-Integer parameter `n` (which lowers, since the routed profile has `require_bounds: false`); `GuardLiteralNotI64` naming the value for `x < 10^23`; and `GuardRootNotLowered` for a guard root whose accounting record is not `lowered`, for a guard whose closure reaches a node tag outside the routed profile's `supported_tags`, such as a call to a function when `Function` is unsupported and so lowers as `unsupported`. A guard whose node is not a context root in the item's context span refuses the whole call as `RequirementRecord` with `GuardContextMissing` naming the guard. | Test (TC-033) |
| FR-022-AC-33 | For FSL-emitted `if x > 5 then x + 100 else 0` over `x: Int[0, 9]` into `Int[0, 200]`, the guarded `x + 100` item is `Supported` with arguments `[6, 9]` and `[100, 100]`, a `Statement::Assume` of `x > 5`, and a result assertion against `[0, 200]`. The same item with the guard's `holds=false` has arguments `[0, 5]` and `[100, 100]`. For `if x < y then x + 1 else 0` over `x: Int[0, 9]` and `y: Int[0, 9]` into `Int[0, 10]`, a comparison between two parameters, the argument `x` keeps `[0, 9]`, `y` is a guard input over `[0, 9]`, and the harness assumes `x < y`. | Test (TC-033) |
| FR-022-AC-34 | For FSL-emitted `f(x: Int[0, 9]): Int[0, 10] { if x > 20 then x + 100 else 0 }`, the guarded `x + 100` item settles `unsupported` as `path_condition_unsatisfiable` naming the `x > 20` guard occurrence, the parameter `x` and its declared `Integer { minimum: 0, maximum: 9 }`, with no harness; it is not `result_bound_unreachable`. The same `x + 100` into `Int[0, 10]` with an empty path condition still settles `result_bound_unreachable` with reachable `[100, 109]` (FR-015-AC-18). The literal-left guard `20 < x` gives the same outcome. For `f(p: Boolean, x: Int[0, 9]): Int[0, 10] { if p then (if p then 0 else x + 1) else 0 }`, the `x + 1` item settles `path_condition_unsatisfiable` naming the inner `p` guard, the parameter `p` and `Boolean`. | Test (TC-033) |
| FR-022-AC-35 | For a guarded item whose guards are jointly infeasible but not emptied by narrowing (`if x < y then x + 1 else 0` with `x: Int[5, 9]` and `y: Int[0, 4]` into `Int[0, 10]`), `generate_routed_native` (the native integer policy) emits a harness whose `completed` cover follows the guard assumptions, and FR-017 execution under installed Kani reports `CoverUnsatisfied`, not `Verified`. The same harness with the guard `x > y` reports `Verified`. That harness computes on native integers, never drops its meter or outcome, and ends with the one cover read as `let cover_reached: bool = completed;` after `core::mem::forget(meter); core::mem::forget(outcome);`. Ordinary `generate_routed` keeps the general `rt::Integer` route (AD-006) and its unchanged harness tail (the cover read directly from `completed`, nothing forgotten), and has no verdict for this scenario. | Test (TC-033) |
| FR-022-AC-36 | A routed Kani item with a `NotApplicable` selection at a node with no record in `requirement_records` and no requirement keeps its existing result with no guard. A `NotApplicable` item at the FR-022-AC-27 `x + 1` node, whose two records carry the guards `(p, holds=true)` and `(p, holds=false)`, refuses the whole call as `RequirementRecord` with `OccurrenceNotSelected`, both without a requirement and when it carries the `RoutedRequirement` of one of that node's occurrences. Routing the same node with an `OwnResult` selection and its own requirement is accepted and reaches the guard handling of FR-022-AC-27. A check comparing only the requirement's `node_id` with the item's would accept both refused inputs. | Test (TC-033) |
| FR-022-AC-37 | Over the RR-16 input of FR-022-AC-26: an input with a `ScalarSelectionMismatch` at the higher request index and a `RecordMissing` at the lower one refuses as `ScalarSelectionMismatch` naming the higher index; in the FR-022-AC-30 plain-read package, giving the view-independent integer item a requirement with no record, beside the view-dependent item that alone refuses as `UnauthenticatedOperationView`, refuses as `RequirementRecord` (`RecordMissing` for an `OwnResult` selection, `OccurrenceNotSelected` for `NotApplicable`). In one item, a wrong result bound together with a wrong path condition refuses with `ResultBoundMismatch`; an occurrence ordinal changed to the other recorded occurrence's ordinal together with a wrong conversion context refuses with `ApplicationMismatch`, while an ordinal with no record refuses with `RecordMissing`. Per item, in the IR-304 guarded package: `if p then x + m else 0` with a plain-Integer `m` settles `requires_bound`, and `if flag then true else n >= 0` (`n >= 0` under `(flag, holds=false)`) settles `operation_not_rendered`, rather than a guard reason; `j`'s `x + 100`, under `[(x > 20, holds=true), (x + 1 > 5, holds=true)]`, settles `path_guard_not_lowered` rather than `path_condition_unsatisfiable`. | Test (TC-033) |
| FR-022-AC-38 | ~~Retired by IR-304 slice (b): the interim `guard_lowering_not_implemented` settlement of slice (a) no longer exists. Its replacement outcomes are FR-022-AC-27 and FR-022-AC-33.~~ | Inspection |
| FR-022-AC-39 | A routed generation may be persisted only through its owner serialization, within the declared byte, nesting, item, artifact-count, and output-byte limits. Reading requires both the original generation authority and the matching admitted package; it must match the owner's serialized record exactly and restore the retained authority from that owner. The record retains the supplied Kani subject path, unwind and ceilings so a different generation context cannot validate it. Missing or mismatched context, changed record data, unavailable original authority, and limit violations produce typed refusals. Reading from a source distinguishes cancellation and operational I/O errors from malformed or over-limit records and preserves the original source error. JSON fields, identities, or digests alone never recreate authority. | Test (TC-033) |
| FR-022-AC-40 | Construct mixed routes through `RoutedGenerationItem::from_descriptor`. A linked `verus` item with matched context reaches `KindOutput::Verus` with its artifact, original index and backend. Separate process-origin `verus` reaches empty `KindOutput::Process`. Omitting a Verus row, supplying only binding membership or swapping the bound occurrence yields `MissingVerusContext`, `MissingVerusBindings` or `VerusContextMismatch`, respectively, only for that item. Request order and the Kani sibling's output remain stable under routed input permutations, with no negotiation rerun. | Test |
| FR-022-AC-41 | Kani and Verus inputs for one admitted proof job come from the same privately constructed prepared member and retained `UserSourceSnapshot`. Changing the method definition, ordered argument binding, field binding, domain, representation, or source snapshot changes or refuses the prepared result; neither provider performs a second lookup or accepts caller-supplied predicted output. | Test and Inspection |
| FR-022-AC-42 | Preparation returns `Exact` unless a private Codegen constructor validates a current `AgreementRow` for the exact catalog operation and law, positional domains, intermediate and result ranges, representation, refusal semantics, production definition, emitted template, matching proof dependencies and controls. Missing or stale evidence cannot produce `Qualified`; it selects `Exact` or a named refusal. Cost evidence alone never produces `Qualified`. | Test and Inspection |
| FR-022-AC-43 | One job's member identity and ordered inventory are retained through both provider adapters and returned evidence. Before generation publishes an artifact and before either provider launches, FSL independently compares the original obligation's ordered restrictions, expected premises, member inventory and source sites with the emitted-read/site inventory Codegen reports from the checked prepared member. A missing, duplicated, narrowed, reordered or cross-bound member/site, or disagreement in any premise or restriction, refuses before publication and launch. The successful comparison binding is retained with the typed evidence and checked again at settlement. | Test |
| FR-022-AC-44 | A proof job borrows the same admitted shared `ProofBudget` from Contract IR's runner and the Exact `Cancel` through preparation, emission, provider execution and evidence return. Child limits do not exceed caller or remaining parent allowance; no phase renews the deadline or replaces the first-stop authority. A stop preserves its first cause, terminates and accounts for the run, and cannot be overwritten by late success; the Kani and Verus adapters launch no fallback provider. | Test |
| FR-022-AC-45 | An adversarial renderer control that drops an endpoint from an ordered domain, reverses argument positions, omits an expected member/site, changes a precondition into an assumption, or filters an error outcome is refused by FSL's pre-publication comparison. In every case no artifact is published, no Kani/Verus process launches, and no result can be settled; the exact renderer output and mismatch locus remain available for diagnosis. An unchanged renderer passes and retains the comparison binding through settlement. | Test |
| FR-022-AC-46 | PLANNED (IR-1466). A genuine FR-180 finite HP-1 code item covers the full independent invariant-and-effective-precondition product, including admissible unreachable states and nondeterministic outcomes. Complete coverage with a feasible joint premise may prove the one-step code contract. An empty premise settles `KaniVacuousProof`. A relation mutation refutes only when both actual bound calls confirm the candidate observations and jointly reproduce the violation. A changed claimed result or post-state that disagrees with execution settles `ReplayParity`. The model item retains its separate identity and result. | Test (TC-033) |
| FR-022-AC-47 | PLANNED (IR-1467, KG-1). A genuine FR-252 monitor agreement item compares every admitted sequence through the named event horizon and each demanded step and close observation to TemporalTrace. A changed demanded step or closing verdict is exposed by the comparison. An open prefix retains its open verdict, and a finite result retains its exact horizon. | Test (TC-033) |
| FR-022-AC-48 | PLANNED (IR-1467, KG-2). A genuine FR-252 tick arithmetic item checks the exact wrap difference and each buffer capacity under the original rate, gap and burst premises, including simultaneous endpoints. A wrong wrap difference, arithmetic overflow or undersized buffer yields a candidate with the original plan identity and offending observation. | Test (TC-033) |
| FR-022-AC-49 | PLANNED (IR-1467, KG-3). A genuine FR-252 timestamp obligation checks the exact selected clause according to its checked role and named timestamp parameters. When that role owes a body observation, it uses the actual bound function. A timeout threshold mutation is detected under the exact contract. Swapped clauses, untyped observations and wrong bindings cannot support a verdict. Physical timing claims supply no proof obligation. A resource stop preserves its actual setting and first cause. | Test (TC-033) |

## Dependencies

- **Upstream**: [FR-019](./FR-019-capability-settlement.md) settles and
  names the backend kind. [FR-015](../../kani/functional/FR-015-bounded-kani-obligations.md) is
  the Kani generation arm. [FR-014](../../oracle/functional/FR-014-exact-scalar-oracles.md) derives
  the claim map the Kani arm builds. [FR-039](../../core/functional/FR-039-contract-package-consumption.md)
  admits the context span that holds conversion and guard roots.
  [FR-017](../../kani/functional/FR-017-kani-execution-evidence.md) classifies an unsatisfied
  cover. [FR-002](../../strategy/functional/FR-002-tristate-proptest.md) AC-25/26 (IR-815) own the
  canonical occurrence text rendering this requirement does not wait for.
- **Downstream**: [TC-033](../matrix/TC-033-routed-generation.md);
  filament-driver FR-001 step 7, which calls this entry point with
  `Driven::routed` converted to `RoutedGenerationItem`s.

## Out of Scope

- Linked backend kinds other than Kani and the planned Verus slice of
  [FR-059](FR-059-linked-verus-operation-contract.md). The process-provider variant returns
  empty output under FSL ADR-029 PV-4. The
  crate's other generators (FR-002 tri-state harnesses and strategies, FR-008
  to FR-013 bound strategies, and the FR-014, FR-018 and FR-021 oracles) are
  not selected by a backend kind. Callers invoke them directly, and this
  requirement does not route them. A new linked backend kind registers as
  [FR-026](./FR-026-backend-adapter-contract.md) states: a `BackendKind`
  variant, its FR-019 `negotiate_*` arm, its generation arm here, its context
  field and its adapter, and each of these is a compile error until it exists.
- Running a harness, and probing its tool. Those are FR-017 and FR-019.
- Verifying the package's identity against the driver's expected
  `package_id`. That is the IR reader's (E5).
- Path guards beyond the two lowerable forms (arithmetic or calls inside a
  guard, model reads, negation nodes) and narrowing from comparisons between
  two parameters. The former settle `PathGuardNotLowered`; the latter keep
  their declared ranges.
- Replay evaluation of path guards. FR-032 decodes and range-checks guard
  inputs but does not re-evaluate the guards (FR-032-AC-19).

## Open items

1. **Whether FR-019's Kani arm should read the IR form.** FSL ADR-012 §7.2
   step 3 has `negotiate_*` receive the IR form. FR-019's Kani arm reads only
   extent and advertised modes. So a `supported` item can still be refused at
   lowering, and it surfaces here as an FR-015 record. *Recommendation:* keep
   that for this version and file a separate FR-019 ticket. *Blocks:* nothing
   here. The driver reports both the settlement and the generation record.
2. **Renaming `negotiate_kani_obligations`.** It settles no capability, but
   its `negotiate_` prefix reads like an FR-019 settlement point, and FSL
   ADR-012 §5 cites it as one. *Recommendation:* leave the name in this
   ticket. A rename is churn and needs the owner's go-ahead. *Blocks:*
   nothing.
3. **Where the driver gets the Kani context values** (subject path and
   unwind). *Recommendation:* they are driver or command inputs.
   *Blocks:* the filament-driver step 7 wiring, not this crate.

## Rationale (IR-304 decisions)

1. **Guards become assumptions, not oracles.** A path guard restricts which inputs the claim is
   about; it is not a second property to prove. `Statement::Assume` is the renderer's existing
   way to restrict inputs, and `HarnessSpec` already refuses an assumption after the oracle call
   (`AssumeAfterCall`), so a guard cannot be placed where it would mask a failing call. Adding the
   guard to the embedded oracle would change the oracle crate shared by the group and break the
   byte-identity FR-015 requires between an embedded oracle and the crate's function. Only the two closed guard forms are lowered because
   they are exactly the forms CG can evaluate from admitted IR without new operator support:
   Boolean parameters and the six IR-confirmed integer comparisons already catalogued.
   Other forms refuse with `PathGuardNotLowered` rather than dropping the guard, since an
   unguarded harness tests the claim off its path and can fail or refuse for reasons the claim
   does not have. The guard node reaches CG as a context root because FR-039's context span is
   the existing way to bring a non-requested node into the admitted package.
2. **Narrowing is derived from the assumptions.** FR-022-AC-13 asks for one range per operand,
   and the review case asks for `x` in `[6, 9]`. Both hold when narrowing is an interval analysis
   of the assumed guards: each operand still has one range, now intersected with the guard's
   interval. The rule removes only values that falsify an assumed guard, so it drops no execution
   the claim covers. Parameter-to-parameter comparisons are not narrowed, which keeps the rule
   exact and small; their assumption still constrains the proof.
3. **A dead branch is its own outcome.** FSL accepts `if x > 20 then x + 100 else 0` because the
   branch is unreachable. Reporting `result_bound_unreachable` would blame the bound, and a
   harness would pass vacuously. `PathConditionUnsatisfiable` names the empty guard, keeps the
   item visibly unproven under FR-015's closed `unsupported` disposition, and avoids a new
   disposition. It does widen the reason vocabulary under `unsupported`, so FR-015, which owns
   that closed vocabulary, lists `path_guard_not_lowered` and `path_condition_unsatisfiable`
   and points here. The first IR-304 draft left FR-015 untouched to avoid a contradicting row;
   listing the codes there is consistent with it and keeps one owner for the vocabulary. Infeasibility narrowing cannot see is caught by the
   existing `completed` cover, which follows the assumptions, so FR-017 reports `CoverUnsatisfied`.
4. **Interim identity is a typed field.** FR-002-AC-25/26 (IR-815) define canonical text for the
   tri-state proptest harness, not the scalar Kani harness. A typed `requirement_occurrence` gives
   FR-022-AC-26 distinct, comparable identities now. It carries the key itself (repository rule:
   carry identity, no hashes, digests or pins), and it is optional so direct FR-015 callers keep
   their record bytes.
5. **The API extends existing seams.** The record map is package-level and only the Kani arm reads
   it, so it lives on `KaniGenerationContext` rather than as a new `generate_routed` parameter:
   both public entry points keep their signatures, and a missing Kani context is already
   `MissingKindContext`. The item projection uses a builder like `with_scalar_selection` so the
   private-field rule of FR-022-AC-20 holds. `RequirementOccurrence` mirrors the IR
   `ContractOccurrenceKeyV1` field for field because the IR type has no `Ord` or `Serialize`, and
   using the IR vocabulary rather than `fsl_replay::OccurrenceKey` lets CG compare it with the
   authenticated selection directly. The result bound is a `CheckedNodeId` because every other
   node on this path is. Record refusals are a separate whole-call variant, not an extension of
   `ScalarSelectionMismatch`, because they name the occurrence and the field that disagrees; they
   are whole-call because, like a selection mismatch, they mean the driver's handoff is wrong,
   and dropping one request alone would silently change the claim map and oracle crate the group shares.
6. **Only claim facts are carried.** The result bound, conversion context, path condition and
   occurrence change what the claim states. Extent roots, unbounded DomainKeys, owner, labels and
   references feed FR-019's settlement or FSL bookkeeping, which this arm takes as given.
7. **Only an authenticated occurrence binds a record.** FSL writes a guarded record for every
   scalar application occurrence. A `NotApplicable` selection authenticates no occurrence, so CG
   cannot tell which of a node's records applies. Refusing it (`OccurrenceNotSelected`) whenever
   the node has records closes the path to an unguarded harness or a mispaired record; the
   `OwnResult` selection already authenticates the application occurrence for any lowered result
   context other than `IncompleteContext`, including Boolean comparisons whose context is
   `Unnarrowed` or `MissingBound` (`selected_scalar_key`).
8. **One frame for comparisons.** The driver's projection and the selection are V2-frame ids;
   the admitted result bound is a represented V1 id. Translating through
   `original_represented_node` and comparing with `same_source_node` reuses CG's existing
   FR-039 translations, so a valid input cannot be refused for a frame difference.

## Scoped evidence status (IR-1316)

FR-022-AC-1 is backed by analysis of `src/routed/generate.rs`: both
`GenerationContexts::has` and the generation dispatch explicitly match `BackendKind::Kani` and
`BackendKind::Process(_)` with no catch-all. The Process context check returns true and dispatch
constructs empty `KindOutput::Process`. Rust's exhaustiveness check rejects an added enum variant
without a corresponding arm in both matches. This is a compiler-enforced source fact, not backend
execution evidence.

FR-022-AC-20 is backed by analysis of the same module: `RoutedGenerationItem.backend` and `kind`
are private, `request_index` and `node_id` are public, and the public `from_descriptor` constructor
checks descriptor/backend identity before deriving the closed kind. There is no public mutable
backend/kind accessor. Rust field privacy prevents external struct construction or reassignment
of those fields. This is an API/privacy fact; constructor tests alone are not its proof method.

FR-022-AC-26 to AC-34, AC-36 and AC-37 are covered by IR-304 slice (a) and (b) tests, and
FR-022-AC-38 is retired. FR-022-AC-35 is covered by the kani-lane tests `tc_033_native_guarded_harness_*` (run through CG's
`execute_kani_obligation`, with the mutant controls) and the harness-text test
`the_guarded_native_harness_is_thin_and_ends_with_its_cover`; the measured verdicts, steps, times and memory are in
docs/qualification/ir304-kani-guard-native-harness.md. The general `generate_routed` harness for the same
scenario gave no verdict in 30 minutes (docs/qualification/ir304-kani-guard-cover-attempt.md) and is not covered. The harness shape is
also asserted through FR-022-AC-27 and FR-022-AC-33. FR-032-AC-19 is covered (TC-047).
IR-304 added the FSL occurrence requirement-record intake and the missing/wrong-keyed-record
refusals (slice (a)) and lowers ordered branch guards in proof obligations (slice (b)):

- Slice (a), typed record input: `RequirementOccurrence`, `RequirementGuard`,
  `RequirementRecordInput`, `RequirementRecords`, `RoutedRequirement`,
  `RoutedGenerationItem::with_requirement`, `KaniGenerationContext.requirement_records`, the
  `RequirementRecord` refusal with every `RequirementRecordMismatch` variant except
  `GuardContextMissing`, and `UnsupportedObligation::PathGuardNotLowered`. Slice (a) settled
  every guarded item `path_guard_not_lowered` so that it never yielded an unguarded harness.
  Slice (a) also commits the golden `tests/fixtures/kani-scalar/direct-increment-record.json`
  from the unchanged generator. Slice (a) also migrates every existing routed `OwnResult`
  fixture to carry a matching `RoutedRequirement` and `requirement_records`, so the tests that
  back FR-022-AC-23, AC-24, AC-29 and AC-30 keep passing: `src/routed/contract_package_tests.rs`,
  `src/routed/generate.rs`, and `tests/it/routed_generation.rs`, `capability_settlement.rs`,
  `scalar_playback.rs`, `kani_scalar_native_fixture.rs` and `scalar_literal_operands.rs`. It covers FR-022-AC-26, AC-28, AC-36 and AC-37 except its two-guard case.
- Slice (b), guard lowering and identity: guard binding, `Statement::Assume` emission, interval
  narrowing, the other `PathGuardRefusal` variants (`GuardRootNotLowered`,
  `UnsupportedGuardForm`, `UnboundedGuardOperand`, `GuardLiteralNotI64`),
  `PathConditionUnsatisfiable`, `GuardContextMissing`, the `requirement_occurrence`,
  `path_condition` and `guard_inputs` identity fields, and FR-032's guard-input decoding. It
  removes `GuardLoweringNotImplemented` and retires FR-022-AC-38. It covers FR-022-AC-27,
  FR-022-AC-31 to AC-34, the two-guard case of FR-022-AC-37 and FR-032-AC-19, including the two
  IR-304 review cases (FR-022-AC-33 and FR-022-AC-34). FR-022-AC-35 is the native-harness Kani verdict pair, run by the kani-lane tests.

Upstream prerequisites: none for either slice. The FSL record and route-item shapes exist on FSL
`origin/main` (`RequirementRecord`, `PathGuard`, `RequirementItem.path_condition`). TC-033 builds
the typed projection directly from those shapes for its fixtures, so CG adds no FSL dependency.
Guard nodes need no Contract IR change. Reading `CheckedPackageV2::lower` at the locked IR
revision and at IR `origin/main` shows that a root is restricted only by the profile's
`supported_tags`, and the routed profile admits `Value` and `Expression` with
`require_bounds: false` (see "Path conditions in the scalar harness"). IR-815 is not a
prerequisite. The production driver projection (filament-driver FR-001 step 7: projecting the FSL
records, choosing an `OwnResult` selection for every recorded scalar item, and passing guard nodes
as context roots) is a downstream consumer of this API with no ticket yet.
The routed matrix's existing Planned labels for the analysis rows need reconciliation; this
artifact records the scoped analysis conclusions without claiming runtime coverage.
