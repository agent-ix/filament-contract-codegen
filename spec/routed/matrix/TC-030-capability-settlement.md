---
id: TC-030
title: "Verify capability settlement at one negotiation point"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: verifies
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: verifies
  - target: ix://agent-ix/filament-specification/TC-271
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-018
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
  - target: ix://agent-ix/filament-spec-language/ADR-027
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-335
    type: references
---
# TC-030: Verify capability settlement at one negotiation point

The 2026-10-27 IR-348 owner ruling retires the `V1BoundClause` form. Any historical
`V1BoundClause` test in the procedures below is retired with that route and cannot count as
evidence for FR-019-AC-25/26/33. Their surviving typed V2 form, status and refusal cases remain
open; IR-348 updates the live status register and tests with the route deletion.

## Description

Verify that every requested capability claim is settled by exactly one
`negotiate_*` arm over a closed backend kind, that each FR-290 rule settles its
own row, including whole-envelope refusal for a repeated backend identity.

## Test Procedure

For planned FR-019-AC-58, route admitted TP-1 through TP-4, weak and strong
fairness, and SG-1 through SG-3 code fixtures through the shared bounded
product. Check a replayed initial or transition prefix violation, a real
closing lasso, a closed target-free trap and a distinguishing first-hit
path pair. Record the property class and observation profile independently.
Use an open prefix at `k`, a genuine positive path and a single
first-hit path as `BoundReached` controls. Omit an eligible outgoing
alternative, alter a retained edge or continuation state, and remove a
required fairness observation. A mutated closure or loop cannot sustain
the original refutation. Substitute an unrelated model witness or a solver
report for the original native code observation and verify that neither
establishes a code refutation. Admit a genuinely closed finite trace alongside
the open prefix. Remove the required bound or supply a disallowed
property/profile pairing and check refusal before generation. Stop one run
under a caller limit and confirm the original stop. In the same suite,
qualify the independent finite HP-1 operation contract and verify that
its exact proof result and identity survive the one-step wrapper.

For planned FR-019-AC-57, consume two FSL-selected positive cases from
TC-271 NG-28, one finite inductive item selecting Kani where both methods
qualify exhaustively over the same domain, and one eligible Verus-only
inductive item. For each singleton candidate, assert `supported`
from its ordinary Codegen arm while preserving the
backend, original extent, occurrence and request index. A consumer that
changes the candidate, narrows the extent or substitutes an occurrence fails
the control. Retain the generic TC-271 NG-02 ambiguous-backend case when
several candidates remain. Keep the explicit `VersionAdvances` control of
FR-019-AC-56. The zero dispatch for an explicit Kani selection on a Verus-only
item and the single dispatch for each positive case are checked by the FSL
and Driver NG-28 control.

For FR-014-AC-55, use a plain strict V1 read containing a represented
quantity-conversion operation. A routed request that reaches its unauthenticated
member or mode view returns the whole-call
`UnauthenticatedOperationView { request_index, node_id }` before capability
settlement, oracle or harness output; it does not produce the Quantity scalar
row's `OperationNotRendered` result. The same canonical bytes admitted with
the matching V2 source through IR's authenticated handoff reach that row and
settle as `OperationNotRendered`, with the conversion credited by its exact
oracle. A view-independent plain-read integer route retains its existing
settlement. TC-024 covers the division-law and mixed-request controls.

For FR-019-AC-53, use one admitted package with bound driver items at driver
indexes 0 and 2 around an excluded accounting-only position at index 1. Give
the excluded position `lowered` accounting for a Kani-supported form, and put
a context-only root between the first bound item and excluded position. Supply
exactly two FR-331 items and assert two settlements whose outer
`ContractItemSettlement.request_index` and nested
`ItemSettlement.request_index` both equal the driver indexes 0 and 2, not
envelope positions 0 and 1. Assert no settlement or claim for the excluded
position, zero classifier calls and zero Kani preflight reads attributable to
it, using the existing `take_function_preflight_reads` counter for the latter.
Repeat with one and three envelope items to assert the typed
`EnvelopeItemCount` refusal in each case.

