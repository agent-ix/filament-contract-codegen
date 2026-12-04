---
id: FR-039
title: "Consume one admitted ContractPackage for production decisions"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-330
    type: references
  - target: ix://agent-ix/filament-specification/FR-322
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-035
    type: references
  - target: ix://agent-ix/filament-driver/FR-001
    type: references
  - target: ix://agent-ix/filament-driver/FR-010
    type: references
---
# FR-039: Consume one admitted ContractPackage for production decisions

## Description

When the driver submits a complete-V1 request for production negotiation or
generation, this generator SHALL base every decision about its selected IR
meaning on the one admitted FSpec FR-330 `ContractPackage` emitted for that
request. Contract IR owns its lowering and sole strict reader; CG consumes the
typed admitted value and does not define another package schema or reader.

This requirement governs the production oracle and Kani paths, including the
[FR-019](../../routed/functional/FR-019-capability-settlement.md) settlement
and [FR-022](../../routed/functional/FR-022-routed-generation.md) generation
arms. A caller-supplied subject path, unwind or backend descriptor remains a
CG input for the purpose its own requirement defines; it is never a substitute
for package meaning or a source of native bounds.

## Inputs

- One `ContractPackageV1` admitted by Contract IR's FR-330 reader or returned
  as the `wire()` value of a successful Contract IR lowering call. The driver
  supplies the exact admitted selected dependency packages required by the
  source lock to that reader. The package holds its explicit lowering profile,
  key-ordered semantic graph, ordered typed feature accounting, total source
  map and structural package name plus immutable lock identity.
- Requested items identified by their source-owned V2 `CheckedNodeId` and request
  index, plus the existing FR-019 routing envelope and backend descriptors.
  The package's `feature_accounting` order is the lowering call's request
  order. The driver supplies that full order with each root typed as a driver
  item, an excluded accounting-only position, or a context-only root. A **bound
  driver item** is a `DriverItem` position with its own FR-331 envelope item,
  settlement and possible generated artifact. An **excluded accounting-only
  position** has its own accounting record and driver index but is not a
  `DriverItem`. Driver request indexes count bound driver items and excluded
  positions; context-only roots have accounting but no independent settlement
  or artifact. An excluded position retains its requested node ID and driver index but has no envelope
  item, negotiation, routing, generated claim or artifact.
  Repeated requested IDs remain distinct positions, including when context
  roots are interleaved.
- CG-owned generation context and customer subject inputs required by the
  chosen backend arm. These inputs do not alter the admitted package.

## Outputs

- One production decision for each bound driver item, retaining its exact
  requested node ID and source occurrences: a supported routing/generation
  result, a typed CG refusal derived from its package accounting record, or
  the existing backend-specific refusal after a `lowered` record.
- No generated artifact for a request whose accounting disposition is not
  `lowered`, or whose represented meaning the selected backend cannot encode.
- A whole-request refusal with no artifact if the FR-330 reader refuses or
  stops incomplete before CG receives an admitted package.
- For each generated scalar, composite equality or exact function item, a
  public claim identified by the admitted FR-330 package's structural name
  and complete lock together with the original requested V2 `CheckedNodeId`.

## Behavior

- CG SHALL inspect the admitted package's seven-member
  `feature_accounting` vocabulary as a closed typed enum. It SHALL match a
  record to every root in the full lowering order by both accounting position
  and source-bound structural key, then map each bound driver item to its own accounting
  position.
  CG SHALL bind the owning reader-admitted V2 source to the admitted V1
  `package.source` before comparing keys: the V2 source's exact top-level name and
  complete lock SHALL equal the V1 source name and complete lock. An explicit
  Contract IR authenticated source handoff that verifies both equalities
  satisfies this binding. A name or lock mismatch SHALL cause a typed
  whole-request refusal before any artifact, even when a request and accounting
  entry resolve to the same structural key; key resolution alone does not
  authenticate source provenance.
  For a V2 request CG SHALL obtain that key from the owning admitted
  `CheckedPackageV2` through `ContractSourceKeyV1::from_v2_request(source,
  request)`; for the corresponding V1 accounting entry it SHALL use the
  admitted package's `source_key_at` resolution of the referenced `source_keys`
  entry. It SHALL compare their `structural_key()` values, not raw indexed
  `CheckedNodeId` values from the separate V2 graph and V1 source frames.
  A key that cannot be resolved in its owning frame or has unequal structural
  value SHALL cause a typed whole-request correspondence refusal before an
  artifact. CG SHALL preserve duplicate requests and refuse a missing, extra or mismatched
  record, including an excluded or context-only record, before generating an artifact. A
  context-only record SHALL NOT be counted as a bound driver item or substituted
  for one. For a `lowered` bound driver item record, CG SHALL read
  its root and reached closure from `semantic_graph` by typed key. It SHALL
  never infer a success from a missing record or substitute a graph node for a
  refused item.
