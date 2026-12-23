---
id: TC-029
title: "Verify composite equality oracle generation and agreement with direct runtime execution"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-018
    type: verifies
  - target: ix://agent-ix/filament-contract-runtime/TC-026
    type: references
---
# TC-029: Verify composite equality oracle generation and agreement with direct runtime execution

## Description

Verify that composite equality oracles generated from an admitted
CheckedPackage V2 cover every admitted composite and collection shape, refuse
every non-generated item with its own typed reason, are byte-deterministic, and
agree — outcome, admitted charges and consumed counters — with direct runtime
execution. Agreement with the FSL value authority is outside CG's boundary and
not claimed by CG (FR-014-AC-47); it is owned by filament-integration IR-842.

The discriminating evidence is the agreement of step 4. No generated output is
committed: step 4 generates the corpus crate at test time and executes it
against independently constructed native runs whose descriptor comes from the
request, so a generator change to an emitted operator, operand order or
descriptor fails step 4. Determinism is checked by regeneration in step 2.

The FR-018 admitted-context and direct-owner procedure amendments are
PLANNED/UNRUN until CG implements them and qualifies the generated ABI.
The existing full record/tuple/recursive/collection corpus remains required;
the enum-only owner facade does not excuse dropping it.

## Test Procedure

1. Build an admitted V2 package holding `binary` expression nodes over: record,
   tuple and option types; `sequence`, `set`, `bag` and `ordered_set` collection
   types with their `collection_bounds` domains; nested composites inside
   collections and collections inside records; scalar leaves of every equality
   schedule (text, enum, quantity, and the `Plan` types); admitted `convert<T>`
   operands from each `admits_equality_conversion` row exercised; plus operands
   with distinct text profiles, distinct enum declarations, incompatible
   dimensions, distinct units, no common type, a `convert<T>` outside the table,
   a record with a `float64` field nested inside a `sequence`, a `reference`
   composite whose target is a record value type rather than a permitted model
   declaration, a valid-target reference equality with an ineligible operand,
   model, relation, function, `call`, state, temporal and
   protocol nodes, both recursion-rule cycles, an
   unlowered node, a non-`binary` form, a descriptor disagreeing with its
   operand types, one node id repeated under one descriptor, and a request that
   exceeds the lowering work limit.
   Exercise a duplicate record field in authentic source as a separate FSL
   admission control through root `compile_admitted`, with ordinary source and
   dependency provision. Retain `AdmittedRefusal::Package` and its real
   `CompileRefusal` payload and available locus. Through the root facade's
   public accessors assert `code() == Code::AmbiguousDeclaration` and
   `cause() == Some("ambiguous-name")` for this Assembly refusal, retaining the
   actual native cause now exposed by the published FSL facade. Do not erase or
   synthesize the cause from an internal assembly diagnosis, add a dependency
   on FSL assembly internals, or require a new FSL API. The precise
   duplicate name/cause remains asserted in the separate private
   declaration-defense control below.
   No successful `AdmittedContext` or CG artifact is produced; do not attempt
   public CG generation with a fabricated or mismatched context for that source.
   Retain private CG declaration-admission checks of the precise
   `DuplicateMember` cause/name and healthy-sibling isolation separately,
   without claiming public malformed-declaration acceptance. This specific
   allocation does not classify the unrelated recursion controls.

2. Generate twice and with a permuted request that includes both descriptors of
   step 7 over one node id; compare bytes with each other, and inspect claim-map ordering by the descriptor key — expression node
   id, operator rank, then each operand's source-type and conversion-target node
   ids, every node id compared in node-id order; the expression node
   id alone ties those two entries — reconstructed declaration keys against
   the genuine owner-issued keys corresponding to exact V2 node identities,
   without any backend key construction, and `caller_declared` provenance.
   Assert each entry's recorded descriptor is equal to the one the request
   supplied — operator, both operand source types, both conversion targets — and
   its recorded `EqualitySchedule` equal to `CheckedEquality::schedule()` of the
   `CheckedEquality` that descriptor admits, both compared against values the
   test holds, never against values parsed out of the generated source.