For FR-019-AC-49 through AC-52, drive the public negotiation entry with a
source-backed Kani `V2FunctionApplication`. Use an admitted checked source
whose lowered function package selects a dependency: the internal reader's
empty dependency set produces `Refused(MissingImport)`. Compare the returned
`ContractPackageReadRefused` projection with a direct call to that reader on the
same bytes and limits, including `code`, nonempty ordered typed `loci` with exact paths and source regions, `cause`, `locus`, `contract_version`, `document_pointer`, `extension_detail` and `protocol_detail`, with every present and absent optional field. Assert obsolete `path`, `expected` and `actual` are not projection members. Exercise distinct extension and protocol detail refusals.
Assert no settlements or artifact and no `KaniFormRefused` or
`OperationNotRendered`. Repeat with a source-backed package larger than the
internal reader's bounded byte limit so that it returns `Incomplete`; compare
the entire `ContractPackageReadIncomplete` projection, including `limit_kind`,
`limit`, `consumed` and `path`, with the direct reader result. Assert the same
absence of settlements and artifact. Serialize both variants and assert the
documented adjacent-tag wire shape, enum string names, RFC 6901 pointer text,
identity objects, and explicit `null` for absent optional members, without a
debug-string cause. Keep a valid admitted function control that generates a
claim and settles `supported`. Use an admitted function whose exact generator
emits no claim and a structural rejection before the read to assert item-level
`KaniFormRefused { OperationNotRendered }` in both cases. Exercise several
items with mixed `Refused` and `Incomplete` outcomes in both orders and a
preceding valid item to assert that the first failing item in item request
order alone selects the whole-envelope result and no partial settlement or
artifact leaks. On the FR-330 path, instrument the caller read and assert that
only its `Admitted` package reaches CG negotiation, without a second read or
checked-graph fallback; `Refused` and `Incomplete` stop before CG.

Settle generic envelopes whose items exercise each rule in FR-290's stated
order: an absent kind; an unknown kind; an inapplicable declaration family;
an absent extent classification; an unknown
backend; a candidate absent from the registered descriptors; a candidate not advertising the
item's kind; an empty candidate set; two candidates with no named backend; and
exactly one candidate under each row of the advertised-mode table, including an
unbounded extent against a `bounded`-only advertisement both with and without a
finite bound available.

For the planned family precedence control, pair an inapplicable kind with
an absent extent and an invalid candidate. Expect `inapplicable-kind`.
For a linked implementation item, the FSL-side NG-28 control checks that
invalid items stop before Codegen dispatch.

Settle the two-candidate item again under the reverse registration order and
compare the disposition, the cause and the order of the named candidates.

Use the public negotiation API with typed IR forms and one Kani descriptor.
For FR-019-AC-43 and AC-44, build an admitted checked source and its matching
ContractPackage with one `integer.add` node used by two driver positions.
Select distinct `expression` application occurrences and different direct
`numeric.narrow` conversions through typed `OwnResult` selections and
context roots. Settle both against the same Kani advertisement, then change
only one selection. Separately remove `OwnResult`, mispair the application,
substitute a foreign or unrelated conversion, omit its context root, and
mismatch the ContractPackage source identity. Check each typed cause and
absence of artifact. Pair one selection defect with an extent/mode defect,
then with an earlier candidate defect, to establish the stated precedence.
For every FR-019-AC-25 row, construct requests for each named family and
obligation role: Boolean, integer, rational, decimal, IEEE float, text, enum,
quantity, record/tuple equality, function application, precondition,
postcondition and invariant clauses, plus frame obligations represented by
typed V2 `StateFrame` items with `contract` or `frame` roles; also cover state
before/after, bounded collections and bounded graphs. Include the exact
operation identities, type/domain bounds and typed claim references required by
FR-015; do not replace them with display strings. Exercise every supported scalar operation in its family and the
boundary between a valid finite domain and a missing or non-representable
bound. For composite equality, vary record and tuple shape, optional members,
and recursive or over-budget shapes. For functions, exercise supported and
refused result outcomes. For V1 `BoundClause` items, cover its
precondition, postcondition and invariant roles, dependency roles and
Boolean/integer expression forms. V1
`ClauseKind` has no `Frame` variant; `Assertion`, `Case` and `Information`
clauses are not V1 obligation items. Cover frame obligations through typed V2
`StateFrame` items. For state and frame items, cover before and after reads,
granted and forbidden fields, and each typed role. For collections and graphs,
cover bounded and unbounded roots and every admitted finite shape.