- CG SHALL map an excluded accounting-only position to its exact admitted
  `feature_accounting` position and source-bound structural key, advance the driver request index
  over it, and consume no FR-331 envelope item for it. CG SHALL NOT negotiate,
  route, generate or emit a claim for that position, regardless of its admitted
  accounting disposition. CG SHALL retain the original driver indexes of later
  bound driver items; CG SHALL advance neither driver nor envelope item indexes
  for context-only roots. CG SHALL end the preceding bound driver item's
  contiguous context span at an excluded position and SHALL assign no context
  span to that excluded position. CG SHALL refuse a context-only root directly
  after an excluded position and before the next bound driver item as an orphan
  with a typed whole-request correspondence refusal. CG SHALL NOT associate
  that root with the excluded position or the earlier bound driver item. CG SHALL
  refuse a missing, extra or mismatched excluded accounting record as a typed
  whole-request correspondence refusal before generating any artifact.
- CG SHALL preserve `unsupported`, `requires_bound`, `invalid_input`,
  `failed`, `invalid_body` and `body_incomplete` as distinguishable typed
  causes. It SHALL retain each record's exact payload, requested identity and
  the `source_map.requested_items` and `source_map.refusals` occurrences the
  admitted package gives it. An absent requested key retains an empty
  occurrence list and its exact identity; CG SHALL NOT invent a source region.
  CG SHALL NOT convert a package refusal to backend support.
- CG SHALL settle and generate each `lowered` bound driver item from its represented typed
  node, type, operation, bounds, clause or function and reached local
  dependencies in that same package. It SHALL use the package's exact source
  lock, selected profile and structural source package name when forming an artifact or proof claim.
  The original `CheckedPackageV2` graph, a separate
  `CompleteLoweringResultV2.records` slice, display text and reconstructed
  body shape SHALL NOT decide the same item's capability, bounds, source
  location or generated expression.
- In each public `GeneratedScalarClaim`, `GeneratedCompositeEqualityClaim` and
  `GeneratedExactFunctionClaim`, CG SHALL serialize `contract_package_identity`
  as the exact admitted FR-330 `package.source` structural identity (source
  package `name` plus complete immutable `lock`) and `node_id` as the exact
  original requested V2 `CheckedNodeId`, including its V2 graph-local indexes.
  The source-bound structural key is used to match V1 accounting and SHALL NOT
  become a second public claim identity or replace the requested `node_id`.
  The pair identifies the claim; request index distinguishes
  repeated positions in the surrounding decision, not the claim's semantic
  identity. CG SHALL retire the generated claim's `ir_id` member, including its
  serialized `ir_id` key: FR-330 supplies no per-node IR semantic identity.
  The containing claim-map entry SHALL retain that same requested V2 `node_id`, and
  existing generated-claim source correspondence, semantic type, operation or
  descriptor, schedule, origin and checked bounds SHALL retain their admitted
  or request-defined provenance. The existing `package_id` provenance on
  equality and function claims SHALL remain the originating checked-package
  structural identity, distinct from `contract_package_identity`; the scalar claim SHALL
  expose that same originating `package_id`. In all three generated claims,
  `claims`, `bounds` and `dependencies` SHALL serialize as typed
  `CheckedNodeId` lists. Generated scalar claims SHALL retain `checked_bounds`,
  while their containing `ExactScalarClaim` SHALL retain `operation`
  provenance. Equality claims SHALL retain `descriptor`,
  `declaration_keys`, `declaration_runtime_keys` and `schedule`; function
  claims SHALL retain `function`, `function_origin` and `declaration_keys`.
  `semantic_type` and `source_map` SHALL remain present in each family, with
  source correspondence taken from the admitted package. CG SHALL NOT derive
  a replacement per-node identity by lowering again or hashing a wire fragment.
