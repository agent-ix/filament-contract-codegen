---
id: TC-053
title: "Verify production decisions from one admitted ContractPackage"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-039
    type: verifies
---
# TC-053: Verify production decisions from one admitted ContractPackage

## Description

Verify [FR-039](../functional/FR-039-contract-package-consumption.md) through
the production negotiation and generation entries using genuine FSL-admitted,
IR-lowered FR-330 packages. The controls distinguish package decisions from
decisions the original checked graph or detached lowering records would make.

## Test Procedure

1. Admit a native FSL package with two independent clauses and a pure
   function, lower the requested items together through Contract IR, and pass
   its one admitted FR-330 value to the production CG entry. Record each
   request index, original V2 node ID, resolved source key, V1 accounting ID,
   source occurrence, typed disposition and
   generated artifact. Repeat with request order changed, including a repeated
   node ID at two positions.
2. Make one clause unrepresentable under the selected lowering profile while
   its sibling and function remain representable. Separately request an
   unbounded type and an absent node ID. Observe each accounting payload and
   source-map occurrence, including the absent ID's empty occurrence list.
   Exercise defensive `failed`, `invalid_body` and `body_incomplete` accounting
   through admitted typed package fixtures, and the package byte ceiling
   through IR lowering.
3. Admit a selected dependency package exporting a pure function and a source
   package calling it through `dependency_reference`. Compare the generated
   decision with a local node of the same target key and an extra unselected
   dependency present. Then omit the selected package, supply the wrong
   library identity, and supply a selected identity with a stale package ID.
4. Admit two genuine FSL source graphs differing in a clause or pure-function
   operation that the selected backend renders. Lower each source independently
   through IR, including its own source identity, exact request node ID and
   `lowered` accounting record; pass each resulting admitted FR-330 package to
   CG at the corresponding request position with the same backend and generation
   context. If the production API still takes a legacy original
   `CheckedPackageV2` argument, hold that argument at the first source graph
   for both calls. Assert that the generated oracle or harness bytes differ and
   encode the operation represented by each supplied package, despite that
   fixed legacy argument. If the production API takes only the admitted package,
   assert that its signature and call path contain no original-graph lookup or
   fallback, and make the same generated-byte comparison. Separately, lower a
   request whose valid admitted package has a different per-item accounting
   disposition and assert that CG changes its decision without emitting a
   substitute artifact. Do not construct a package by changing its graph or
   accounting outside the IR lowerer and strict reader, and do not claim the
   two changed packages originate from one checked source graph.
5. For one genuinely admitted package, generate scalar, composite equality and
   exact function claims at two different requested node IDs. For each family,
   inspect both the typed claim and serialized claim map: the generated result
   has the admitted source package name and complete lock as `contract_package_identity`, the original
   requested V2 `CheckedNodeId` as the single public `node_id` in both places,
   the originating checked-package `package_id`,
   `semantic_type`, admitted `source_map`, family-specific provenance, typed
   `claims`, `bounds` and `dependencies`, and no `ir_id` member. Compare
   reached claim, bound and dependency keys, and any declaration
   closure, with Contract IR's authoritative traversal of that admitted graph.
   Repeat one requested node in two independently lowered, admitted packages
   with the same source package name and node ID but different immutable locks. Assert that the
   two claim-identity pairs differ despite equal node IDs. Independently change the package
   name with a correspondingly changed requested V2 node ID, and assert a different pair; the
   two nodes in the first package also have different pairs despite equal package identity.
   Include a genuine indexed request whose V2 graph index differs from the
   corresponding V1 `source_keys` index. Resolve the request with
   `ContractSourceKeyV1::from_v2_request(source, request)` and the accounting
   key with the admitted V1 `source_key_at`; assert equal structural keys,
   successful settlement, and the unchanged original V2 request ID in the
   claim and claim map. Preserve repeated request positions without treating
   index as identity or exposing the V1 frame ID as a second claim identity.