Run every typed form selected by an Implemented subpath against a bounded Kani
candidate advertising the required mode and verify `supported`. For each
Planned subpath below, construct the exact tag/form/operation/role selector in
its row, confirm it does not match an Implemented subpath, and use a valid
bounded request. Verify AC-33: settlement is `unsupported`, carries only that
row's exact typed source refusal, and emits no artifact. Never accept
`supported` for a Planned subpath. Against a bounded-only candidate, run an
implemented unbounded form with and without a finite bound and verify
`requires-bound` or the typed unbounded refusal as AC-31 specifies. Run typed
forms outside the complete
V1/V2 set and malformed in-set forms as separate controls; the former settles
`unsupported`, warned, with `unsupported_projection`/`unsupported-requested-capability`
naming its typed form before generation, while the latter keeps its FR-015
validation cause. Verify no refused form emits an artifact or invokes a
generator.

Exercise the V2 clause path separately: use `state`/`state_clause` nodes with
`operation.member.clause` equal to `precondition`, `postcondition` or
`invariant`, and bodies and input domains within FR-015-AC-39 through AC-41.
Compare each with a typed role or body outside the supported V2 subset
(including an operator outside FR-015-AC-40 and AC-41, as listed in AC-42).
Verify typed form identity controls settlement and that V2 cases do not stand
in for any V1 family row.

Run distinct public API controls for an empty candidate set, multiple
candidates with no named backend, and a supported form whose sole candidate
cannot satisfy its extent/mode. The empty set retains its missing-capability
cause, the multiple candidates retain `invalid_capability`/`ambiguous-backend`,
and the mode/extent control follows the advertised-mode rules. With one
candidate, make both the typed form and its extent/mode unsupported and verify
the form refusal settles after candidate/manifest validation but before the
mode/extent refusal. Change only display/debug formatting for an unchanged
typed tag/form and verify its disposition, cause and named form identity do
not change.

For a supported unbounded form on bounded-only Kani, set
`finite_bound_available=true` and verify `requires-bound` without a substituted
bound or artifact. Supply a finite bound in a new bounded request and verify
`supported` retains its exact proof-bound value, domain kind and domain
identity. Settlement itself emits no artifact or Kani outcome.

Submit one envelope whose `capability_vocabulary` is absent and one whose value
is another identity, and inspect which kinds were read.

Enumerate the closed backend kind's variants and assert that settlement
dispatches an arm for each.