- When forming generated scalar, equality and function claims, CG SHALL obtain
  reached claim, bound and dependency keys, and any declaration closure based
  on them, from Contract IR's authoritative traversal of the admitted FR-330
  graph (IR-766). For an admitted `lowered` item, that traversal is total over
  its required root, bounds and selected dependencies under Contract IR's
  FR-035 admission contract. CG SHALL retain its exact typed keys and each
  existing claim-family ordering and field semantics. An unresolved required
  reference SHALL NOT reach CG as an admitted `lowered` item: Contract IR's
  typed item accounting or strict reader owns its refusal. A reader refusal
  or incomplete result remains the whole-request outcome described above.
  CG SHALL NOT reconstruct a checked graph or perform a second lowering to
  fill missing keys.
- CG SHALL preserve independent sibling positions. CG SHALL NOT drop or change
  a representable sibling because another item's typed refusal. If Contract IR reports
  the package byte ceiling and `wire()` is absent, CG SHALL treat the whole
  call as refused and generate no sibling artifact, consistent with every
  record's `failed` disposition.
- For a scalar expression item, the driver SHALL supply the exact FSL-checked
  application occurrence and optional conversion occurrence described by
  Contract IR FR-049. The lowering request SHALL place each selected conversion
  as a context-only root in that bound driver item's contiguous context span,
  before the next bound driver item or excluded position. CG SHALL match the
  full root sequence and each root key to
  admitted accounting, check the selected occurrence keys and context-root
  association, and read the result bound only through the admitted FR-049
  `result_context` view. Two driver items sharing one expression key but
  selecting different occurrence/context pairs remain distinct; repeating the
  same pair retains the scalar duplicate refusal. A scalar item without an
  applicable result selection receives typed `IncompleteContext`. CG SHALL NOT
  infer a conversion by scanning consumers or compare source-region overlap:
  valid application and conversion regions may differ. The FSL driver owns the
  per-item pair; FR-330 alone cannot detect a swap between two represented
  direct narrows without an admitted binding witness.
- CG SHALL accept a `dependency_reference` only through the already admitted
  FR-330 package whose reader validated the source lock's selected dependency
  identity and `package_id`. CG SHALL retain the selected dependency key and
  exact target node identity; it SHALL NOT resolve the reference through an
  identically keyed local node, an unselected dependency or a display name.
  A dependency target outside a backend's representable family SHALL receive
  that backend's typed refusal without replacing its meaning.
- CG SHALL consume an admitted FR-322 `protocol` node with
  `semantic_form: "protocol_reference"` as the sole protocol-target carrier in
  the one FR-330 `semantic_graph.nodes` collection. CG SHALL select its target
  by the exact local typed key in `body.target`, whose sole dependency and
  `semantic_type` match the target under FR-322-AC-66. The selected dependency
  packages SHALL NOT supply a missing local protocol target, even when one
  contains the same key. CG SHALL NOT derive a target from a display name,
  generic reference in another node, or separate protocol collection. A
  backend unable to represent the admitted protocol form SHALL return its
  typed refusal with the requested identity and source occurrences and emit
  no artifact. FR-322's reader owns absent, wrong-tag and type-mismatched
  target refusals before CG consumes the package.
- CG SHALL pass malformed, noncanonical, wrong-version, mismatched-identity,
  incomplete-source-map and stale-selected-dependency inputs through Contract
  IR's single FR-330 reader. A `Refused` or `Incomplete` reader outcome SHALL
  terminate the request before negotiation or generation; CG SHALL preserve
  its typed code/cause, pointer or locus and measured limit details rather
  than parsing the wire, repairing it or falling back to the original graph.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-039-AC-1 | Each of two genuine FSL-admitted source graphs with a different clause or pure-function operation lowers through IR to its own admitted FR-330 package. CG's production settlement and generation use each package's typed graph and accounting for its exact request index and node ID; supplying the two packages with each one's corresponding node ID at the same request position changes the generated bytes to reflect the represented operation while backend and generation context stay fixed. If the production API still accepts an original checked graph, holding that legacy input fixed across the two calls does not prevent the package-driven byte change; if it no longer accepts one, its signature and call path have no original-graph fallback. Independently changing an admitted accounting disposition changes the item's decision and cannot replace the lowered-operation byte control. | Test |
