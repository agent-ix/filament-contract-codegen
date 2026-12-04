---
id: TC-035
title: "Verify counterexample submission in FSL's counterexample envelope"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-024
    type: verifies
  - target: ix://agent-ix/filament-specification/TC-219
    type: references
---
# TC-035: Verify counterexample submission in FSL's counterexample envelope

## Description

Verify that every counterexample reaches FSL as FSL's counterexample envelope keyed by FSL's
obligation identity, that out-of-domain and incomplete counterexamples are refused before any
replay, that frame counterexamples carry their FSL identities, that minimization keeps only
failure-preserving envelopes, and that the generator holds no copy of FSL's replay types.

## Test Procedure

1. Build two obligation identities that differ only in `source_span`, then two that differ in
   obligation kind, then two that differ in one argument binding. Compare their FSL
   `ObligationIdentity` values.
2. Decode a Kani counterexample, render it through the adapter rendering function from its decoded
   values and parameter bindings, and pass the rendered transcript to `fsl_replay::Witness::parse`.
3. For a parameter with declared domain `[lo, hi]`, submit counterexamples with the value at `lo`,
   `hi`, `lo - 1` and `hi + 1`, and record whether `replay` was called.
4. Build one `WitnessPacket` per common required member FSL defines, excluding the three alternative
   replay-target members, each missing only that common member, and submit each. Then submit a
   complete packet whose trace position is present with the value none. With every common member
   present, submit function, frame and state-clause packets with none of `function`,
   `frame_operation` and `state_clause`, each pair of targets, and all three; record the typed
   admission refusal and whether an envelope or replay executor is reached.
   Inspect the packet type and construction path to confirm an empty name or old
   `selected_function` placeholder cannot supply the absent selection.
5. Retired (FR-024-AC-5, IR-890): no corpus `Input`-arm submission is tested.
6. Submit a function counterexample and a frame counterexample through their respective FSL replay
   paths. Read the function packet and admitted envelope's `function` selection and absent
   `frame_operation` and `state_clause`; read the frame packet and envelope's
   `frame_operation` (`object` and `operation`) and absent `function` and `state_clause`.
   Inspect that neither has a `selected_function` member or
   alias. For the frame, compare the pair with FSL's validated call-site result, including an
   inherited operation whose selected object differs from its declaring owner; confirm the packet
   names the declaring owner. When FSL supplies no validated pair, confirm packet construction
   refuses instead of using the caller's `OperationName`. Confirm the request carries no
   `arguments` or `occurrence_key`, and the packet and payload
   retain the ADR-017 PF-4 clause, frame, anchor and generated-occurrence identities FSL reports.
7. Reduce one `Witness`-arm counterexample with a candidate set that holds a
   failure-preserving candidate, an out-of-domain candidate and a verdict-changing candidate.
   Begin with an admitted original failure. Retain the valid equivalent reduction, then propose
   the two invalid reductions from that retained parent, and finally retain another valid
   reduction. Before each proposal clone each retained FSL envelope and capture each CG record's
   revision identity, parent reference, obligation identity and typed replay evidence. Compare
   the captured values with those read back after each proposal; use FSL envelope equality and
   inspect each retained backend transcript and replay result.
8. Submit a counterexample through the generator's replay entry point and pass the `Witness`,
   `ReplaySource`, `WitnessEnvelope`, `TerminalRecord` and `ObligationIdentity` values it produces
   directly to `fsl_replay`'s own functions.
9. Over a unit with two `postcondition` state clauses, replay a violating and a respecting run
   through `StateClauseReplay::replay`, and call `fsl_replay::replay_state_clause` directly with
   the same request and envelope. Replay once more through `replay_through` with an executor that
   records its arguments and returns a sentinel result.
10. Read back each clause's packet and request `state_clause`, its payload `observation` and
    absence of payload `clause`, and the envelope's `clause_node` and `occurrence_key`. Compare
    each selection and identity with the `ClauseSite` that `fsl_replay::call_site` validates for
    that clause name. Confirm both other target members are absent and the request carries no
    `arguments` or `occurrence_key`. Request an undeclared clause name.
11. Read the invocation document and its pre and post snapshots from the raw entries of
    `ReplayRequestWire.documents`. Confirm the `identity` member of each document has two labels (authority and identity)
    and the two-label source `byte_provision` has no state document. Replay `BalanceNeverDrops`
    with pre balance 10 and post balance 9. Keeping all labels fixed, change only the playback's
    pre balance to 9, then restore it and change only the caller's post balance to 10; replay each
    variant and read the selected document values, evaluation and settlement. Omit a referenced
    snapshot, supply it under different labels, and supply two documents with the same two labels,
    first with equal bytes and then with different bytes. Record the typed outcomes and whether
    the CG request builder or FSL replay was called.
12. Build the document value of FR-024-AC-53 (unsorted members, escaped characters, a large
    integer, a fractional number and an exponent form) through the state-clause builder and
    `core::canonical`; compare the exact encoded bytes. Separately, take those builder bytes,
    change only JSON member order and whitespace, and supply the raw variant directly to FSL's
    `ReplayRequestWire.documents` under the unchanged self-declared identity. Then change one
    value in the raw variant. Read FSL's admitted typed values and the source of the state-clause
    module and `Cargo.toml`.
13. Submit a playback, and a post state, that binds no value for one declared state field, one
    that binds an undeclared name, and one that binds a field twice.