For FR-019-AC-45, submit [A, A], [A, B, A], [A(Linked), A(Process)]
and [A, A'] where A' changes another CG descriptor field. In each case,
assert `negotiate_backend_provider` returns only
`EnvelopeRefusal::ManifestRepeatsBackendIdentity { identity: "A" }` through
its existing `Result<Vec<ItemSettlement>, EnvelopeRefusal>` signature, with
no string cause, manifest or digest payload. Reverse the differing cases.

For FR-019-AC-46, submit [B, A, B, A] in multiple orders and assert the
bytewise-first repeated identity A is reported. Submit [A, a] and assert
these case-distinct identities do not trigger this refusal. Pair a repeat
with an invalid contract version, then with a foreign or absent capability
vocabulary; assert `InvalidCapability` wins and no kind is read.

For planned IR-516 arms, use admitted typed items with one registered candidate
at a time. Derive the form, subject class, selected reduction and resolved
memory model from the admitted package; vary only the candidate advertisement
for a paired positive and negative case. Assert the exact disposition, warning
cause, routed backend and the identities required by FR-019, and that each refused
item emits no artifact or engine request. Do not use display text to select an
arm or count a current unregistered backend as implemented support.

1. For AC-34, enumerate EN-1's TP-1 through TP-4, TP-5, SG-1 through SG-3,
   HP-1 model, HP-2, HP-3 and HP-6 forms, under both admitted model and
   protocol subjects where each form admits the subject. Set the corresponding
   advertisement, then remove it. Include HP-1 code and HP-5 as controls that
   cannot turn into EN-1 every-behaviour claims.
2. For AC-35, pair TP-1, TP-2 `on origin`, TP-2 `on each`, TP-3 and TP-4
   with an SMT candidate advertising each form; verify the selected EN-2 or
   EN-3 method is one ADR-018 assigns. Remove the form advertisement and
   verify TP-4 never selects EN-3.
   Check that negotiation emits no terminal verdict.
3. For AC-36, compare a TP-5 whole-refinement item with and without abstract
   fairness. Verify the EN-1 route retains its safety half and the optional
   liveness half. Route the same whole item to an advertising SMT candidate
   for RE-3 refutation, and request an RE-2 `operation-contract` item
   separately for per-step checking. Assert that only the TP-5 item carries
   the whole-refinement identity and that RE-2 cannot settle it. Remove the
   form advertisement for a refusal control.
4. For AC-37, exercise HP-1 model, HP-2, HP-3, HP-4, HP-5 and HP-6 with the
   candidate and subject classes each form permits. Exercise EN-2 and EN-3
   on HP-2 only where its safety shape permits induction. Verify HP-4 and an
   unadvertised form refuse before engine invocation; verify HP-5 takes its
   possible-property route and HP-1 code is a distinct `operation-contract`
   request.
5. For AC-38, route SG-1, SG-2 and SG-3 through EN-1, then submit each to an
   SMT-only candidate. Verify only SG-1 can route to SMT under advertisement.
6. For AC-39, request no reduction, advertised symmetry, advertised POR,
   their selected combination, and an advertised state constraint, comparing
   the selection in each routed request. Compare symmetry-only, POR-only and
   combined obligation identities with the unreduced identity for the same
   claim and assert they differ. Changing only the state constraint leaves
   that claim's obligation identity unchanged but changes its request
   identity; a result for one constraint must not join the other request.
   Remove one advertisement and supply a POR subject without footprints as
   refusal controls. Verify neither control runs unreduced.
7. For AC-40, repeat one otherwise equal request over a weak `parallel` with
   resolved model `tso`, then `ra`. Advertise and then remove that exact
   model. Verify the accepted route carries it and the other route refuses
   without substituting a weaker model. Use a separate `sc` strong-model
   subject as the control; it must not enter the weak-memory branch.
8. For AC-41, use one form valid on both a model and a protocol subject.
   Hold its kind and form advertisements fixed, then route it through an arm
   that discharges only one subject class and an arm that discharges both.
   Compare dispositions and routed subject identities. A protocol acceptance retains its protocol
   transition-system identity.

For planned FR-019-AC-15, inspect the driver projection from each FSL
`Registry::descriptors()` value to CG's descriptor. Build two registries separately, each with
an otherwise equal descriptor, one with `Linked` and one with `Process` origin. Project each,
and confirm identity and advertised pairs
are equal in the CG values while origin alone differs. Verify that a linked
Kani descriptor remains `Linked`, the driver conversion exhaustively matches both FSL origin
variants with no wildcard, no identity or manifest byte test chooses
the origin, and CG has no direct `fsl-route` dependency or new FR-331 origin
wire member. Run this row when IR-633 implements the projection.

For planned FR-019-AC-24, use the FSL FR-335 request for the `+` value-validity
claim in `f using v(s: Set<Int[0,9999]>): Integer pure { size(s) + 1 }`.
Supply the already-classified claim item to CG settlement with: (1) an empty
registry and candidate set; (2) one linked Kani candidate advertising only bounded
`value-validity` with `finite_bound_available=true`; (3) a separate bounded
item requested with `ProofBound::Cardinality{maximum: 8}` against that same
sole candidate; and (4) an added unboundable quantity root with
`finite_bound_available=false` against that bounded-only candidate. Preserve
each item's request index across settlement and routing. Inspect warning
cause, artifact absence and Kani outcome absence for unsupported and
requires-bound items; settlement of the bounded supported item makes no
execution-outcome claim.
FSL TC-845 owns compiling the source into the claim and request fixture;
filament-integration owns a composed source-to-claim, CG and driver execution.

## Expected Results

Each item settles exactly one of `supported`, `requires-bound`, `unsupported`
and `invalid-request`, with the cause FR-290 names for its row and naming the
backend or candidates that row requires.

The unbounded extent against a `bounded`-only advertisement settles
`requires-bound` where a finite bound is available and `unsupported`, warned,
with `unsupported_projection`/`unbounded-extent` where none is; it never
settles `supported`.

The two-candidate item settles `invalid-request` with
`invalid_capability`/`ambiguous-backend`, naming both candidates in candidate
order, identically under both registration orders.

Both malformed-vocabulary envelopes refuse as
`invalid_capability`/`unsupported-version` with no kind read.

Every variant of the closed backend kind has a dispatched arm.

Every second descriptor of one identity, identical or differing and adjacent
or not, refuses the whole CG envelope with
`ManifestRepeatsBackendIdentity { identity }`. The call returns no settlements,
including for an item using another identity.
The bytewise-first repeated identity is reported regardless of manifest
order; case-distinct identities remain distinct, and contract-version or
vocabulary refusal wins before repeat detection or kind reading
(FR-019-AC-45 and FR-019-AC-46).

For FR-019-AC-54 (replacing retired AC-48), a refused read yields only the whole-request
`ContractPackageReadRefused { refusal: ContractPackageRefusalProjection }`.
Its serialized projection equals the reader's public code, nonempty ordered typed loci with path and source region, cause, locus, contract version, document pointer, extension detail, protocol detail and terminal duplicate, with absent optional members represented as `null`; obsolete path, expected and actual projection members are absent. No
settlement or artifact is returned.

For FR-019-AC-49, an incomplete read yields only the whole-request
`ContractPackageReadIncomplete { incomplete: ContractPackageIncompleteProjection }`.
Its serialized projection equals the reader's limit kind, ceiling, consumed
count and path, including a `null` byte-limit path. No settlement or artifact
is returned. Both variants use the documented `code`/`cause` envelope wire
shape, with stable enum string names and no debug-string cause.

For FR-019-AC-50, an admitted exact function that generates a claim retains
its `supported` settlement. For FR-019-AC-51, the first failing request item
determines the whole-envelope variant and projection for either Refused then
Incomplete or Incomplete then Refused; earlier valid items yield no partial
result. For FR-019-AC-52, an admitted function with no generated claim and a
structural rejection before the reader each retain item-level
`KaniFormRefused { OperationNotRendered }`. On the FR-330 production path,
only the caller's `Admitted` package reaches CG; negotiation performs no
re-read or checked-graph fallback.

For AC-34 through AC-41, every positive case uses a validated candidate and
only a form, subject class and modifier its arm discharges. After candidate
validation, a missing form or modifier advertisement, an excluded form, a
selected reduction without a capable candidate, a POR
subject without footprints, and a resolved memory model the candidate does not
advertise each settle `unsupported`, warned, with
`unsupported_projection`/`unsupported-requested-capability`, emit no artifact
and start no engine. The accepted route preserves its typed form, subject,
reduction and memory model, with symmetry and POR in obligation identity and
state constraint in request identity only. No per-step refinement result replaces the whole
TP-5 result, SG-2/SG-3 never reach SMT, and the protocol subject remains a
protocol transition system. These are planned cases, not current support
claims.

For the kind-advertisement control, distinguish an empty candidate set from a
supplied candidate lacking the item's kind. The empty set settles `unsupported`
under the existing candidate table; the supplied inconsistent candidate
settles `invalid-request` with `invalid_capability`/`inconsistent-candidates`
before a model-checking arm runs. Neither produces an artifact.

Under FR-019-AC-25 through AC-33, every Implemented typed subpath has a valid
bounded case that settles `supported` under the required advertisement. For
each Planned typed selector, the result is `unsupported` with exactly the
single cause in that selector's status-register row; no family-level result
substitutes for checking the exact selector, and no Planned selector settles
`supported` until its renderer is implemented. In particular, the negated
StateFrame contract selector returns `ConditionNotSupported`, while the
all-fields-granted StateFrame frame selector returns `NothingForbidden`; each
is wrapped in `StateFrameRefused` and neither changes the other role's result.
The typed out-of-set controls refuse before generation. V2 clause forms
defined by FR-015-AC-38 through AC-42 are separately admitted or refused
deterministically. A form refusal names the typed form and precedes extent/mode
settlement after candidate validation. Empty, ambiguous and mode/extent cases
retain their own outcomes. Display/debug formatting does not affect form
settlement. An unbounded `requires-bound` item receives no substituted bound,
while a new bounded request retains the exact caller-supplied proof-bound value
and domain identity and settles `supported`.

Under FR-019-AC-15, the driver preserves the FSL registry origin as a typed
CG value without altering identity or advertised pairs; the CG crate boundary
and FR-331 wire remain as specified.

The planned collection controls settle respectively `unsupported`, warned with
`value-validity` and no artifact or Kani outcome; `requires-bound`, without a
substituted bound, artifact or Kani outcome; `supported` for the independently
indexed bounded request on that same sole candidate, with any later result
joining only the bounded request's index and no Kani execution outcome implied
by settlement; and `unsupported`, warned with
`unsupported_projection`/`unbounded-extent`, without an artifact or Kani
outcome. The unbounded item's disposition is unchanged by the bounded request.
Passing generic mode-table controls alone does not complete this collection case.

## FR-019-AC-25 implementation status

The V1 `BoundClause` path derives the obligation role from `ClauseKind`:
`Precondition`, `Postcondition` and `Invariant` map to obligation roles;
`Assertion`, `Case` and `Information` map to `ClauseKindNotObligation`. V1
`ClauseKind` has no `Frame` variant, so there is no V1 `BoundClause` frame
selector. Frame obligations in this test use typed V2 `StateFrame` items and
their `contract` or `frame` roles. The status register describes typed
subpaths against the complete normative set in FR-019-AC-25. A Planned
subpath is disjoint from every Implemented subpath; its selector and one
current refusal cause are explicit. A subset marked Implemented does not
reduce AC-25's scope.

| Typed form subpath selector | STATUS | Implemented subset or planned owner | Exact current refusal cause for this subpath |
|---|---|---|---|
| V1 `BoundClause`, Boolean clause root, Boolean/bounded-integer dependencies, supported connectives/comparisons | Implemented | FR-015-AC-14, AC-20 and AC-21. | — |
| V1 `BoundClause`, precondition/postcondition/invariant, Boolean root with a rational, decimal, IEEE-float, text, enum or quantity dependency, and zero definedness obligations | Planned (IR-269) | Remaining V1 scalar clause domains that reach Boolean oracle lowering. | `ClauseLowering { generation_code: UnsupportedDependency }` (`lower_clause` maps `typed_dependency_parameters`' diagnostic after the zero-obligations check). |
| V2 `expression` claim, `OperationProvenance::IrConfirmed`, identity `filament.op.integer.add`, `.sub`, `.mul` or `.negate`, valid `i64` bounds | Implemented | `scalar::lower_scalar_claim`. | — |
| Boolean scalar `expression` claim, IR-confirmed generated claim, operation identity other than the four implemented integer identities above | Planned (IR-269) | Remaining typed Boolean scalar operations. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Integer scalar `expression` claim, IR-confirmed generated claim, operation identity other than the four implemented integer identities above | Planned (IR-269) | Remaining typed integer operations. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Rational scalar `expression` claim, IR-confirmed generated claim | Planned (IR-269) | Rational scalar operation forms. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Decimal scalar `expression` claim, IR-confirmed generated claim | Planned (IR-269) | Decimal scalar operation forms; the arithmetic, rounding and ordering operations are planned under FR-051 (conditional on the filament-exact decimal carrier, IR-1444), which supersedes this row for them only when delivered. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| IEEE-float scalar `expression` claim, IR-confirmed generated claim | Planned (IR-269) | IEEE-float scalar operation forms; the three comparisons and `float32`/`float64` `add`, `sub`, `mul` and `div` are planned under FR-053 (conditional on the filament-exact float carrier, IR-1446; `sqrt` and `fma` derive under the delivered FR-014 derivation of IR-1502), which supersedes this row for them only when delivered. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Text scalar `expression` claim, IR-confirmed generated claim | Planned (IR-269) | Text scalar operation forms; the six comparisons are planned under FR-052 (conditional on the filament-exact text carrier, IR-1445, a non-metered `Text` constructor, IR-1499, and for normalizing profiles a payload-byte bound, IR-1500, and a loop-free normalization, IR-1501), which supersedes this row for them only when delivered. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Enum scalar `expression` claim, IR-confirmed generated claim | Planned (IR-269) | Enum scalar operation forms. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Quantity scalar `expression` claim, IR-confirmed generated claim, including identity `filament.op.quantity.convert`, read through source-authenticated V1 handoff | Planned (IR-269) | Quantity scalar operation forms; the conversion's settlement is FR-014-AC-51; non-conversion operations are planned under FR-050 (conditional on IR-1443; operands are conversions of carried-quantity leaves, IR-1497), which supersedes this row for them only when delivered. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Record/tuple equality claim with a derivable IR-confirmed operation and bounded shadow shape | Planned (IR-264, IR-241) | FR-015-AC-69 through AC-76. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer` for the non-integer renderer). |
| Record/tuple equality claim whose derivation returns `ExactScalarRefusal::NoDerivableClaim` | Planned (IR-264, IR-241) | Refusal subpath for composite equality. | `NoDerivableClaim` (`classify_claim`). |
| Integer scalar function application with FR-015-AC-37's operation/result contract | Implemented | FR-015-AC-37. | — |
| Function claim with IR-confirmed generated operation identity outside the four `ScalarOperation` identities above | Planned (IR-269) | Remaining function families. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| V1 `BoundClause` with one or more expression definedness obligations, regardless of operand type | Planned (IR-269) | Definedness-bearing V1 clause forms. | `DefinednessNotEncoded { obligations }` (`lower_clause` checks this first and reports the exact obligation count). |
| V2 `state`/`state_clause` claim sent through the scalar-claim path and refused by exact-scalar lowering as unsupported node family | Planned (IR-489) | V2 contract clause claim. | `NoFiniteEncoding` (`classify_claim` maps `ExactScalarRefusal::Unsupported`). |
| V2 `StateFrame` contract role for a `postcondition` whose Boolean condition is a negation of a supported pre/post integer comparison | Planned (IR-269) | Negated state-clause comparison form; FR-015-AC-63 names this refusal shape. | `StateFrameRefused { ConditionNotSupported }` (`generate_state_frame_role`, FR-015-AC-63). |
| V2 `StateFrame` frame role for a `postcondition` whose frame grants every state field | Planned (IR-269) | All-fields-granted frame form; FR-015-AC-63 and AC-68 name this refusal shape. | `StateFrameRefused { NothingForbidden }` (`generate_state_frame_role`, FR-015-AC-63 and AC-68). |
| Collection/graph claim whose IR-confirmed generated operation identity has no `ScalarOperation` renderer | Planned (IR-269) | Bounded collection and graph operations outside the integer renderer. | `OperationNotRendered` (`classify_claim` maps `ScalarLoweringRefusal::NoRenderer`). |
| Collection/graph claim node refused by exact-scalar lowering as an unsupported node family | Planned (IR-269) | No-finite-encoding subpath for collection/graph nodes. | `NoFiniteEncoding` (`classify_claim` maps `ExactScalarRefusal::Unsupported`). |

For FR-019-AC-55, admit the checked package of `function Small using v(n: Int[0, 9]): Boolean pure { n <= 9 }`
under the routed lowering profile and settle three items through the public negotiation
entry: the body root as `V2ValueClause` at its `claim` or `declaration` occurrence (`supported`); the same node as `V2ScalarClaim` (`ScalarResultMissing`, no scalar result selection,
unchanged); and the same node as `V2ValueClause` at an `expression` occurrence
(`ValueClauseOccurrenceMismatch`). Then settle an absent node, a non-`expression` node and a
non-Boolean function root, each with its own typed refusal.

Generate value-clause proofs through the typed Codegen entry for `n + 1 > n` and `n + 1 < 256`
over `n: Int[0, 255]`. Run installed Kani to verify the first and refute the second with concrete
playback at `n = 255`. Check that declared parameters are drawn in order even if unused, that an
authored zero-divisor branch returns its Boolean result, and that empty and unsupported domains
produce typed refusals with no harness. Check that proof scope records the inclusive ranges and
identifies the checked expression as the subject, with no Rust implementation call.

Settle a guarded, checked `convert<Int[0,9]>(n)` inside a Boolean value clause and exercise the
typed generation entry for that clause. Both report `V2ClauseOperatorNotSupported` with
`filament.op.numeric.narrow` because the operand is a parameter. Settle two distinct clauses from
one package with the caller budget funded for one package lookup. Both items settle with the
shared lookup, and a tighter budget stops the second item with its exact typed denial.