| FR-039-AC-2 | A mixed request with a representable clause or function and an independent `unsupported`, `requires_bound` or `invalid_input` sibling retains one typed decision per bound driver item, including duplicate requested IDs, and emits only the representable sibling's artifact. An interleaved context-only root retains its own exact accounting position and key without creating a driver decision. For two FSL scalar items sharing one expression key but selecting different checked application/conversion pairs, CG retains each pair's own admitted FR-049 result bound; a conversion outside its driver's contiguous context span yields typed `IncompleteContext`, while repeating one pair retains `DuplicateRequest`. An IR accounting refusal retains its exact record payload and available source occurrences; a backend refusal after a `lowered` record retains that requested identity, the admitted `lowered` accounting disposition and available source occurrences, with its own distinguishable typed cause. A CG scalar `RequiresBound` refusal after `lowered` is not relabelled as an IR `requires_bound` record. An absent ID has no fabricated region. | Test |
| FR-039-AC-3 | A selected dependency function reference resolves only through the reader-validated selected package identity and target key. A missing, wrong-identity or stale selected dependency refuses before CG; an identically keyed local node or extra unselected dependency cannot redirect generation. | Test |
| FR-039-AC-4 | For a genuinely admitted FR-330 package, CG binds a `protocol`/`protocol_reference` carrier's exact `body.target` to the local `protocol` node, retaining its typed key, requested identity and source occurrences; changing that local target and recomputing the admitted carrier and package identities changes the selected target and package identity. A matching key only in a selected dependency does not bind locally. An absent local target, a present non-`protocol` target and a target with unequal `semantic_type` are refused by the FR-322 reader before CG with the respective `missing_declaration`/`missing-name` or `ill_typed`/`operator-ineligible` cause at `/body/target`; no artifact is emitted. An ordinary local reference or display text does not supply protocol-target binding. A backend that cannot encode an admitted protocol form returns its typed refusal and no artifact. | Test |
| FR-039-AC-5 | A malformed or noncanonical FR-330 wire, wrong version, invalid accounting/source map, stale semantic identity or incomplete reader result reaches no CG consumer and emits no artifact. CG preserves the reader's typed refusal or limit result and performs no second parse or checked-graph fallback. | Analysis |
| FR-039-AC-6 | An item whose admitted package accounting is `failed`, `invalid_body` or `body_incomplete`, or whose `lowered` form is unrepresentable by the selected backend, emits no artifact and retains a distinct typed cause; the package byte-ceiling case emits no artifact for any sibling. | Test |
| FR-039-AC-7 | RETIRED, replaced by FR-039-AC-11; the former `ContractPackageV1.identity()` and digest-shaped source assumption is obsolete and earns no implementation credit. | Inspection |
| FR-039-AC-8 | For each admitted `lowered` bound driver item, Contract IR's authoritative traversal is total over the required root, bounds and selected dependencies, and the generated claim's reached claim, bound and dependency keys and dependent declaration closure equal its output. An unresolved required reference cannot reach CG as an admitted `lowered` item: Contract IR records a typed item refusal or its strict reader refuses the package; a refused or incomplete reader result yields no item claim or artifact. Inspection finds no per-node ID from a second lowering or wire-fragment hash. | Test |
| FR-039-AC-9 | Before matching positions, CG verifies that the owning reader-admitted V2 source's exact top-level name and complete lock equal the admitted V1 `package.source` name and complete lock, either directly or through Contract IR's explicit authenticated source handoff. A wrong-name or wrong-lock source refuses the whole request before any artifact even when its requested key resolves to the same structural key as V1 accounting. For a matching source, CG matches a bound driver item, an excluded accounting-only position and another bound driver item to `feature_accounting` by position and equal source-bound structural keys resolved from the V2 source and admitted V1 source frame; unequal raw graph-local indexes alone do not refuse. The excluded position keeps its driver index but has no claim or generated artifact, and the following bound item keeps its original driver index. An interleaved context-only root has accounting but advances neither driver nor envelope item indexes. Removing the excluded position, adding an extra one, changing its resolved source key or supplying an unresolvable key causes a typed whole-request correspondence refusal before any artifact. | Test |
| FR-039-AC-10 | Given a bound driver item followed by an excluded accounting-only position, a selected conversion context root outside the preceding item's contiguous span yields typed `IncompleteContext` for that item when the complete root sequence is otherwise valid. A context-only root directly after the excluded position and before the next bound driver item is orphaned and causes a typed whole-request correspondence refusal before any artifact, even when its accounting position and source-bound structural key match. A conversion root immediately before the excluded position remains in the preceding item's span. | Test |
| FR-039-AC-11 | Generated scalar, composite equality and exact function claims each serialize `contract_package_identity` equal to the admitted FR-330 `package.source` structural package name plus complete lock, replacing the removed `ContractPackageV1.identity()` accessor, and `node_id` equal to the original requested V2 `CheckedNodeId`, including graph-local indexes; their containing claim-map entries use that same `node_id`, with no generated-claim `ir_id` key or second public V1 node identity. CG matches the request to V1 accounting through equal source-bound structural keys resolved by `ContractSourceKeyV1::from_v2_request(source, request)` and `ContractPackageV1::source_key_at`, even when raw V2 and V1 indexes differ. Each claim retains exact `semantic_type`, admitted `source_map`, family-specific provenance, and `package_id` denoting the originating checked package; each serializes typed `claims`, `bounds` and `dependencies`. The same requested node in two genuinely admitted source packages with the same name but different locks has a different claim identity; different requested nodes in one admitted source package also differ. A different package name requires a correspondingly different requested node ID and also changes the pair. A body-only change under the same source-bound structural identity is still checked against the admitted body. A downstream consumer joins a claim to its admitted meaning by the pair and uses request index only to distinguish repeated positions. | Test |
| FR-039-AC-12 | CG's routed lowering profile lists the `temporal` and `model` node tags (a temporal clause's `over` subject is a model-typed node, so the clause lowers only when both are listed), so a requested temporal clause whose clock is an event-position clock lowers to a `lowered` accounting record rather than an `unsupported` record with `node_tag: "temporal"`. A bound driver item naming that clause is then negotiated by FSpec FR-290 and FR-331 over its candidates: a candidate advertising `temporal-satisfaction` and the item's dynamics settles it `supported`, and a candidate that does not settles a typed per-item `unsupported` or `invalid_request` disposition. No such item settles by the pre-negotiation refusal of a strict checked package item. A lowered temporal item that a selected provider path cannot generate yields a typed per-item refusal and no artifact, never a panic. Listing `model` also changes other items: a routed item whose reached closure contains a `model` node (a model-typed operand, an enum `variant_type` operand or a state-frame claim) used to settle in IR accounting as `unsupported` with `node_tag: "model"` and now settles as `lowered`. That item then receives the generator's or backend's own per-item disposition (for example a scalar `BlockedOnUpstream` or `OperandTypeMismatch` refusal, or a Kani `BlockedOnUpstream` refusal), and an enum scalar item that the generator can render now generates instead of refusing. An item of any other tag, such as a sibling scalar, equality or exact-function item, keeps its disposition. A directly requested temporal formula or fairness root, which this profile now lowers, still settles as the generator's `Unsupported` refusal with `node_tag: "temporal"` (FR-021-AC-33). | Test |