14. Replay the mutated subject's counterexample and the unmutated subject's run over the same pre
    state, and read the envelope's arm and payload `witness`.
15. Submit state field values at, and immediately outside, each declared range endpoint.
16. With the installed backend (`make kani`), replay the real playback of the falsified
    operation-contract harness of the mutated-to-debit subject.
17. Request a replay for an operation that declares a parameter, one that declares a result, and
    one that declares neither.
18. Capture the FSL producer's exact typed `ObligationIdentity(NodeKey, Option<ModelIdentity>,
    ordinal)` for a frame and function claim, then compare the envelope and request values. Inspect
    the CG path for an identity preimage, encoder, hash or transcript-derived identity: none may
    supply either value. Compare complete occurrence, kind and sorted parameter identity/domain
    bindings from each obligation record against the selected claim before replay. Change each
    of those record members under a held identity and require a typed mismatch refusal.
19. Change the frame node, model and producer ordinal independently and compare identities;
    change comments, source span, symbols, path, solver, options and state-field display while
    retaining the structural tuple and compare identities. Compile two grant variants through
    `fsl_replay::call_site`; if the producer rekeys the frame node, compare the changed identity,
    otherwise compare the full frame body and require mismatch. For two distinct obligations at
    one node/model, require distinct producer ordinals. Two postcondition claims of one operation
    retain their distinct complete occurrences even when they use one frame obligation.
20. Generate a frame harness and read its identity record; then request a replay with a
    `postcondition` harness, and with a frame harness whose granted and checked fields are not
    its state fields; read the record of a harness regenerated from equal inputs.
21. Build a frame replay and read the request's and the envelope's `obligation_identity` against
    the identity minted from the site and the harness; change a grant and read both again; read
    `FrameReplayInputs` and the twin's inputs.
22. Decode the playback of the frame harness's falsified run into its state fields and read the
    transcript `Witness::parse` is given; submit the playback of another harness, one with a
    missing value and one with a value of the wrong width.
23. Submit decoded field values at, and immediately outside, each declared range endpoint, and a
    field with no declared range.
24. Replay a forbidden-write playback with the invocation of its own pre state, and with the
    invocation of a different pre state; replay with an invocation or pre snapshot that is
    absent, unreadable, lacks the object, or lacks a field.
25. Request a replay whose harness names another operation, another anchor and another frame.
26. Read the frame envelope's `declared_domains` and the source of `src/replay/frame.rs`.
27. With the installed backend (`make kani`), replay the real playback of the falsified frame
    harness of a subject that writes a forbidden field, supplying the harness's identity, the
    parsed playback produced from the falsified outcome's complete counterexample text by the
    bounded Kani output reader and the Inputs list, but no obligation identity and no transcript.
    Parse with byte and value limits no wider than the component-wise minimum of the requested
    limits and `run.decode_limits`; submit playback parsed under wider limits and verify
    `FrameReplay::new` refuses it when `source_len` or value count exceeds that minimum.
28. Submit equal parameter-bound values from two test backend adapters through the same common intake,
    with distinct backend identities and native transcript formats. Inspect the typed assignments,
    opaque obligation identity, declared domains, source/provenance and replay packet members at
    the adapter boundary, then the complete packet at FSL admission. Separately submit a decode
    refusal, an out-of-domain assignment, a FSL-refused packet and a native replay verdict
    disagreement. Send the decode refusal through the adapter outcome's refusal arm, with its
    backend identity, obligation identity and typed cause but no assignments, packet or native
    text; record the common intake's typed result, contract settlement and whether replay ran.
29. Have the function adapter complete a `WitnessPacket<NoPayload>` from its falsified run and
    decoded witness before invoking CG's function replay intake. Supply the independently
    selected function claim, admit the packet through FSL, then build a `function` request from
    that envelope. Compare the complete packet and request keys (node, role and ordinal),
    `function` target and `obligation_identity` before and after typed request serialization and
    readback. Replay a falsified Boolean predicate through FSL and record its reproduced
    violation. With the selected claim held fixed, omit the producer packet, then substitute a
    second FSL-admitted packet for another declaration occurrence; neither may build a request.
    Substitute an otherwise admitted `Input`-arm packet and a packet from another package
    revision with the same function node, occurrence and obligation identity; both refuse.
    Inspect that the request builder accepts an admitted envelope and no bare key or call site.
30. Have the checked parity claim producer complete an input-arm `WitnessPacket<NoPayload>`
    before invoking CG's parity intake. Build operator-parity and value-parity requests from
    their admitted packets and independently selected checked claims, and compare each
    request's complete key with its own packet's key after typed readback. Include an admitted
    scalar `expression` occurrence with a nonzero ordinal and two authentic occurrences of one
    node with different ordinals; check that the request retains the chosen occurrence and its
    `obligation_identity`. Swap the two admitted packets while holding each selected claim fixed;
    neither swapped packet may build a request. Substitute a `Witness`-arm packet and an
    otherwise admitted packet from another package revision with the same selected node,
    occurrence and obligation identity; both refuse. The value-parity request uses its packet's
    function `declaration` occurrence. Recheck that frame and state-clause requests from steps 6 and 10 have neither
    `arguments` nor `occurrence_key` while their envelope and payload identities remain.
31. Remove `occurrence_key` from an otherwise valid serialized `function` request, then also
    remove one byte-provision entry. Decode both with FSL's public request reader and record
    the code, path and phase of each refusal; confirm no replay executor is called.
32. For each of function contract, operator parity and value parity, hold an independently
    selected claim fixed and replace one producer packet member at a time: `function` target,
    occurrence node, role, ordinal, subject `clause_node`, `package_id`, source arm or opaque
    obligation identity. Use a second otherwise valid
    packet when testing the different ordinal of the same node. Record the typed claim-binding
    refusal and confirm no request builder or replay executor runs. Remove the packet occurrence
    key and check FSL packet admission refuses without a CG default. Check that a packet
    assembled inside `request_for` from the selected site or `ParityPreimage` cannot satisfy the
    producer-packet input or this substitution control.
33. Select one admitted CG frame item and retain its package identity, request index and complete
    frame occurrence. Supply `FrameReplayInputs` with the driver's exact FSL
    `OperationSite.frame_operation` and its association to that item; compare the packet and
    request target with the supplied value, including an inherited operation. Then hold the CG
    item fixed and omit the target, change only its declaring owner, and change only its operation.
    Hold the valid target fixed and separately replace its associated package identity with an
    unknown one and a different admitted package, its request index with an unknown one and
    another selected item's index, and its occurrence with another ordinal of the same frame
    node. Record the typed refusal member and whether packet, request or replay was reached
    (FR-024-AC-54 to FR-024-AC-56).

## Expected Results

1. The `source_span` pair has equal identities, and the kind pair and the argument pair each
    differ.
2. `Witness::parse` accepts the rendered transcript, and the rendering function takes decoded
   values and parameter bindings, with no string of backend output (FR-024-AC-2).
3. The values at `lo` and `hi` replay. The values at `lo - 1` and `hi + 1` are reported
   out-of-domain, and `replay` is not called for either (FR-024-AC-3).
4. Each packet missing one common required member is refused by `WitnessEnvelope::reconstruct`
   with `MissingMember` naming it, and no replay runs. The packet with trace position none is
   admitted (FR-024-AC-4). No selection and each two-or-three-target combination produce
   distinguishable typed packet-admission refusals, admit no envelope and call no replay
   executor. An empty name or old
   `selected_function` placeholder cannot supply the absent selection (FR-024-AC-42).
5. Retired (FR-024-AC-5, IR-890): this step asserts no result.
6. The function packet and envelope carry only `function`; the frame packet and envelope carry
   only `frame_operation` with FSL's validated declaring owner's qualified name and operation
   identifier, including for an inherited operation. If FSL supplies no validated pair, CG
   refuses packet construction instead of deriving an owner from the caller's selection;
   neither carries `selected_function` or an alias. The frame request has no `arguments` or
   `occurrence_key`, while the packet and payload retain their PF-4 identity members and every
   identity FSL reports equals the one submitted (FR-024-AC-6, FR-024-AC-41).
7. Only valid failure-preserving candidates are retained (FR-024-AC-7). The root
   and both retained revisions refer to their exact FSL envelopes and unchanged obligation;
   each child names the actual retained parent. The invalid-domain and verdict-changing proposals
   create no revision. Each prior envelope compares equal to its clone captured before the
   proposal using FSL's `WitnessEnvelope<P>: Eq`; prior CG record identity, parent, obligation and
   typed evidence fields read back equal to their captured values (FR-024-AC-38,
   FR-024-AC-39). Each retained `Witness` envelope carries its own re-run transcript bound to its
   reduced assignments (FR-024-AC-8, FR-024-AC-40).
8. Every value is FSL's own `fsl_replay` type and is accepted by `fsl_replay` unchanged
   (FR-024-AC-10).
9. `replay` returns the direct `replay_state_clause` result for each run, the two runs' results
   differ, and the sentinel executor's value is returned as it is (FR-024-AC-11).
10. Each packet and request carry only `state_clause` as that clause's validated declared name;
    each payload has no `clause` member and carries the `Invocation` arm, each envelope's
    identities equal that clause's `ClauseSite` node and occurrence, and the undeclared name returns
    `StateClauseReplayError::CallSite` with the executor not called (FR-024-AC-12).
11. The pre snapshot holds the playback's values and the post snapshot the supplied post-state
    values; each self-declares two labels in `ReplayRequestWire.documents`, the invocation names
    those labels, and its model names the admitted package identity. FSL evaluates `false` and
    settles a reproduced violation for pre 10/post 9; it evaluates `true` and settles
    inconclusive with cause `Verdicts` for pre 9/post 9 and pre 10/post 10. Every replay selects
    the document whose labels the invocation names. Missing or differently labelled documents
    do not select another snapshot. Either duplicate-label pair returns
    `DuplicateDocumentIdentity` before request construction and replay; the source byte provision
    contains no state document. No document digest is computed or compared (FR-024-AC-52;
    replaces retired AC-13).
12. The builder's encoded bytes equal `core::canonical`'s exactly. Raw member-order and whitespace
    variants sent directly to FSL admit the same typed value; a raw value edit changes that value.
    The builder is never asked to emit noncanonical bytes. The module names no encoder function of
    `filament_canonical`, no `sha2`, no `ByteDigest::of`, no document-member sort or hand-written
    escaping; it computes no document digest, and `sha2` is absent from
    `[dependencies]` (FR-024-AC-53; replaces retired AC-14).
13. `StateClauseReplayError::MissingField` names the field, the executor is not called and no
    snapshot holds a default; a name the object does not declare and a field bound twice return
    `UndeclaredField` and `DuplicateField` (FR-024-AC-15).
14. The mutated subject settles `reproduced-with-evaluated-witness`, `violation`, evaluated
    `false`; the unmutated run settles `inconclusive`, `Verdicts`; both envelopes are on the
    `Witness` arm with a payload `witness` of none (FR-024-AC-16).
15. The endpoint values replay, and a value outside the range returns
    `StateClauseReplayError::OutOfDomain` with the executor not called (FR-024-AC-17).
16. The real playback settles `reproduced-with-evaluated-witness`, `violation`
    (FR-024-AC-18).
17. The first two return `StateClauseReplayError::UnsupportedOperationShape` carrying the operation
    and its declaration, with no document built and the executor not called; the third is not refused for its shape
    (FR-024-AC-19).
18. Frame and function envelope/request pairs carry the same producer-issued structural
    identity, without a CG identity encoder or hash. Their occurrence, kind and argument/domain
    record members compare exactly; a mismatch refuses before replay (FR-024-AC-47, AC-48).
19. Node/model/ordinal changes distinguish identities; nonstructural edits preserving those
    components do not. Changed grants are caught by node rekeying or full body comparison;
    distinct claims retain complete occurrences (FR-024-AC-49).
20. The record holds `state_fields` in draw order; postcondition property and mismatched field
    set return their typed refusals before `call_site` or replay. The frame record has empty
    arguments, and an unranged field is listed, decoded and not refused (FR-024-AC-50, AC-23).
21. Request and envelope carry the same producer identity; the twin supplies no identity and
    `FrameReplayInputs` has no identity member (FR-024-AC-51).
22. The transcript is the one rendering function's, over the decoded values; the other harness's
    playback, the short playback and the wrong-width playback each return a typed decode refusal
    with `call_site` and replay not called (FR-024-AC-25).
23. Endpoints are admitted; one outside returns `FrameReplayError::OutOfDomain` naming the field
    with nothing called; the unranged field is not checked (FR-024-AC-26).
24. The own-pre-state invocation settles `reproduced-with-evaluated-witness`, `violation`; the
    different pre state, and each absent or unreadable document, return
    `FrameReplayError::PreState` naming the field, both values or what is missing, with replay not
    called (FR-024-AC-27).
25. The operation mismatch returns `ScopeMismatch` before `call_site`; the anchor and frame
    mismatches return it after, naming the member, with replay not called (FR-024-AC-28).
26. `declared_domains` is empty, the source builds no `DeclaredDomain` or `DomainKey`, and the
    header names QSL-345 once (FR-024-AC-29).
27. The forbidden-write playback settles a reproduced violation naming the written field
    (FR-024-AC-30). A parsed playback whose `source_len` or value count exceeds the effective
    bound returns a typed decode refusal before FSL replay.
28. Over the FSL-emitted twin package, check `balance` and unread `audit` against
    `model_object_fields(&object_id)` and replay them in the order of input `state_fields`;
    endpoints of their 0 to 1000 ranges admit, one outside refuses `OutOfDomain`, a missing
    playback binding returns `MissingField`, and a binding outside the input list returns
    `UndeclaredField`. A listed name absent from the accessor returns `ModelFields` with
    `Absent { field }`; an accessor error returns `ModelFields` with `Accessor(error)` and the
    unchanged IR error. Supply both an absent listed name and a missing playback binding,
    then an ambiguous accessor table and a missing playback binding; in both cases read
    `ModelFields` before `MissingField`, with no replay or executor call. A valid table with a
    missing binding still returns `MissingField`. A present field with a non-range type remains
    unranged. Also check a non-model object and an admitted unselected model/object_type with
    a nonempty body: each returns `ModelFields` with `Accessor(NotModelObjectType)` and no
    replay despite an apparently valid body range. A selected/read nonempty-body tamper
    instead refuses `StaleNodeKey` during IR admission, before CG replay receives a package;
    do not expect a CG `ModelFields` result from it (IR TC-227). For `None` or out-of-`i64` accessor types
    FSL cannot emit, use an admitted FSL-emitted graph with selected-model-document override
    and recomputed digests (FR-024-AC-31, IR-624; gated on
    CG dependency update and implementation).
29. Generate the frame harness from the emitted package with accessor ranges, assert scope
    ids equal `call_site`'s before replay, remove `Twin::aligned`, and replay the forbidden
    write to a violation. Check request order and domains, including unread ranged `audit`;
    one outside a declared range returns `OutOfDomain`. A non-model object or admitted
    unselected model/object_type body cannot supply a range; a selected/read body tamper
    is rejected by IR admission before frame replay (FR-024-AC-32, IR-624).
30. Generate the postcondition harness from the emitted package, replay the debiting and
    unmutated subjects, read `violation` with evaluated `false` and `inconclusive` with
    `Verdicts`, and assert its replay domains equal accessor ranges (FR-024-AC-33, IR-624).
31. With installed Kani, replay the real falsified frame and postcondition playbacks from
    emitted-package harnesses, with the settlements of steps 27 and 16 (FR-024-AC-34, IR-624).
32. Replay a falsified run whose present model field has `IntRange` bounds outside `i64`,
    so CG records `TypeNotRange`, and whose `i64` playback lies outside the model range;
    read `Inconclusive` with `ReplayRefused`, not a violation or `Verified`. Replay inside the
    range is unaffected, and an unread present `IntRange` within `i64` is never called
    unranged. Build the out-of-`i64` model type through a selected-model-document override
    with recomputed digests on a FSL-emitted graph (FR-024-AC-35, IR-624).
33. Both adapters use the same typed outcome boundary while their native text stays inside each
    adapter; FSL receives each successful submission's backend, obligation and source without
    reminting. The decode-refusal arm reaches common intake with the original typed cause and no
    successful submission or envelope. The four refusals remain distinct typed evidence failures,
    never contract success or failure. Decode, domain and FSL admission refusals invoke no replay
    (FR-024-AC-36,
    FR-024-AC-37). Kani-specific refusal details follow FR-016.
34. The function-contract request retains the independently supplied admitted packet's full
    `declaration` key, selected function and obligation identity through typed readback. An
    omitted, other-occurrence, wrong-arm or other-package packet builds no request; no packet is assembled inside the
    request builder. FSL replay settles the valid falsified predicate as a reproduced violation
    (FR-024-AC-43).
35. The operator-parity request retains its own scalar application occurrence, including
    the nonzero ordinal and the difference between occurrences of one node; the value-parity
    request retains its own function `declaration` occurrence. Both retain their obligation
    identity; swapping authentic packets or supplying a wrong-arm or other-package packet while
    the selected claim stays fixed builds no request.
    Frame and state-clause requests retain their existing key-free shape
    (FR-024-AC-44, FR-024-AC-41).
36. Both missing-key requests refuse `invalid_runtime_input`/`missing-member` at
    `/replay/occurrence_key` at decode before byte provision or recompile, and neither
    invokes replay or produces a contract verdict (FR-024-AC-45).
37. Each mismatched target, key node, role, ordinal, subject node, package, source arm and
    obligation identity produces a typed claim-binding refusal naming the member, before request
    construction or replay. A packet
    whose key is absent receives FSL's packet-admission refusal. Two occurrences of one node
    remain distinct, and neither a call site nor `ParityPreimage` can replace an independently
    supplied packet (FR-024-AC-46).
38. The matching target reaches the frame packet and request unchanged; its associated package
    identity and request index equal the independently selected CG item's values, and its frame
    occurrence equals both that item and FSL's `OperationSite.frame_occurrence`. FSL's
    `OperationSite.frame_operation` equals the supplied target, including the inherited
    operation's declaring owner (FR-024-AC-54). Each absent or changed owner/operation target
    yields a typed `ClaimMismatch` naming that member, with no packet, request or replay and no
    name-only fallback (FR-024-AC-55). Each foreign, unknown or changed package, request index
    or occurrence yields a typed `ClaimMismatch` naming the association member before packet,
    request or replay construction, including the same-node different-ordinal case
    (FR-024-AC-56).

39. Decode the hand-authored playback of a V2 invariant harness and build the Current envelope.
    Read back the payload's observation form, its single state document, the absence of an
    invocation document and post snapshot, and the snapshot anchor against the selection's
    (FR-024-AC-57). Mutation control: building `Invocation` instead of `Current` fails the
    observation-form assertion of this step.
40. (Implemented, IR-1512.) Over an object declaring `balance` and an unread `audit`, replay the `balance` playback with
    no `unread_values` (FR-024-AC-58, FR-024-AC-70). The result is the CG-typed `MissingField`
    naming `audit`, the executor is uncalled and no document is built, so FSL's `missing-member`
    refusal is not reached. Mutation controls: a builder that omits an unread field from the
    snapshot returns `Refused` and fails the variant assertion; a builder that invents a value
    for `audit` settles a result instead of `MissingField` and fails.
41. Over the two-invariant `Positive`/`Capped` unit, replay `balance = 0` for each clause
    (FR-024-AC-59). The two settle differently (`violation`; `inconclusive`/`Verdicts`) with their
    own nodes and occurrences. Mutation control: a builder selecting the first declared invariant
    instead of the named one returns `Positive`'s result for `Capped` and fails.
42. Compare the invariant replay with a direct `replay_state_clause` call for a violating and a
    satisfying playback, and pass an executor returning a sentinel (FR-024-AC-60). The satisfying
    case must be `Ok`, `inconclusive`, `Verdicts`. Mutation control: a builder that refuses every
    satisfying playback fails the `Ok` assertion.
43. Omit a drawn field, add an undeclared name, repeat a field, supply a value outside the range,
    and supply another harness's playback, each asserting its distinct variant and an uncalled
    executor (FR-024-AC-61). Mutation control: reading the range from the unmutated package makes
    the widened `balance = -1` playback of step 45 return `OutOfDomain` and fails step 45.
44. Supply a postcondition, a frame and a precondition harness to the invariant builder, a
    mismatched obligation, a failed check that is not the generated invariant assertion, an
    undeclared clause, a clause node other than the harness's, a second model object that
    declares a field of the same name with another range, an object type address that is not
    the object node's and a drawn field the object does not declare, each asserting its variant
    (`NotInvariantHarness`, `HarnessMismatch`, `AssertionMismatch`, `CallSite`,
    `ClauseSelectionMismatch`, `HarnessMismatch` naming the object twice, `ModelFields`) and an
    uncalled executor. At unit level, the guard seam that builds the request's documents refuses a domain
    package sharing the snapshot's labels with `DuplicateDocumentIdentity`.
    Then, through `replay_through`, replace the built snapshot document with one declaring a
    different anchor and call `replay_state_clause`: the result is `Refused` holding FSL's refusal
    (FR-024-AC-62). Mutation control: the invariant builder accepting a postcondition, frame or
    precondition harness fails the `NotInvariantHarness` assertion.
45. Read the transcript's operation name and the payload's witness member (FR-024-AC-63). Then
    replay the FR-024-AC-64 fixture: `balance = 0` against the strengthened invariant, `balance =
    -1` against the widened package, and `balance = 0` against the unmutated package. The first
    two settle `reproduced-with-evaluated-witness`, `violation`; the third is `Ok`,
    `inconclusive`, `Verdicts`. Mutation controls: building the request from the unmutated unit
    or package instead of the supplied mutant makes the first playback settle `Verdicts` and fails
    the first assertion; ignoring the playback and binding `0` fails the `balance = -1` case.
46. Over the step 45 invariant harness, supply a caller `obligation_identity` equal to the
    harness's `obligation` and assert `decode_falsification` accepts it and the packet and
    request carry the identity member for member (FR-024-AC-66). Then supply an identity that
    differs from the harness's only in its ordinal and assert `ObligationIdentityMismatch` with
    the executor uncalled and no document built, and assert the variant is not `HarnessMismatch`
    (FR-024-AC-65). Mutation controls: a `decode_falsification` that ignores the caller identity
    returns `Ok` for the differing identity and fails the `ObligationIdentityMismatch` assertion
    of this step; one that compares only the identity's `node` and `model` accepts the ordinal-only
    difference and fails the same assertion; one that maps the difference to `HarnessMismatch`
    fails the variant assertion of this step; one that replaces the caller's identity with the
    harness's own before comparing never refuses and fails the same assertion; one that
    replaces it with a default identity refuses the matching case and fails the accept
    assertion (FR-024-AC-66). A harness differing in both identity and field order must return
    `ObligationIdentityMismatch`, which fails a mutant that checks field order first.
    The refusal site is the identity comparison in `InvariantReplayInputs::decode_falsification`.
47. (Implemented, IR-1520.) With I_c, I_f and I_c2 as in TC-025 step 54 and the `contract` and
    `frame` harnesses of one clause generated with I_c and I_f: replay the falsified `contract`
    (postcondition) harness through `StateClauseReplayInputs::decode_falsification` with I_c:
    accepted, and the packet and the request `StateClauseReplay::new` builds carry I_c member for
    member (FR-024-AC-72). Then supply I_c2 (ordinal only), an I_c with only the node changed, an I_c
    with only the model changed, and I_f: each returns `StateClauseReplayError::
    ObligationIdentityMismatch`, never `HarnessMismatch`, with the executor uncalled and no
    document built; a harness differing in both identity and a state field returns
    `ObligationIdentityMismatch` (FR-024-AC-71). The `frame` harness given to
    `decode_falsification` returns `NotPostconditionHarness`. Mutants: ignoring the caller identity
    (site: the comparison in the postcondition `decode_falsification`) fails every refusal
    assertion; comparing `node` and `model` only fails the I_c2 assertion; mapping the difference to
    `HarnessMismatch` fails the variant assertion; replacing the caller identity with the
    harness's own never refuses and fails the same assertions; a default identity refuses the
    matching case and fails the accept assertion; checking state fields first fails the both-differ
    case; one identity stored for both roles fails the I_f assertion. Then replay the falsified
    `frame` harness through `FrameReplay::new` against FSL's selected site: with the harness
    carrying the minted identity it is accepted and the request and packet carry it member for
    member (FR-024-AC-74); with the `contract` harness's identity I_c, with an ordinal-only change
    and with a node-only change, it returns `FrameReplayError::ObligationIdentityMismatch` before
    any request is built (FR-024-AC-73), and that variant maps to `ReplaySettlement::CgDefect`
    (FR-024-AC-75). Frame mutants: no comparison in `FrameReplay::new` (site: after `frame_identity`)
    fails the refusal cases; comparing before the minted identity exists is not expressible, so a
    comparison against the harness's own identity never refuses and fails them; mapping the new
    variant to a non-defect settlement fails FR-024-AC-75; mapping it to `ClaimMismatch` fails the
    variant assertion. Evidence: `tc_035_postcondition_decode_cross_checks_the_identity`,
    `tc_035_frame_replay_cross_checks_the_minted_identity` and
    `tc_035_the_frame_identity_mismatch_settles_as_a_cg_defect` (`tests/it/state_frame_obligation_identity.rs`). Every mutant named
    above was applied at its site and fails the named assertion; the controls use the identities
    FSL's selected sites mint (`Twin::minted_role_identities`) for the replay accept cases and
    hand-written literals for the refusals.
48. (Implemented, IR-1512.) Over the `balance`/`audit` twin (`Account.balance: Int[-1, 1000]`, unread `audit: Int[0, 1000]`,
    invariant `balance >= 0`, FR-024-AC-69), replay the playback `balance = -1` with `unread_values`
    `[("audit", 7)]` through `replay_through`, decode the snapshot document from the captured
    request, and assert `balance == -1` and `audit == 7` (member order is by name and is not
    asserted), the transcript holding only `balance`, and a result equal to a direct
    `replay_state_clause` call that settles `reproduced-with-evaluated-witness`, `violation`.
    Repeat with `audit = 9`, and with a second unread field `note` (supplied `3`) beside `audit`
    (supplied `7`). Mutation controls, each failing a named assertion of this step: a builder that
    ignores the supplied value and writes `0` or the range lower bound (site: the unread-field
    binding in `new_invariant`'s `bind`) fails the `audit == 7` assertion (nonzero and above the
    lower bound); a merge into the `populations()` call that lets a supplied value replace the
    drawn field's (site: the merge; it writes the last supplied value, `3` in the `audit` plus
    `note` repeat, over `balance`) turns the `balance = -1` violation into `Verdicts` and fails
    the `balance == -1` and settlement assertions; a value attached to the
    wrong field (site: the zip of supplied names to values) swaps `audit` and `note` and fails
    the two-field assertion (values 7 and 3 differ); a transcript rendered from the completed
    values (site: the `render_witness` call's input) carries `audit` and fails the
    transcript-holds-only-`balance` assertion. Over a fixture whose `audit` accessor range is
    narrowed to `Int[0, 5]`, `audit = 7` returns `OutOfDomain`: a check reading `i64` or the
    unmutated package's range accepts it and fails.
49. (Implemented, IR-1512.) Refuse the unread values (FR-024-AC-70): a name supplied that the harness draws (`balance`); a
    name supplied that the clause reads, over a clause reading two fields where the playback
    draws only one and the other is supplied (hand-built `InvariantReplayInputs`, because
    `decode_falsification` refuses a harness whose field order differs from the inputs'; fixture:
    the two-field invariant `balance >= audit`); an undeclared name; a name supplied twice; and,
    over `audit: Int[0, 1000]`, the values `0` and `1000` (accepted) and `1001` and `-1` (each
    refused with `OutOfDomain` naming `audit`); a supplied value for an unread Boolean field and
    for the `audit` field of the fixture `emitted_package_with_wide_audit_range` (range wider than
    `i64`; each `UnreadFieldNotRanged`, not `OutOfDomain`); and an omitted
    unread field (`MissingField`). Each refusal asserts its distinct variant, no document built
    and an uncalled executor. Mutation controls: a skipped range check (site: the range test in
    `new_invariant`'s validation of `unread_values`) accepts `1001` and fails the `OutOfDomain`
    assertion; an off-by-one upper bound refuses `1000` and fails the accept assertion; a check
    that skips fields with no `i64` range writes an integer into the Boolean field and fails the
    Boolean case; a builder returning `OutOfDomain` for them fails the variant assertion; a builder accepting a supplied value for a clause-read field (site: the
    drawn-or-read membership check) fails the first two refusal assertions; a builder mapping the
    duplicate to `UndeclaredField` (site: the duplicate-name check) fails the variant assertion.
    Precedence (FR-024-AC-70): supplied `[("balance", 1), ("balance", 2)]` is
    `UnreadValueForReadField`, not `DuplicateField`; `[("balance", 99999)]` is
    `UnreadValueForReadField`, not `OutOfDomain`; `[("audit", 7), ("audit", 5000)]` is
    `DuplicateField`, not `OutOfDomain`; and over `audit` plus a second unread `note`,
    `[("note", 5000)]` is `OutOfDomain`, not the `MissingField` of the omitted `audit`. A
    reordering of the checks (site: the order of the per-entry checks in `complete_snapshot`)
    fails the matching case. A negative-range unread field (`audit: Int[-5, 10]`) accepts `-5` and
    `10` and refuses `-6` and `11` with `OutOfDomain`; a minimum clamped at zero refuses `-5` and
    fails. A supplied value for an unbounded integer and for a string `audit` is
    `UnreadFieldNotRanged`, and the omitted one `MissingField`.
50. (Implemented, QSL-2612.) Over the twin's invariant `BalanceNeverDrops`, replay a debiting run
    `(5, 0)` to `(4, 0)` through `StateClauseReplay::replay_through` with an executor that records the
    payload's `witness` and then calls `replay_state_clause`: the recorded record is present and equals
    `arm.record()` of the result (FR-024-AC-76). A crediting run `(5, 0)` to `(6, 0)` carries no record
    and the result holds none (FR-024-AC-77). `carry_derived_witness` over `Ok(None)`, `RangeViolation`, `NotRefuted`, `Refused` (code
    `integer_out_of_domain`), `Undefined` and `Exhausted` leaves `witness` absent; over `Replay` it
    returns `Refused`, settled as `ReplaySettlement::Refused`, and over `Fault` it returns
    `DerivationFault`, settled as `Fault`.
    Mutation controls: dropping the store of the record fails the first case; refusing on any of
    the six no-record inputs fails the second and the unit case; mapping `Replay` to a defect or
    to another settlement, swallowing it, or mapping `Fault` to a defect fails the request-refusal
    case.
51. (FR-024-AC-78.) Every path built from `ReplayInputs` takes the recorded clock rows through `RequestClocks::for_replay`; a malformed row is refused as `DependencyLockError::Clock` before the call site (the `tc_026_a_malformed_clock_row_is_refused_before_replay` control, shared with FR-016-AC-31).
52. (FR-024-AC-79.) Build a function replay from `ReplayInputs` with an explicit four-label invocation document reference. For both a packet-backed `Witness` request and an `Input` request, assert that `replay.invocation` and `replay.source.invocation` equal that exact reference and FSL admits the request. Change only the selected invocation in an otherwise-identical package and show the original Kani harness identity does not match it. The request builder receives this selector from its caller and does not derive it from the function, source, occurrence, obligation or witness. Build the actual frame and Current-invariant replay fixtures and assert that neither function invocation reference is present. Preserve the frame payload's two-label state invocation and the invariant's original snapshot/anchor checks; FSL admits both requests. Inject each four-label member separately and require FSL's typed `InvocationIdentity` refusal with `Unknown` cause at `/replay/invocation` or `/replay/source/invocation`, respectively.

## Status

Partly implemented. Steps 1 to 8 and 28 are planned: the skeleton spine renders a FSL transcript from decoded
values (`src/replay/function.rs`, TC-026, now through `render_witness`), which is the shape step 2
checks, but it builds no envelope. Step 8 holds for the decode path: `src/replay/witness.rs` uses
no Contract IR witness type. The bounded-Kani corpus retains no counterexample packet, so step 5
(FR-024-AC-5) is retired, as is the `Input`-arm reduction (FR-024-AC-9) in step 7.
Steps 9 and 13 to 17 (FR-024-AC-11 and FR-024-AC-15 to FR-024-AC-19, IR-460) are
implemented by `src/replay/state_clause.rs` and the tests of
`tests/it/kani_obligations_state_clause_replay.rs`. Steps 11 and 12 now verify planned
FR-024-AC-52 and FR-024-AC-53; the former digest tests of retired AC-13 and AC-14 do not
back these replacement criteria. Step 16
is a real-Kani test in the module `kani_obligations_state_clause_replay`, run through the
`kani_obligations` filter of `make kani`; its subject debits within the declared range, because a
debit past the floor runs to a post state FSL's snapshot admission refuses.
Step 10 (FR-024-AC-12) is planned under IR-965: the current state-clause path still carries
the old payload selection and has not been tested against the `state_clause` replay target.

The former steps 18 to 21 were implemented for the old digest shape and no longer back replacement AC-47 to AC-51. Steps 22 to 26 (FR-024-AC-25 to AC-29, IR-459) are implemented by `src/replay/obligation.rs`
and `src/replay/frame.rs`, the `src` unit tests of steps 18 and 26, and the tests of
`tests/it/kani_obligations_state_frame.rs` over the FSL twin of the state-frame fixture. The twin's
harness scope is aligned to the node ids FSL names for the twin's compiled unit (`Twin::aligned`),
because the fixture's checked package is hand-built and its node ids are its own. The package FSL
itself emits (`call_site`'s package bytes, admitted by the model reader) carries exactly the anchor
and frame ids `call_site` names (step 25's ids, read from the emitted package); a harness cannot yet
be generated from that package, because the object type FSL emits has an empty body and the
field-range reader finds no member. Step 27's formerly implemented hand-built positive
must be migrated to the emitted package to meet the restated FR-024-AC-30; that
criterion is planned with steps 28 to 32 (FR-024-AC-31 to FR-024-AC-35, IR-624). They are
planned: they specify end-to-end replay from an emitted-package harness whose field ranges come
from `model_object_fields` (FR-015-AC-77), after CG updates its IR dependency and implements the
merged accessor. Step 27 is a real-Kani test in the module
`kani_obligations_state_frame`, run through the `kani_obligations` filter of `make kani`. Step 19's
last case (a clause added on an operation that sorts earlier) is measured on the twin's operations
`deposit` and `transfer`: a clause added on `deposit` changes the identity of `transfer`.
FR-024-AC-36 to FR-024-AC-40, including common typed intake and CG lineage retention, are
planned. No production minimizer or lineage record is claimed by this test case.
Steps 29 to 32 and their results 34 to 37 are planned for IR-968. They require FSL's
QSL-973 replay-target and STD-264 occurrence-key implementations and authentic admitted
occurrence-bearing packets; no CG implementation or tagged test coverage is claimed yet.
Step 47 (FR-024-AC-71 to FR-024-AC-75, FR-015-AC-137 to FR-015-AC-142, IR-1520) is implemented by the identity comparisons in `StateClauseReplayInputs::decode_falsification` and `FrameReplay::new` and covered by the tagged tests of `tests/it/state_frame_obligation_identity.rs`. Steps 40, 48 and 49 (FR-024-AC-58, FR-024-AC-69 and FR-024-AC-70, IR-1512) are implemented by `complete_snapshot` in `src/replay/state_clause/invariant.rs` and covered by `tc_035_unread_declared_field_is_completed_from_the_supplied_value` and `tc_035_each_unread_value_refusal_is_a_distinct_variant_before_any_document` in `tests/it/state_clause_invariant_replay.rs`; the superseded `tc_035_unread_declared_field_ends_refused_with_missing_member` is replaced. Step 46 (FR-024-AC-65 and FR-024-AC-66, IR-1519) is implemented by the identity comparison in `InvariantReplayInputs::decode_falsification` and covered by the tagged tests of `tests/it/state_clause_invariant_replay.rs`. Steps 39 and 41 to 45 (FR-024-AC-57 and FR-024-AC-59 to FR-024-AC-64, IR-1505) are implemented by `StateClauseReplay::new_invariant` and covered by the tagged tests of `tests/it/state_clause_invariant_replay.rs`. Step 33 and result 38 are planned for IR-1255; the public selected-target input and its
association refusals are not implemented yet.

## Scoped evidence status (IR-1316)

FR-024-AC-7/8 and AC-36 through AC-40 remain Planned (IR-1316; IR-335): there is no
production minimizer, common two-backend typed intake or immutable minimization lineage.
AC-35 remains Planned (IR-1316; IR-624; QSL-642) because the required FSL-produced same-model
wide-range replay is unavailable; a synthetic admitted-model override is not replay evidence.
AC-49/51 remain Planned (IR-1316; IR-1079): copied producer identities and field-set checks do
not establish changed-grant rekeying and held-node full-body rejection. AC-1/14/20/21/24 retain
their retired/replacement vocabulary and receive no implementation credit.