3. Inspect each refusal: its typed cause, that the item's symbols are absent
   from the generated source, that its siblings are unchanged, and that the
   three upstream blocker wire values (filament-spec-language#120, filament-contract-runtime#34,
   filament-spec-language#121; the first names a closed issue) are distinct values rather than one reason. Assert
   the invalid-target reference composite in its own package is refused at
   Contract IR's strict reader as `InvalidPackage/InvalidDerivedShape` at its
   reference type node id; assert the valid-target reference equality with an
   ineligible operand in a second package is refused there as
   `IllTyped/OperatorIneligible` at the offending argument. Neither refused
   package enters CG. In a separate admitted package, retain the reference-bearing
   record whose reference targets a permitted model object type, and retain its
   unchanged healthy sibling. These controls follow Contract IR's
   `CompositeTypeForm::Reference` target check in
   `crates/filament-contract-model/src/checked_package/v2/derived_keys.rs`,
   `check_conforming_reference` in
   `crates/filament-contract-model/src/checked_package/v2/operations.rs`, and
   `ModelRefusal::ineligible` in
   `crates/filament-contract-model/src/checked_package/v2/model_members.rs`.
   Assert the generated source contains no `unwrap`, `expect`, panicking index or
   charge or pair-count literal, and that the crate manifest declares
   `publish = false` and the runtime dependency (the git source CG's own `Cargo.toml` names, byte for byte)
   with the `exact` feature only for Runtime residue; direct exact/FSV and
   equality's root replay dependency come from the same profile authority.
4. Generate the corpus crate at test time, compile it with the agreement cases
   as its integration test, and execute it on the corpus vectors. For each vector compare the `Outcome<bool>`, the admitted
   charge sequence and the consumed counters against a direct call to
   `TypeEnvironment::check_equality` and `CheckedEquality::evaluate` on an
   environment, operands **and descriptor** constructed in the test from the
   request, not by or from the generator. No comparison with the FSL value
   authority runs here (FR-014-AC-47). The descriptor
   is the thing an emitter mutation changes, so reading it back out of the
   generated crate would make the comparison follow the mutation and be
   vacuous; it is held by the test.
5. Re-execute every vector with a denial injected at each of
   `equality.plan-form`, `equality.plan`, `equality.pair`,
   `equality.result-retain` and each conversion charge point in turn; confirm
   `Outcome::Incomplete` naming that point and that the denied charge was not
   applied — every counter equal to those of the same run stopped immediately
   before that point, not to the counters at entry.
6. Call each generated oracle whose operand types reach a declaration key with
   a genuine preparation recipe whose environment is privately replaced before
   its owner type checks (no public raw wrapper/index constructor): an
   empty environment, and one omitting a key its operand types reach, and one
   declaring that closure under a different key; confirm `Outcome::Refused(Refusal::CheckedInvariant { cause: CheckedInvariantCause::GeneratedTypeCheckRejected { cause } })`, where `cause` is the original `IllTypedCause` retained from owner `Refused(IllTyped)`, no panic, and no charge
   admitted on the `Meter`. Assert that the emitted preparation's `try_check_type` calls
   and retained semantic-refusal state decide it, by confirming the same environments pass `check_equality`: that
   call uses the same genuine enum index and consults the environment through `contains_ieee`, which returns
   `false` for a composite key the environment does not hold, and
   `CheckedEquality::evaluate` takes no environment at all — so without
   the owner type checks these vectors complete with a Boolean.
7. Request one node twice in one request under descriptors differing only in
   `EqualityOperator`; confirm both generate under distinct readable symbols,
   each built from its own operator's stem, that both are
   marked `caller_declared`, and
   that their outcomes are complementary on a vector whose operands differ. This
   is not the duplicate case of step 1: a duplicate is one node id under one
   descriptor.
8. Through unchanged genuine source, checked package and admitted context,
   generate an equality over a tuple whose bounded member types name their
   `bounded_domain` nodes (FR-018-AC-16). Preserve position order and exact
   Int[-100,100], Text[0,16;nfc], Decimal[-100,100;0,0;nearest-even] and
   Rational[-10,10;1,1] reconstruction. With a second `text_bounds` over the
   same text scalar, independently select either genuine text member and
   assert only its own bounds are reconstructed, never the sibling's.

   At the explicitly private resolver seam, retain both numeric member forms:
   each bounded-domain reference and each corresponding base-scalar reference
   generate identical source for the exact original values, position order
   and decimal rounding. Retain the precise wrong-form control (`text_bounds`
   over Integer) as MissingBound(integer_range), naming the original bound;
   retain unsupported `bounded_domain` over boolean, enum and record bases,
   naming each bound, with no emitted code and unchanged healthy siblings.
   These private controls do not claim public source/context admission for
   either a rewritten tuple or its malformed variants. Keep the separately
   exercised wrong-form wire control's exact actual reader code, cause, path
   and locus; it is not public MissingBound acceptance. Retain the existing
   float-rounding reader refusal as OperatorIneligible. These stage allocations
   do not alter unbounded Integer member/sibling association semantics.

   For FR-018-AC-14, separate bound reconstruction from intake and defensive
   controls. First read valid `integer_range` and `collection_bounds` nodes
   whose bodies contain exactly `min` then `max`, each a canonical integer
   literal typed at the owning Integer node. Through normal lowering and
   public generation, verify the exact original bound values and domains;
   do not widen, reorder or substitute them. Keep the existing missing-bound
   request/root-selection controls unchanged.

   At Contract IR intake, independently reorder these bindings, replace one
   with a bare literal, remove one, repeat one, and introduce an unlisted name.
   Use an ungrouped bound node in otherwise valid wire. Refresh the
   package-level canonical identity and matching identity-projection mirrors
   while retaining the offending node key, so earlier identity checks do not
   mask the derived closed-shape refusal. Do not ask a candidate-key helper
   to manufacture a key for an invalid closed shape.
   Require its `invalid_package` / `stale-node-key` refusal at the offending
   node's `node_id`, with no admitted package. These rejected inputs never
   call public CG generation and have no CG `UnreadableBound` disposition.
   Do not attach an unrelated genuine context to claim a later refusal.

   Retain private CG bound-parser/type-resolution tests with the same precise
   malformed-bound assertions as defense against inconsistent internal input;
   label them separately from the public valid-bound and IR-intake controls.
   A private defense does not supply public-generator acceptance credit for
   an input the reader rejects. This stage split applies only to
   `integer_range` and `collection_bounds`. For `rational_range`,
   `decimal_range` and `text_bounds`, preserve named lookup in any admitted
   order and each genuinely reader-admitted unreadable-bound negative; do
   not infer their admission or reader refusal from the two closed forms.

9. Emitted-source scan (FR-018-AC-17). Read the `src/lib.rs` that
   `generate_composite_equality_oracles` returns for the step 1 package and assert
   zero occurrences of the panic tokens of step 11, no `.ok()`, `.unwrap_or(` or
   `.unwrap_or_default(`, and no `[` index or slice expression directly after an
   identifier character, `)` or `]`. Assert `rebuild_integer`, `rebuild_interval`
   and `rebuild_rational` return `Result<_, exact::Stop>`, `rebuild_decimal`
   returns `Result<_, EnvironmentError>`, and `rebuild_text` and
   `rebuild_cardinality` return `Result<_, ReconstructionError>`, every call of one is followed by `?` or a
   `match` whose `Err` arm yields `EnvironmentError::Reconstruction` without
   calling the oracle, and `EnvironmentError` has the
   typed variants required by FR-018 Outputs, including `Declaration` retaining
   FSV `EnvironmentFailure`, `Stopped(exact::Stop)` and
   `Reconstruction(ReconstructionError)`.
   `ReconstructionError` has the unit variants `Integer`, `Interval`, `Rational`,
   `Decimal`, `Text`, `Cardinality`, `Enum` and `Composite`. Inspect the emitted
   oracle separately: a wrong prepared binding, expected package identity or
   context requirement, or a wrong admitted-context package identity yields
   `Outcome::Refused(Refusal::CheckedInvariant { cause: CheckedInvariantCause::GeneratedDescriptorReconstructionFailed })`
   before any charge. Inspect the emitted composite lookup: an invalid retained WireNodeId literal or a successful
   genuine lookup whose record/tuple form or qualified name disagrees with
   the retained recipe returns `Reconstruction(Composite)`. Facade Unknown,
   Foreign and WrongKind retain `Lookup` and their owning details; missing
   context, package mismatch and FSV environment admission keep their separate
   typed errors. No key is constructed or substituted. Keep this structural
   defense distinct from public admission or execution credit. Assert no call of `IntegerInterval::new`
   or `::construct`, `RationalDomain::new` or `::construct`, `TextType::new`,
   `CardinalityBound::new`, `DecimalType::new` or `::from_bounds`,
   `Integer::parse_canonical` or an integer `.parse()` appears outside a
   reconstruction helper. Assert `rebuild_integer`, `rebuild_interval` and
   `rebuild_rational` hold no `map_err` and no `ReconstructionError`, so a stop is
   never mapped to it; assert `rebuild_decimal`, `rebuild_text` and
   `rebuild_cardinality` each map a domain refusal to exactly their own
   `ReconstructionError` variant through one `map_err`, with no other variant.
   Assert none of the six uses `or_else`, `or`, `ok`, `unwrap_or`, `map_or` or
   `match`, and show by hand-written snippets (a mapped stop, a wrong variant, a
   silent widen, a swallowed failure) that the check names each departure. No
   valid request makes a reconstruction fail, so the failure path is verified
   structurally here and not by execution.
10. Render unit test (FR-018-AC-18). In the `#[cfg(test)]` tests of
    `src/oracle/equality/mod.rs`, call `render_value_type` with
    `ValueType::Quantity` and with `ValueType::Reference` and assert each returns
    `Err(RenderError::UnsupportedValueType { family })` with `family`
    `"quantity"` and `"reference"` respectively. Then feed a `RenderError` through
    the item-boundary mapping and assert it yields
    `CompositeEqualityRefusal::Unsupported` with `node_tag` equal to `family` and
    `unsupported_node_id` equal to the item's expression node id (for an operand
    type and for a composite declaration alike), with the
    item's siblings unchanged. Feed a `RenderError::Generation` carrying
    `UnknownRuntimeVariant` through the same mapping and assert the whole call
    fails with it. A public-API request cannot reach either arm: a
    quantity operand is refused earlier as `CompositeEqualityRefusal::Unsupported`
    and a reference operand by Contract IR, which AC-7 already covers.
11. Generator-source scan (FR-018-AC-19). Read the non-test text of
    `src/oracle/equality/mod.rs` (comments and every `#[cfg(test)]` item removed
    wherever the item sits, string literals kept), assert the scan removed the test
    module and nothing before it, and assert zero panic tokens as FR-018-AC-19
    defines them: `unwrap`, `expect`, `unwrap_unchecked`, `unwrap_err`,
    `expect_err`, `unwrap_err_unchecked`, `panic_any` and `resume_unwind` however
    written (including `Option::unwrap` and `.unwrap ()`), the macros `panic`,
    `unreachable`, `todo`, `unimplemented`, `assert`, `assert_eq`, `assert_ne`,
    `debug_assert`, `debug_assert_eq` and `debug_assert_ne` in any delimiter form,
    and `abort` anywhere but as a method call. The scan is shown to name each spelling by
    the TC-024 panic-scan snippet test, which shares it.
12. Lowering byte-ceiling failure (FR-018-AC-20, IR-547). Read a package whose lowered contract
    package for the call is longer than its checked package under a byte ceiling that admits the
    checked package and is one byte below the canonical length of that lowered contract package,
    and request every node: every item is refused `LoweringByteLimitExceeded` with `limit` equal to
    that ceiling and one shared `consumed`, none `LoweringWorkExhausted`, and none generates. In
    the equality module's `#[cfg(test)]` seam, hand its `Failed` arm hand-built records: `bytes`
    gives `LoweringByteLimitExceeded` with the record's `limit` and `consumed` (the per-node case of Contract IR FR-038-AC-95, not
    reachable through the public API); `work` gives `LoweringWorkExhausted`; each of
    `nodes`, `edges`, `occurrences` and `diagnostics` gives `LoweringLimitUnrecognised` with that
    snake_case `limit_kind`, with no panic and never `LoweringWorkExhausted`.