6. At the Contract IR lowering and strict-reader boundary, exercise inputs
   with an unresolved required root, bound or selected dependency. Assert that
   no such input becomes an admitted `lowered` item handed to CG; preserve
   Contract IR's typed item accounting, reader refusal or incomplete outcome,
   as applicable, and emit no generated claim or artifact. For a valid
   package with a `lowered` item, confirm the authoritative traversal returns
   a complete reached closure. Inspect the call path for a
   second lowering, reconstructed checked graph or wire-fragment-derived
   per-node identifier.
7. Lower an admitted request with a bound driver item, an excluded
   accounting-only position and a second bound driver item, with an optional
   context-only root immediately after the first bound item and before the
   excluded position. Verify exact accounting position and source-bound key
   for every entry, the two bound items' original driver indexes, and the
   absence of a claim and artifact for the excluded position.
   Repeat with different raw V2 and V1 indexes that resolve to the same
   structural key and the same source name and complete lock; settlement
   remains accepted. Separately supply a reader-admitted V2 source with the
   same resolved request key but a different top-level name, then one with the
   same name and a different complete lock, while holding the admitted V1
   package fixed. Each must yield a typed whole-request refusal before any
   artifact, or a typed Contract IR authenticated-handoff error with no
   admitted package. Remove or duplicate the excluded position, change its
   resolved key, or supply an unresolvable V2 key while holding the matched
   source and admitted package fixed; each mismatch must refuse the whole
   request before any artifact.
8. For FR-039-AC-10, place a selected conversion context root immediately
   before the excluded position and confirm that the preceding bound item
   retains its selected result context. In a separate otherwise valid request,
   put that conversion root after the next bound driver item; the preceding
   item must receive typed `IncompleteContext`. Finally place a context-only root directly after
   the excluded position and before the next bound item, with matching admitted
   accounting position and source-bound key. Confirm a typed whole-request correspondence
   refusal before any artifact because the root has no owning bound item.
9. For FR-039-AC-12, admit a native FSL package whose temporal clause carries an
   event-position clock, lower the clause under CG's routed profile, and negotiate it
   over candidates that do and do not advertise `temporal-satisfaction`. Confirm
   a `lowered` record, then a `supported` backend or a typed per-item refusal,
   and no pre-negotiation refusal. A sibling scalar item keeps its `generated`
   disposition. Then request a `model` node under the same profile and confirm
   a `lowered` record, where it used to be `unsupported` with `node_tag: "model"`,
   and the generator's own typed per-item refusal with no artifact.

## Expected Results

The accepted package determines each production item by its request position
and exact typed identity. Supported siblings alone generate artifacts;
refusals preserve their distinct typed payloads and exact available source
occurrences. Selected dependency targets cannot be redirected. A changed
admitted package changes the applicable decision or output. In particular,
two independently lowered and admitted operation variants yield different
generated bytes even when a retained legacy checked-graph argument is fixed;
an API with no such argument has no graph fallback. No detached record, copied
schema, second parser or original-graph fallback decides an item.
Generated scalar, equality and function claim maps serialize the admitted
structural package name and lock plus original requested V2 node ID as the public claim identity, retain
the originating checked-package ID and their existing source/provenance fields,
and omit `ir_id`. Different raw V2 and V1 frame indexes with an equal resolved
source key and matching source name and lock settle successfully and retain
the V2 request ID as the only public claim node ID. Equal structural keys with
a foreign source name or lock refuse before generation. The
same-node/different-lock and different-node/same-package controls both change
the identity pair. Reached
keys agree with Contract IR's total traversal of admitted lowered items;
unresolved required references never reach CG as lowered items, and reader
refusals stop the request.
The excluded position retains its admitted source-bound accounting identity and driver
index without a claim or artifact; an interleaved context root changes
neither driver nor envelope indexes. Correspondence mismatches and an orphan
context root after the excluded position refuse the whole request. A selected
conversion outside an otherwise valid preceding span yields `IncompleteContext`.