### Shared structural conversion

CG SHALL convert structural `CheckedNodeId` values through
`fsl_replay::structural_key`, without a second segment-conversion algorithm.
Existing caller refusals and diagnostic labels SHALL remain unchanged.
Document and node-held references SHALL still be resolved by their owning
package before structural conversion; this rule admits no new segment form.

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-039-AC-12 | Through diagnostic node labeling and recorded-composite operand reconstruction, Name and nested Node segments preserve every package, path segment and ordinal. An Index, Operand or Dependency segment, directly or inside a Node segment, gives no structural key. A diagnostic keeps `<package>:[invalid path]:<ordinal>` on refusal; a recorded composite keeps `cg_composite_declaration_key` with that declaration's key as context. These consumers use `fsl_replay::structural_key`; CG contains no second structural segment converter, and its typed-node source renderer is unchanged. | Test and Inspection |

## Verification

### Reader-refusal analysis

Analysis checks the CG type boundary in `src/routed/capability.rs`
(`negotiate_contract_package`), `src/routed/generate.rs` (`generate_routed`),
`src/oracle/equality/mod.rs` (`generate_composite_equality_oracles`) and
`src/oracle/function/mod.rs` (`generate_exact_function_oracles`): each public
package parameter is `&ContractPackageV1`. The crate-internal scalar consumers
`generate_contract_scalar_oracles` and `preflight_contract_scalar_claim` in
`src/oracle/scalar/mod.rs`, and `classify_scalar_form` and `classify_node` in
`src/kani/generate/negotiate.rs`, also take `&ContractPackageV1`.
`src/core/contract_package.rs` constructs `PackageItems` from
`&ContractPackageV1`. A source search of CG production APIs checks that none
constructs `ContractPackageV1` from raw wire bytes or admits `Refused` or
`Incomplete` as a package. This establishes the admitted-package type boundary;
no CG path admits a package without Contract IR's reader or lowerer.