13. Declaration closure (FR-018-AC-21, IR-264). For every item of the bounded corpus (the
    `bounded` source case: a record with an optional field under both operators, a tuple, an
    option, a nested option and a union `Empty | Flag(Boolean) | Both(Boolean, Int[0, 2])` over Boolean and
    `Int[0, 2]`), read the claim-map entry's closure (each declaration's
    key, form, members in declaration order with name, presence and type, a union member's ordered
    payload types, empty for a nullary member, each leaf's family and declared bound) and the
    operand comparison types, and compare them member by member with the declarations and the
    prepared operand types of the `TypeEnvironment` the item's generated environment constructor
    returns, held by the test and not parsed from the source. Hand the comparison a closure that
    dropped a member, narrowed a bound, read an optional member as required, reordered members, or
    dropped a nullary union member or a payload position, and read each fail.
14. Totality and schedule over the refinement domain (FR-018-AC-22, partial, IR-264; the union item waits on QSL-2249, owner titan:QSL:code, not landed, and the CG native domain run follows, planner to assign; the sampled selector is exercised for the record item). For the
    record, tuple and option items of step 13, whose declared integer ranges are chosen so the
    domain fits the case cap (both Booleans, an integer range of three values, every presence
    state of an option and of an optional field), enumerate every operand pair of that domain, the
    whole of it, and call each generated oracle with its own environment and a `Meter` whose
    limits are all `u64::MAX`: read `Completed` with the FSpec FR-149 verdict computed by the test
    from the values, the admitted charges `equality.plan-form`, `equality.plan`, one
    `equality.pair` per node of the occurrence-pair tree counted by the test, then
    `equality.result-retain`, and no `Refused` or `Incomplete`.
15. Independent closure (FR-018-AC-23, IR-264). For each item of step 13 and for the retained
    `option` case of step 1 (`Option<Int[-100, 100]>`), read the package's declared types through
    Contract IR's reader, not through the generator, and compare member names, presence, union
    payload types, the operand types and each integer leaf's inclusive bounds with the claim-map
    closure; then hand the check a closure that dropped a member (a nullary union member and a
    payload position included), one whose bound was narrowed by one (in a record member, an
    option's payload and the retained case), one that read an optional member as required, one that
    lost a nested option layer, one that read an option as its payload, and a record operand
    replaced by a scalar, and read each fail. A reconstruction that narrowed an integer bound or
    read `T?` as `T` is run as a source mutant and read to fail through the package read.
16. Recursive records and authoritative shape reads (FR-018-AC-24, AC-26 and AC-27, planned,
    IR-643). Read the authoritative FSpec
    `proposals/checked-package-v2/fixtures/positive-recursive-records.json` through Contract IR's
    strict reader, without copying it into this repository. Preserve exact
    admission and inspect the original List `next` binding: its value is an
    aggregate with one `optional` binding to the Option node, whose sole
    payload reference returns to List. Inspect Tree `kids`: its direct
    reference targets `collection_bounds`, whose `semantic_type` names a
    Sequence with only the Tree element reference; the named bounds are [0,3].
    A skipped external check, including FSPEC_REPO being unset, supplies no
    conformance or public-generation credit.

    Independently author authentic source with these same List/Tree shapes
    and equality expressions. Compile it through `compile_admitted`, read and
    normally lower its unchanged checked package, and generate both items
    with that package's own genuine context. Assert termination, exactly one
    optional `next` field with the source List's genuine NodeKey, and Tree
    `kids` with that source Tree's genuine NodeKey and exact [0,3] bounds.
    Preserve each source's original identity and context binding: this is a
    separate public positive, not the original FSpec fixture or an appended
    fixture package authenticated by its old identity. Retain the exact
    fixture-shaped reconstruction assertions at the separately labelled
    private type-resolution seam, including optional presence, both record
    keys and cardinality; these do not supply public-generation credit.
    At the equality module's type-resolution seam, make separate synthetic shape mutants without
    altering or copying the fixture: remove or rename the nested `optional` binding, add a second
    nested member, redirect it to a non-option node, make the bound's `semantic_type`
    non-sequence, remove or
    duplicate `min` or `max`, and make either bound non-integer; each affected item receives its
    typed malformed or bound refusal with no symbol while an unaffected sibling generates.
    The four malformed optional-wrapper mutations above are private defense
    controls: preserve exact `MalformedComposite`, no generated symbol, no
    silent reinterpretation as required, and the healthy Tree sibling. They
    are not a claim that the checked source emitter can produce those
    inconsistent wrappers or that they satisfy public genuine-context
    preconditions. The owning emitter derives the one valid wrapper from
    admitted `Presence::Optional`; keep the genuine public List/Tree positive
    controls, original key/source/context binding and field assertions intact.
    For any additional malformed source/wire intake control, assert its real
    owning refusal under that control's prerequisites, before CG; do not invent
    a common intake diagnostic or a source spelling for every internal mutation.
    These intake controls do not discharge the private parser assertions.
    The `collection_bounds` malformed-name/order/shape controls at this private
    seam are defensive parser evidence, not public-generator acceptance;
    step 8 owns their separate IR-intake refusal and valid-bound controls.
    The optional-wrapper defenses have their separate allocation above;
    this change does not reclassify the cycle controls.
    At the equality module's type-resolution seam, supply separate synthetic graphs with `Option`
    referring to itself and `Sequence` referring to itself, so earlier package admission cannot
    mask the resolver behavior. Assert each returns `TypeResolutionCycle` with the repeated node
    id, emits no symbol, and leaves a healthy sibling generated; run these cases in a subprocess
    so a stack overflow or abort is observed as a failed test rather than killing the test runner.
17. Type-resolution work (FR-018-AC-25, planned, IR-643). At that same seam, use an acyclic
    walk whose roots and references across both operands and every conversion target total
    exactly 65,537 entries, with a valid terminating leaf and a healthy sibling. Assert
    the first item refuses `TypeResolutionWorkExhausted { limit: 65_536, consumed: 65_537 }`,
    emits no symbol and leaves the sibling generated; a separate walk totaling exactly 65,536
    per-item entries across every operand and target does not receive the work refusal. Count
    root entries and followed member, option and collection references and bounded-domain
    `semantic_type` edges, including both operands and conversion targets and a repeated
    reference to a previously resolved node, in a short mixed-shape case against a counter
    observed at the seam. Confirm the over-limit case uses the type-resolution refusal, never
    `LoweringWorkExhausted`. Run the long chain in a subprocess to detect stack exhaustion.
    The seam supplies a synthetic lowered graph,
    so Contract IR's separate lowering ceiling does not preempt this check.
18. Deep type walk (FR-018-AC-28 and AC-29, planned, IR-511). At the same
    synthetic lowered-graph seam, construct an admitted 100,000-entry acyclic
    chain and an equivalent shallow declaration closure. Run resolution in a
    subprocess on a 512 KiB stack with `cg.equality.source_bytes` raised to
    the measured flat source size throughout: first with the default
    type-resolution work limit, then with a caller-selected work limit exactly
    equal to its entries, then one below.
    Assert the first denied counts, a completed oracle with the shallow case's
    result, and absence of any depth refusal. In separate cyclic fixtures,
    place the repeated entry immediately below and at the work boundary;
    assert `TypeResolutionCycle` after a successful entry charge and
    `TypeResolutionWorkExhausted` at the denied entry, respectively. In every
    refusal case, assert a healthy sibling generates unchanged and no refused
    item emits a symbol.
19. Source bytes (FR-018-AC-30, planned, IR-511). Measure the flat Rust
    source required for the 100,000-entry closure. Run once under the
    1,048,576-byte default and assert `SourceTooLarge` names that effective
    limit when exceeded. Raise the caller byte limit to the measured count,
    generate and compile the complete crate, then lower it by one byte and
    assert refusal before publication with no partial artifact. Inspect that
    the generated type declarations have constant nesting per source item,
    each module fits the publication artifact limit, and the bundle fits its
    own byte limit.
20. Work-limit representation (FR-018-AC-31, planned, IR-511). Supply
    `u64::MAX` as the type-resolution work limit and assert
    `InvalidTypeResolutionWorkLimit` before lowering or any item charge.
    Supply `u64::MAX - 1` to a counter seam at its last admissible unit and
    assert the first denied `consumed` is `u64::MAX`, without wraparound.
21. Direct unsupported roots (FR-018-AC-32). Admit formula, fairness and case
    roots through Contract IR's public V2 reader, using FSpec FR-370/FR-440
    for formula/case shapes and Contract IR FR-038-AC-107 for fairness. Request
    each with a supported equality sibling. Compare the requested claim id
    with the IR equality-profile lowering record: if it is `Unsupported`,
    compare the refusal's first unsupported reachable id and tag with that
    record; if a case root lowers, assert the root id and `expression` tag.
    Assert one `CompositeEqualityRefusal::Unsupported` claim, no generated
    symbol, no panic and no omitted claim. Compare the sibling's claim and
    source bytes with a run without the refused request. As a separate
    control, request a temporal clause whose closure reaches a formula or
    fairness node and assert its existing QSL-121 blocker.

### Package-bound enum migration controls

Use authentic retained FSL source, original dependency provision and original
request stage/replay limits. Call root `compile_admitted`, check the emitted
and context package identities against the original checked-package identity,
strictly re-read emitted bytes and compare the complete package with the
original. Preserve original source-byte/owner and library-lock authentication;
only a successfully authenticated request exposes `admitted_context()`.
Exercise malformed source and dependency input (Package), FSL stage and
above-reader resource refusal (Resource), a subsequent IR read stop
(PackageReadLimit), and the typed internal Fault path;
none exposes a partial successful context. Do not widen the current imported
context guard without retaining its original admitted dependency packages.

Run the real generated `environment_symbol(Some(context))` and
`oracle_symbol(prepared, left, right, meter)` ABI, with ordered and unordered
enums including unused cases and a parameter without member literal nodes.
Check canonical positions and original member identities against genuine
facade/FSV values. Use same-spelled cases under distinct declarations to
expose conflated identity. Reject a different package context before lookup;
reject a different item/descriptor prepared wrapper before charging. Exercise
Unknown declaration, Unknown case and Foreign direct/transitive dependency
identities, preserving typed owning fields. A raw caller-built member index
cannot satisfy the public ABI. Test-only inconsistent reconstruction must
produce the specified typed error, never a default or empty index.

Retain the empty/missing/wrong-key environment controls of step 6 and every
charge-stop vector of step 5 with the same genuine index. Mutate generated
operator, descriptor and case lookup independently so direct-vs-generated
agreement fails. Check deterministic bytes and claim order after context
threading, with no NodeKey constructor/decoder, generated nominal preimage,
hash or ordinal-as-identity in emitted source. All helpers/modules receive
the same actual optional capability, with genuine Some on nominal paths; retaining one only on the planning side is a failing
control. Source compilation occurs before oracle invocation, and the
emitted oracle remains the implementation under test.

The enum-only lookup cannot issue record/tuple keys. Record the missing
owner lookup/preparation capability separately until it exists; preserve all
original closure/cycle/bound/collection corpus requirements rather than
accepting an Unsupported regression or synthetic key. Manifest/scratch checks
cover equality's root replay dependency and scalar Boolean/integer proof
bodies with a legitimate empty index and no added replay compile leg.
Native enum results are not TC025/TC027 healthy/mutant proof receipts, and
those original proof domains and controls remain unchanged.

### Optional standalone capability controls

Keep the native authenticated preparation above mandatory and unchanged:
its successful request always supplies Some. Separately exercise standalone
IR generation with Option context. With None, use reader-admitted
non-nominal primitive and nested Option/Collection closures and verify their
exact original successful behavior, descriptors, values/domains and charges.
Retain the exact conversion FormMismatch("conversion") and quantity
Unsupported("quantity") IR negatives where they need no nominal key; do
not substitute a numeric source fixture for a retained conversion node or
claim the unavailable source quantity declaration compiled. None is neither
source authentication nor an empty nominal capability.

Cover None at nominal identity reconstruction from each left/right operand
source, each primitive-source nominal conversion target and nested
Option/Collection enum types. After the separate genuine record/tuple lookup
capability exists, cover its fields and recursive closures too. Assert
MissingAdmittedContext names the first actually reached nominal declaration,
with no fabricated key, fallback index, Unsupported substitute, missing
member or partial publication. Preserve the existing charged traversal,
first-error/cycle/work precedence, deterministic order and sibling isolation;
capability demand must not become an outer-tag or complete-context pre-scan.

Pass Some of a genuine wrong-package context to primitive-only, nominal and
empty standalone requests. After existing setting/accounting checks, each
must fail the global context guard before classification. Both primitive
and nominal emitted constructors reject that Some, while a context-free
recipe can prepare with None. Nominal emitted preparation with None gives
the typed missing-capability error before lookup or partial publication.
Equality's typed Option ABI may still name root replay in its manifest;
ordinary scalar proof manifests and bodies do not acquire that dependency.

After complete zero-enum closure resolution only, require a private empty
index. Reached enums must still include every genuine case, used or not;
failed lookup, missing context or a stopped walk never proves zero enums.
For wrappers prepared with None and Some, retain expected package/item/
descriptor binding and the complete index privately. Exercise wrong binding,
present-context mismatch, missing context in a nominal recipe, and private
environment-only faults; assert invariant refusal before any meter charge.
Execute the left-before-right preparation type checks and retained semantic
refusal handling, then same-index check_equality and evaluate on the valid path. No raw caller index or public unchecked wrapper is added.
These controls change neither the merged AC-14 bound-intake split nor the
original TC025/TC027 domains, harnesses or proof obligations.

### Direct Integer root and asymmetric descriptor control

Use the genuine source fixture with `a: Int[0,9]` and `b: Integer` and its
reader-admitted graph, preserving the original package/lock/source bindings
for any native route. Assert a's parameter semantic_type names its own range
and b's names canonical base Integer, which is also that range's base. The
standalone descriptor uses the actual left/right source IDs and an independent
caller-selected Integer conversion target for the left. Reconstruct direct
base Integer sources/targets as unbounded and the explicit range as [0,9],
without adopting the sibling's bound. Compare generated/native behavior over
the original domains, including right values outside [0,9], and preserve the
refusal of a narrowing conversion from unbounded Integer. Keep charges and
descriptor order unchanged and derive the native expectation from the request,
not generated Rust.

Inspect whether the genuine graph actually retains a convert node. If source
`convert<Integer>(a)` is erased, this is the parameter/asymmetric caller-target
control of AC-3/AC-43, not proof of AC-15's conversion-reference branch.
Retain the exact admitted-IR conversion-reference assertion independently,
using the correctly scoped standalone capability without claiming unavailable
source emission. The existing AC-16 numeric member/base equivalence assertions
remain exact at the private resolver seam allocated by step 8; the public
bounded-member positive uses the owner's genuine bounded-domain references.
Record/tuple member semantics stay unchanged. Their unresolved genuine member
bound association must not be filled by guessing lexical ownership or adding
a public descriptor field; this control is direct-root-only.

### Inline Integer literal operand controls

For FR-018-AC-47, compile a genuine FSL source containing a closed Integer
equality over two inline literals. Read its unchanged checked package through
Contract IR and select the emitted `binary` expression and the authentic
Integer type node. Confirm the admitted `CheckedTerm::Literal` operands retain
that type node id. Give CG a descriptor naming it on both sides and require a
generated claim and oracle. Execute the generated oracle on an independently
supplied Integer pair and compare its completed Boolean result with direct
runtime equality for the same pair and operator; the generated source or its
claim map is not the expected-value oracle.

Keep the admitted package fixed and change one descriptor source type to a
different admitted type node. Require `OperandTypeMismatch` at that position,
with `found` equal to the original literal type id, no symbol for the refused
item, and the healthy original item unchanged. This control fails if CG reads
the descriptor or the literal's syntax in place of IR's retained type id. A
literal inside a nested conversion is outside this direct-operand control;
the independent conversion-reference controls above remain required.

### Admitted Union consumer controls

Planned host verification for FR-018-AC-44 (IR-17): compile authentic source
through root `compile_admitted`, strictly read and normally lower its unchanged
package, then generate equality with that package's genuine context. Include
two distinct same-shaped unions, a member without payload, record payloads
and a nested-Union payload. Independently read the facade declarations and
compare closure keys, settled nodes, member bindings and member/payload order.
Inspect emitted preparation for original-node lookup, declaration/type use of
`key()` and `seal_union_verified(key(), node(), cloned member() bindings)`;
a Union enum spelling alone does not discharge the criterion.

Construct the in-process environment through public FSV/kernel APIs from those
same owner declarations and bindings. Seal every Union after closing the full
environment and admit values of every member, nested unions included. Compare
with independent genuine owner-context values and retain the owning refusal
for values from the other same-shaped union. Exercise missing and wrong
context, Unknown/Foreign/WrongKind lookup, and private name/form or omitted/
altered-seal faults at their actual boundaries. Assert typed causes, no
successful prepared wrapper or equality-meter charge, no symbols for a refused
item and unchanged healthy siblings for per-item failures. Wrong-package
context still fails the whole request before classification; retain existing
charged traversal and first-error precedence.

These host controls are planned consumer evidence only; they do not qualify
execution of the emitted crate, native agreement or Kani. Existing AC-10,
AC-11 and AC-17 host controls, AC-18/AC-38 Quantity negatives, and all original
native and proof procedures remain unchanged.

### Admitted unit-table metadata controls

Planned host verification for FR-018-AC-45 (IR-17): compile genuine source
through root `compile_admitted` declaring dimension `Length`, units `m` and
`km` with `unit km : Length = rational(1000, 1) * m;`, an additional declared
but unused unit, direct Quantity parameters, a nested Quantity member, and an
independent supported Boolean or Union equality. Preserve the original source,
package and genuine context. Read expected unit entries and their owner-issued
identities independently from that original context's public facade; construct
no replacement IDs or table. Include a unit absent from the emitted graph so
reconstructing a table from reached graph nodes cannot satisfy this check.

After the existing guards, inspect the generation-time environment's retained
unit entries against the complete original context table, including the unused
unit. Inspect emitted environment preparation for attachment of the original
context's complete `unit_table().clone()` at the equivalent post-guard boundary.
Deleting either attachment must fail its corresponding check. Source inspection
is evidence of the emitted recipe only; do not report it as execution of that
constructor. These controls do not repeat FSL's unit-conversion suite.

Retain valid context-free `None` construction for non-nominal supported items
and the existing wrong-package whole-request refusal before reconstruction or
metadata attachment. Request both direct and nested Quantity items alongside
the healthy sibling, with the genuine context and where the existing
context-free negative path applies. Assert their unchanged typed
`Unsupported("quantity")`, refusal precedence and absence of symbols; compare
the supported sibling's disposition and generated source with its isolated
run. Do not replace Quantity refusal with missing-context or package-mismatch
errors, or accept a positive Quantity equality merely because metadata exists.
Keep AC-18/AC-38 and all original native and proof procedures unchanged. Tests
implementing these planned controls bind FR-018-AC-45 on `#[test]` items through
the repository's trace attribute convention; no executed-test claim is made
by this procedure amendment.

## Expected Results

The source scans find zero panic sites, and the render function returns a typed
error for a quantity or reference type rather than panicking.

Direct formula, fairness and case requests have one typed unsupported claim
apiece, with request identity distinct from IR's causative node when they
differ. No refused item contributes source, and the healthy sibling is
unchanged; the temporal-clause control remains blocked on QSL-121.

The invalid-target reference composite's package is refused by the strict
reader as `InvalidPackage/InvalidDerivedShape` at its reference type node id.
The separate valid-target ineligible reference equality package is refused
there as `IllTyped/OperatorIneligible` at the offending argument. Neither
becomes a CG blocker. The independent admitted package retains its
reference-bearing record, whose reference targets a permitted model object
type, and its unchanged healthy sibling.

Every admitted shape and schedule is generated; every refused item is absent
from the source and carries its own typed reason; bytes are identical across
runs and orderings; each entry's recorded descriptor and schedule equal the
request's and `CheckedEquality::schedule()`; all three executions agree on every
vector's outcome, charges and counters; every injected denial yields
`Incomplete` at its point without applying that charge; a foreign environment
refuses as `CheckedInvariant` without panicking and without charging, decided by
the emitted preparation type checks and retained original semantic cause;
the two operators generate under distinct
symbols with complementary results and one `caller_declared`
mark; and the generated crate
compiles with `publish = false` and no charge or pair-count literal.

The recursive List and Tree items generate; unclosed option and sequence cycles
return the typed cycle refusal, and an over-budget acyclic type walk returns the
typed work refusal with the failed-entry count. Neither case aborts or starves a
healthy sibling. Steps 16 and 17 remain planned until their executable tests land.

Operand construction is the corpus's work, not the generator's: the composite
and collection values compared are built by the runtime's own FR-008
constructors, so a set's or bag's retention order is never a choice the
generated code makes. For the same reason the schedule the runtime selects and
the pair count `plan_equality` forms are not separately asserted: the generated
function is a delegation to `CheckedEquality::evaluate`, so both are fixed inside
the runtime and step 4's charge-sequence comparison already covers them. What
this test asserts about them is what the emitter chooses — the descriptor and
schedule the claim map records, in step 2.

No vector produces `Refusal::ForeignReference`: reference operands are excluded,
so `CheckedInvariant` from step 6 is the only run-time `Refused` a generated
oracle here can yield.

Steps 13 to 15 (FR-018-AC-21 to FR-018-AC-23, IR-264) are implemented as stated in their steps and narrow the paragraph above
for the shapes they cover: for a record, tuple or option over Boolean and bounded-integer leaves
the pair count is asserted, against a count the test makes from the values by FSpec FR-149's
occurrence-pair rule and not from the runtime, because the shadow of FR-015-AC-69 models exactly
that count and the refinement obligation of FR-028-AC-15 compares the oracle with it.


### Fallible generated comparison-type preparation (IR-1400)

This extension verifies FR-018-AC-48 and FR-018-AC-49. It changes the emitted
preparation error boundary without changing the original semantic refusal
reported by the oracle.

1. Generate and compile a genuine admitted equality item. At the emitted
   preparation's actual FSV type traversal, deny a real allocator reservation
   with the owner allocator test tool. Assert `EnvironmentError::TypeCheck`
   retains `Allocation` and the actual request class/unit/amount unchanged;
   no prepared wrapper or equality-meter charge is published. Release denial
   and retry successfully. Verify by source inspection that Capacity uses the
   same direct owner-error move; do not fabricate a reachable sizing overflow.
2. Use private preparation faults for an empty, missing-key and wrong-key
   environment. Assert the owner semantic `IllTyped` is retained, and oracle
   execution returns the original `GeneratedTypeCheckRejected` cause without
   charging. Retain all existing package/context/item guards.
3. Make the left comparison type semantically invalid while the right traversal
   would incur the allocator denial. Assert the left owner refusal wins and the
   right traversal is not attempted. With an eligible left, check right semantic
   refusal and native-failure handling separately. Healthy generated equality
   still agrees in completed value, ordered admitted charges and counters.
4. Keep the prepared state private and bind these tests to the actual new ACs.
   Native component execution may validate the emitted boundary independently
   while genuine IR admission is blocked, but it grants no genuine-source or
   full acceptance credit until the original owner path executes.