The previously recorded internal preflight result-preservation deviation is closed
by FR-019-AC-49 through FR-019-AC-52 and TC-030. The source-backed
`checked_integer_function_application_is_supported` path now returns the
reader's `Refused` or `Incomplete` outcome to routed negotiation, which emits
a CG-owned typed whole-envelope projection. A successful read retains its
supported or genuine backend-refusal decision. TC-030 tests compare both
projections with direct Contract IR reads and assert first-failing-item order.
This internal preflight re-lowers a `CheckedPackageV2` for the V2 function arm;
it is distinct from FR-330 consumption. On the FR-330 production path, only
the caller's `Admitted` package reaches CG's typed `&ContractPackageV1`
consumer; CG performs no second read or checked-graph fallback there.
TC-030 counts internal function-reader calls during admitted-package settlement
and asserts that this path makes none.
FR-039-AC-5 Analysis remains partial pending the full production-consumer
audit and the Contract IR owner-evidence gap tracked by IR-893.

Contract IR owner evidence on origin/main at 4213b98 separates criterion text
from test tags. [FR-035-AC-10](ix://agent-ix/filament-contract-ir/FR-035-AC-10)
states the wrong-version refusal, [FR-035-AC-11](ix://agent-ix/filament-contract-ir/FR-035-AC-11)
states the incomplete reader result, and [FR-035-AC-5](ix://agent-ix/filament-contract-ir/FR-035-AC-5)
owns the source-map class. Each has tagged TC-047 tests in Contract IR's
`tests/it/complete_v1_contract_package.rs`. Stale own identity and stale
selected-dependency identity are stated by
[FR-035-AC-2](ix://agent-ix/filament-contract-ir/FR-035-AC-2), but its tagged
TC-044 tests are in `tests/it/complete_v1_checked_package.rs`; IR's matrix
marks TC-044 planned/unrun for FR-330. TC-047 tests of stale identities are
tagged AC-5, not AC-2. Malformed and noncanonical wires and invalid accounting
have AC-5-tagged TC-047 tests, but no FR-035 criterion states those FR-330
reader obligations. IR-893 tracks that owner-evidence gap. These IR tests are
owner evidence only; the CG internal preflight correction is separately covered by TC-030.

## Dependencies

FSpec `ix://agent-ix/filament-specification/FR-330` owns the closed package and
reader contract. Contract IR `ix://agent-ix/filament-contract-ir/FR-035` emits it.
The CG requirement covers consumption of FR-322-AC-66's local carrier through
FR-330-AC-4's one graph; the FR-322 reader owns target admission and refusal.
TC-054's worked FR-322 carrier can exercise positive and adverse strict-reader
controls now. QSL-764 must produce the carrier from source before genuine
FSL/IR positive and changed-binding controls can verify CG consumption.
Contract IR's planned IR-766 admitted-package traversal is required for the
reached-key portion of generated claims.
Filament-driver [FR-001](ix://agent-ix/filament-driver/FR-001) and
[FR-010](ix://agent-ix/filament-driver/FR-010) produce the typed lowering-position
sequence and preserve excluded positions with their original indexes.
