---
id: FR-021
title: "Generate exact complete-V1 function-application oracles"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-014
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-018
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-322
    type: references
  - target: ix://agent-ix/filament-contract-runtime/FR-275
    type: references
  - target: ix://agent-ix/filament-specification/FR-460
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-030
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-036
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-035
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-038
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-485
    type: depends_on
---
# FR-021: Generate exact complete-V1 function-application oracles

## Description

When a caller supplies an admitted `filament.checked-package/v2` package, function
bindings and requested `call` nodes, the generator shall classify the admitted
expression-node graph, build a deterministic, target-neutral instruction
schedule for each admitted body, and record one generated or typed-refused
disposition per item. The schedule preserves V2 operation identity, operand
order, value/result types, function binding, and source occurrence identity;
it states no charge amount and executes no operation itself. Its body analysis
and schedule emission use charged iterative walks and no fixed depth limit.

The current Contract Runtime `exact` implementation and its emitted host
closures are historical witnesses, not this requirement's target ABI. Contract
Runtime [FR-275](ix://agent-ix/filament-contract-runtime/FR-275) deletes that port.
FSL [FR-485](ix://agent-ix/filament-spec-language/FR-485) specifies the permitted
`fsl_replay` route to acquire a checked closure, select an admitted callable,
register a generated body and apply it through one `filament-eval` session.
The FSL facade API is delivered on FSL main by merged PR #1483; its
filament-eval root-call-site behavior is specified by FR-262. The CG concrete owner-path consumer acquires the original checked closure,
compares its retained canonical package bytes with the separately admitted IR
package, selects its callable and registers the generated body through this facade. FSL arch-lint T12-A still bars CG from fsl-eval and
checker internals, and CG names `fsl-package` only for the types that layer owns, such as
`ObligationIdentity`; CG shall use only the FR-485 facade
for checked-closure acquisition and application, not RT's port or those
internal modules (FR-014-AC-47).
The generator shall not preserve the port through an alias, wrapper or compatibility layer.

This is the function-application slice of complete-V1 oracle generation.
[FR-014](./FR-014-exact-scalar-oracles.md) supplies scalar forms and
[FR-018](./FR-018-composite-equality-oracles.md) supplies equality forms.
FR-018's entry point still refuses `call` nodes; this entry point alone
classifies function application. Runtime outcome and charge amounts are not
decided here, and CG claims no agreement with the FSL value authority on them
(FR-014-AC-47; owned by filament-integration IR-842), while this requirement
decides the schedule's operand and call order.

### Static location records

The generator shall record each operation occurrence with a stable occurrence
ordinal, its function origin, a parent occurrence ordinal and the child ordinal
at which its parent reached it. The root has no parent. A location path is
obtained only on request by following parent links to the root and reversing
the child ordinals; it is never copied into every entry during generation.
Each record is constant-size apart from its existing source-node reference.
The map is independent of runtime location or loss reporting. A path request
is charged one work unit and its output bytes per traversed parent link, and
refuses at the first denied charge without a partial path. Dynamic
`Evaluation.location`/`.losses` behavior belongs to the FR-485 application
session; CG's current schedule and location map do not supply it.

## Inputs

- For the planned concrete FR-485 owner path, the caller supplies the
  `source`, `path`, `bytes`, `packages`, `dependencies`, `limits` and
  `replay_limits` required by FSL acquisition, alongside the CG request's
  admitted Contract IR package. These are inputs to the same FSL source,
  not a second checked graph reconstructed by CG. The delivered facade entry
  is `fsl_replay::acquire_checked_closure` with those seven arguments; it
  returns `Result<CheckedClosureCompilation, AdmittedRefusal>`.
- The declaring admitted V2 package's `package_id` has domain
  `filament.package.semantic/v2` and a lowercase digest. The requested V2
  function node id has domain `filament.checked-semantic-node/v1` and a lowercase
  digest. For FR-485 lookup, CG maps those exact domain and digest bytes to
  FSL's `DigestRecord` owner id and `WireNodeId`; it neither rehashes nor
  substitutes a domain, and a wire id alone grants no checked authority.
  FSL's lookup in the acquired checked closure is the authority for the
  callable. `CheckedClosureCompilation::handle()` exposes the opaque
  `CheckedClosureHandle`; `lookup_callable(owner_package_id, wire_node_id)`
  returns a `CallableSelection` or `CallableLookupRefusal`. An own function
  uses the admitted unit package id; an imported function uses its admitted
  declaring dependency package id.
- The direct `generate_function_schedules` API takes an admitted
  `CheckedPackageV2` read through Contract IR's strict reader. The package-backed
  `generate_exact_function_oracles` API takes an admitted `ContractPackageV1`
  from Contract IR's FR-330 lowerer and strict reader, the caller's complete
  root-position request, and exact positions for its declarations and call
  items. Both use the retained checked-V2 graph; neither adds an inline
  recursive V2 body form. FSpec
  [FR-322](ix://agent-ix/filament-specification/FR-322) fixes each body at
  schema depth and represents every nested composite subterm as a separate
  node reached by a `reference` leaf.
- For an `Unsupported` function-profile accounting record, the requested
  root's kind is an admitted fact only on the producer package or Contract
  IR's `read_with_source` handoff authenticated against the exact V2 source
  (FR-035-AC-27 through AC-30). The V1 wire records the first unsupported
  reachable node id and tag; those fields do not identify the requested
  root's kind. Plain strict `read` admits the V1 package but returns typed
  `NotAdmitted` for this view. After the existing duplicate, capability and
  item-precedence checks, an eligible selected item or declared body whose
  admitted `Unsupported` accounting record has `node_tag: "temporal"` and a
  `NotAdmitted` requested-root-kind view requires authentication. These are
  observable V1 facts; CG does not first try to identify formula, fairness or
  clause from the unavailable kind. For such a request,
  `generate_exact_function_oracles` shall return the whole-call
  typed `OracleGenerationError::UnauthenticatedRequestedRootKind {
  request_index, node_id }` for the lowest affected request index, independent
  of item slice order, before publishing a claim map, schedule or oracle.
  For a direct item, `request_index` and `node_id` identify its call-item
  driver request index and call root. For a declared body reached by a distinct
  valid call item, they identify the body's declaration driver request index
  and body root, not the affected call item's position or id. If multiple
  eligible positions need authentication, the lowest driver request index wins.
  Neither locus substitutes the first unsupported reachable node.
  A plain-read request without an eligible temporal-tag `Unsupported`
  record retains its existing disposition. Neither a represented term nor
  JSON inspection supplies the missing admission.
- Function bindings supplied with the request. Each binding names one admitted
  V2 `function` declaration node, whose own V2 body is the root, its function name,
  ordered parameter bindings to admitted `value` nodes of semantic form
  `parameter`, their declared type-node ids, and its result type-node id.
  The request does not insert these nodes into the package. A nested call's
  callee is argument 0 of a V2 `filament.op.function.call` application and shall
  be a `reference` to exactly the bound function declaration node; remaining
  arguments are V2 Member terms in source order. An item naming an unknown
  function retains `UnknownFunction`, and a body call to an unbound function
  retains `UnknownCallee`.
- A body graph rooted at each binding's `function` node body. An interior node is an
  admitted `expression` node whose Body is an `application` of an FR-014 scalar
  form, an FR-018 equality form or `filament.op.function.call`. Its value
  arguments are `literal` leaves or `reference` leaves to another expression,
  an admitted value node, or one of that function's bound `parameter` nodes.
  An expression reference may be reached from only one parent in this CG
  subset; a shared expression node is refused as `BodyMismatch` rather than
  given invented memoization or repeated-charge semantics. Parameter and
  immutable value leaves may be referenced more than once. Every referenced
  node, operand type and application result type shall match the admitted V2
  graph and the declared parameter/result types; a missing, cyclic or
  ill-typed edge is refused before schedule emission with its typed cause.
- Requested `call` items, each with an admitted V2 call node, a bound function
  name and its ordered source argument node ids. Their existing duplicate,
  ambiguous-name and missing-name rules continue to apply.
- A caller-selected `u64` per-function generation work limit covering graph
  analysis, schedule emission and compact location records; its default is
  65,536 units and its setting name is `cg.function.generation_work_units`.
  A caller-selected generated-source byte limit defaults to 1,048,576 bytes
  and has setting name `cg.function.source_bytes`. The caller may raise
  either to fit an admitted body.
- For a later full-path query, caller-selected query work and output-byte
  limits, defaulting to 65,536 parent links and 1,048,576 output bytes.
  Their setting names are `cg.function.location_query_work_units` and
  `cg.function.location_query_bytes`. They do not charge schedule generation
  and can be raised independently.

## Outputs

- A deterministic, unpublished Rust crate containing a flat SSA instruction
  table and operand tables in `src/lib.rs` or deterministic ordinal-range
  modules. Each instruction has one output slot, an operation tag, indices of
  previously defined operand slots, its V2 node id and one occurrence ordinal.
  The table contains no nested source expression or host-call closure. Its
  source bytes are bounded by the caller's generated-source byte limit; each
  module and the bundle remain within the publication artifact limits.
  The current schedule-only output contains no concrete callable Rust. A later
  concrete oracle shall use FSL FR-485 acquisition and application; this
  schedule requires no Contract Runtime `exact` dependency.
- A typed claim map with one entry per requested item: its existing request
  identity, ordering, package id, source map, reconstructed declaration
  closure, function binding and typed refusal, or a `Scheduled` disposition
  naming the root instruction slot. A concrete oracle symbol is never
  fabricated by a schedule-only result. CG emits no FR-485 owner-path oracle
  until the facade and CG consumer are implemented and verified. The planned
  concrete claim map retains FSL facade causes without relabelling them as
  identity mismatch. Its planned `ExactFunctionRefusal::{FacadeLookup,
  RegistrationNotAccepted, SelectionRefused, ApplicationBeginRefused}` variants
  each contain `cause_code: &'static str` and `detail: String`, never a FSL or
  leaf enum payload. The existing serde-tagged outer `code` field identifies
  the CG refusal variant; `cause_code` is a CG-owned stable string from the
  exhaustive mappings below, and `detail` renders the original typed outcome
  with `Debug`, including payload data such as `Foreign(package_id)`. The
  in-memory facade result remains typed until one private CG result-mapping
  function for its enum converts it to these serializable fields. Production
  and isolated variant tests call the same functions. No CG mirror enum or
  FSL/leaf `Serialize` derive is required. Each result remains a
  `ClaimDisposition::Refused` for the affected item, with no concrete oracle
  symbol or application charge.

  The `CallableLookupRefusal` mapping is `Unknown` to `lookup.unknown`,
  `Foreign(_)` to `lookup.foreign`, and `WrongKind` to `lookup.wrong_kind`.
  The `Admission` mapping is `Accepted` to no refusal, `RegistrySealed` to
  `registration.registry_sealed`, `CallableNotAdmitted` to
  `registration.callable_not_admitted`, `SignatureMismatch` to
  `registration.signature_mismatch`, and `DuplicateBinding` to
  `registration.duplicate_binding`. The `SelectionRefusal` mapping is
  `WrongAcquisition` to `selection.wrong_acquisition`. The
  `ApplicationBeginRefusal` mapping is `WrongAcquisition` to
  `begin.wrong_acquisition` and `Call(cause)` to the exhaustive `CallFailure`
  mapping prefixed by `begin.call.`: `Input` to `input`, `Fault` to `fault`,
  `Cancelled` to `cancelled`, `Storage` to `storage`, `Supplied` to `supplied`,
  and `UnsupportedHelper` to `unsupported_helper`. Each enum has one exhaustive
  match without a wildcard, so a new FSL or leaf variant breaks the build
  until CG assigns it a distinct stable code. The detail string does not
  decide the code and is not a second serialized cause vocabulary.
- A location map of constant-size parent-linked occurrence records as defined
  above, encoded as deterministic positional arrays with node ids in a shared
  dictionary so long field names and node ids are not repeated per record.
  The generator partitions ordinal ranges when one map artifact would exceed
  its publication byte limit. The record for a call point names its
  instruction slot; its full path is materialized only by a charged query.

## Behavior

- When body analysis begins, the generator shall apply the existing duplicate
  declaring-node, ambiguous-name, duplicate-request, unknown-function,
  unsupported-capability and admitted package-accounting precedence of AC-1,
  AC-6, AC-12, AC-22, AC-23 and AC-24. An admitted failed call-node record
  wins over that item's function-body record; if Contract IR emits no package
  because of its byte ceiling, FR-039 refuses the call before item generation.
  A refused item contributes no schedule
  root or concrete oracle symbol; a healthy sibling keeps its disposition.
- The generator shall assign a zero-based function index among surviving
  declarations in each API's canonical request order. For
  `generate_function_schedules`, it sorts by
  `FunctionScheduleDeclaration.function_node_id`, the actual V2 `function`
  declaration id. For `generate_exact_function_oracles`, it sorts by
  `ExactFunctionDeclaration.node_id`, the admitted `expression` body-root id
  used as that request's declaration key. Both compare node-id domain, then
  digest. The exact request's body-root key is distinct from the actual V2
  function declaration id resolved from the checked graph; the claim records
  both identities separately. In AC-13 and AC-22, "declaring node id" means
  the applicable API's declaration key, never a substitute for the actual
  function id AC-3 records. Refused declarations occupy no index, so caller
  permutation or an added refused declaration does not renumber a healthy
  scheduled item.
- For a declared function whose admitted body root is an `expression`/
  `call` node, the generator shall classify that root once from the checked
  V2 graph, applying the source binding, operation and type rules below and
  AC-27. It shall not submit that root or its transitive callee closure as a
  Contract IR body-lowering request. Scalar and equality body roots and
  requested call-item nodes retain Contract IR lowering; actual `Failed`
  records retain AC-23's typed mapping, per-function isolation and
  call-node-first precedence. This classification shall not bypass the
  duplicate, capability or binding refusals above.
- The generator shall bind each call's callee reference to its exact admitted
  V2 function node and each parameter reference to its binding's parameter
  slot. It shall inspect each application in the graph for its V2 operation
  identity, ordered arguments, result type and classifier-specific operand
  types. It shall refuse a graph edge outside the admitted subset, a shared
  expression node, an unbound parameter, a cycle, a mismatched type or an
  unsupported operator before emitting that function's schedule. The source
  V2 graph, never a recursively nested invented wire term, is the sole input.
- The generator shall traverse each admitted body on an explicit heap
  worklist in left-to-right, postorder dependency order. Each node-entry and
  child-edge occurrence receives one stable occurrence ordinal. It shall emit
  one SSA output slot per evaluated occurrence, with operand slots defined
  earlier, and explicit branch/stop instructions at charge boundaries so a
  denied left operand cannot evaluate a later sibling. A callee reference
  selects its function binding; it is not an evaluated value operand.
  Nested calls retain source operand order and the
  charge-before-work order of FR-021-AC-5. The schedule records charge *points*, not charge
  amounts or literal outcomes.
- The generator shall charge one work unit before each node entry, child edge,
  emitted instruction and location record, with one counter per function
  spanning analysis and emission. It shall use at most constant heap storage
  per charged unit and no native call-stack frames proportional to graph size
  or depth, including rendering and release. The first denied action shall
  refuse the function's items as `GenerationWorkExhausted { limit,
  consumed }` before the action or partial publication; `consumed` is the
  first denied count and the refusal names its stable setting. The `u64`
  setting `u64::MAX` is invalid and shall
  return `InvalidGenerationWorkLimit` before lowering or charging; admitted
  settings end at `u64::MAX - 1`, so their first denied count fits `u64`.
- The generator shall charge every generated Rust source byte against the
  effective caller-selected byte limit before append. At the first denied
  byte it shall return the existing whole-request `SourceTooLarge` error,
  extended to name the effective limit, needed byte count and setting, and publish no
  artifact. The default remains 1,048,576 bytes. Flat instructions and
  constant-size indices shall keep output linear in instruction and operand
  counts; when one file would exceed the publication artifact byte limit,
  the generator shall use deterministic ordinal-range modules. The bundle byte limit
  remains separately enforced, so a caller cannot bypass publication bounds
  by raising the source limit.
- For each call point, the generator shall record only function origin,
  occurrence ordinal, parent ordinal, child ordinal and instruction slot.
  Each record shall use constant storage and the positional encoding above.
  The generator shall reconstruct a requested
  root-to-point path by following parent links iteratively, charging every
  link and output byte against caller-selected query work and byte limits;
  a denied query shall return its limit refusal and no partial path. The
  compact map shall preserve the same origin and child-index path that the
  legacy full-path map represented for shallow cases (AC-15/AC-17).
- The generator shall order claims by the call node id, then applied
  function's declaring node id, then argument source node ids, with the
  function name as the final byte-wise tie-break for equal earlier keys.
  Distinct unknown names and duplicate-node pair members on one call node
  retain the separate dispositions and exact precedence AC-22 and AC-24
  specify. Reordering the request shall not change source or claim bytes.
- When a source-authenticated directly requested call-node id, or a declared
  function body's root whose requested kind is authenticated,
  names an admitted `temporal`/`formula`, `temporal`/`fairness` or
  `expression`/`case` node, the generator shall refuse the affected item as
  `ExactFunctionRefusal::Unsupported`, retaining the requested call-node id
  in its claim and the first unsupported reachable node and tag in the
  refusal. A lowered `case` root shall name itself and `expression` as that
  cause. A directly requested temporal clause shall keep its existing
  filament-spec-language#121 blocker even when its closure reaches a formula or
  fairness node first. The refusal shall create no schedule root, oracle
  symbol or location record for the affected item.
- The schedule crate shall contain no `unwrap`, `expect`, panicking index,
  `unreachable!`, `panic!`, `todo!` or `unimplemented!`, no literal charge
  amount and no literal `Outcome`/`Value` standing in for an owner result.
  The current schedule emits no concrete oracle or owner result variants.
  Future concrete emission shall use the FR-485 facade; FSL owns application
  outcomes and charges, while CG preserves the schedule's operand order.
- Concrete package admission, `CheckMode::Linked`, input-refusal forwarding,
  capability negotiation against registered backends, execution outcomes,
  and meter charge sequences remain unimplemented by this CG schedule;
  FR-485 is their planned owner-path application route. Comparison
  with the FSL value authority is outside CG's boundary (FR-014-AC-47; owned by
  filament-integration IR-842). AC-2 through AC-5, AC-8, AC-9, AC-14, AC-16, AC-17, AC-19 and AC-20
  and their TC-031 vectors remain retained as target-neutral expected
  behavior; their present Contract Runtime `exact` witnesses are historical.
  CG currently emits no concrete FR-485 oracle. The
  generator shall not emit or retain `filament_contract_runtime::exact` paths,
  nor an alias, wrapper or compatibility layer for them.
- If the FR-485 acquisition's checked owner package id or selected callable
  id differs from the requested admitted V2 package/function identity, the
  generator shall refuse that item as `OwnerIdentityMismatch` before body
  registration, Begin or any application charge. A sibling with a matching
  identity retains its own disposition. The selected id is compared only
  after FSL lookup has admitted it; CG does not construct a checked key.
- When testing the post-lookup identity guard, CG shall expose a private
  test-callable validation function that accepts the expected admitted V2
  unit, declaring-package and function ids, the acquired handle and a genuine
  `CallableSelection`. Production calls it only with its own lookup result;
  the test passes a selection obtained by a second successful lookup in the
  same acquisition. This seam shall not construct a selection or alter the
  public FR-485 facade.
- When FSL lookup returns a matching `CallableSelection`, CG shall create
  `ApplicationRegistry` from the same `CheckedClosureHandle`.
- When CG registers the generated `filament_eval::BodyFactory`, it shall supply
  that selection and `selection.signature()` and require
  `Ok(Admission::Accepted)` before Begin. A non-`Accepted` `Admission` or
  `SelectionRefusal` shall pass through its exhaustive typed result mapper to
  the serializable claim-map refusal above, without body invocation or
  application charge.
- When registration is accepted, the concrete oracle shall pass that selection,
  completed `Vec<filament_exact::Value>` arguments, an `ApplicationEnvironment`
  made from the caller's admitted `ObjectClosure`, and the caller-owned
  `filament_exact::Meter` to `begin_call`. An `ApplicationBeginRefusal` shall pass
  through its exhaustive typed result mapper to the serializable claim-map
  refusal above, without body invocation or
  application charge. Successful Begin permanently seals the registry.
- When Begin returns a `CheckedApplicationSession`, the concrete oracle shall
  step or run it to terminal leaf `Evaluation` or `CallFailure`. CG shall not
  dispatch checked expressions or invent a second evaluator. The separate
  Kani witness path shall continue to use `fsl_replay::replay` without this
  generated-body registry.
- Under `cfg(kani)` the emitted crate shall expose each generated body module
  `body_{symbol}` (with its `Factory`) as `pub(crate)` and shall not compile
  the host entry `oracle_{symbol}`: the owner-path entry runs
  `acquire_checked_closure`, which executes the FSL compiler, and Kani
  0.68.0 cannot code-generate that compiler (model-checking/kani#4813,
  unreleased fix #4819; #5024, fix #5066 unmerged). FSL's checked closure is
  unforgeable and has no constructor from bytes; CG shall not add or request
  one. The Kani obligation is therefore exactly: the generated body, driven
  directly through `BodyFactory::begin` and `Body::resume(Resume::Start(..))`
  over arguments and a `Meter` and over generation-time-decoded prepared
  data. CG derives that data at generation time from three genuine owners,
  never by hand: the strict reader's admission (FR-039, unmodified) of the
  retained package bytes, FSL's `acquire_checked_closure` acquisition of the
  caller's source, and FSL's callable selection (`checked_function_declarations`
  supplies the declaration views and `selection.signature()` the parameters
  and result). A host differential binds the data to those outputs
  (FR-021-AC-44 through AC-47). Running `CheckedPackageV2::read` inside the
  proof is not part of the obligation: the reader alone exceeds the 16 GiB
  compile budget (IR-1244). Reader decode and admission earn no Kani proof
  credit, and the host differential does not widen that: it evidences only that
  this harness's data equals what the genuine reader, acquisition and selection
  path yields for the retained bytes, not that the reader decodes correctly.
  The obligation does NOT cover, and earns no proof credit for, reader decode,
  reader admission, acquisition,
  source authentication, owner/identity binding, callable selection,
  registration, `begin_call`, the nested-call site or scheduler, or the typed
  `CheckedFunctionError` mapping. That glue is covered only by the host tests
  tagged to FR-021-AC-35 through AC-37 and AC-17 in
  `src/oracle/function/owner_path.rs`:
  `checked_owner_path_applies_a_genuine_source_callable`,
  `checked_owner_path_applies_a_locked_imported_callable`,
  `nested_call_site_comes_from_the_selected_checked_body`,
  `own_and_imported_callers_charge_their_checked_nested_site`,
  `malformed_source_stops_at_acquisition`,
  `genuine_other_unit_identity_stops_before_lookup_or_registration`,
  `unrelated_declaring_package_cannot_authorize_a_callable`,
  `post_lookup_guard_refuses_a_genuine_second_selection` and
  `typed_facade_outcomes_keep_distinct_serializable_cause_codes`. A nested
  call body (`Transition::Call`) needs the FSL scheduler and is outside the
  Kani obligation until a proof-safe scheduler entry exists.
- Ownership (IR-1244): FR-021's function generator owns deriving and emitting
  the pre-decoded prepared data and the per-harness host differential; the
  FR-047 producer (IR-1121) consumes the emitted harness and gates its verdict
  on that differential (FR-047-AC-8). `generate_exact_function_oracles` receives
  only an already-admitted `&CheckedPackageV2` and neither the acquisition nor
  the selection, so IR-1244 adds a separate Kani-harness entry that takes the
  unit's retained package bytes (and, once IR-1122 lands, an imported owner's)
  with their `CheckedPackageReadLimits`, reader evidence inputs, source and
  acquisition inputs, and function node id. The owned description holds the
  reader's domain documents, each dependency's original checked package
  bytes and its reader inputs, extension definitions and supported features.
  It holds the source labels, path and bytes, model package bytes, all source
  units of each library, refinement internals, division law, stage and replay
  ceilings and body resource inputs. Generation and the emitted host test
  each build reader evidence and acquisition dependencies from this
  description through their owning constructors, including strict admission
  of retained dependency packages. A constructor refusal is a typed
  generation failure with no harness. It takes no
  separate admitted unit or declaring package: both are the reader's own
  `Admitted` output for those bytes, so the reader's result and the package
  that selection and `PreparedFunction::new` use are one value. The entry takes no `ExactFunctionDeclaration`: it classifies the selected body form, including a nested call, from that admitted graph itself and accepts no caller-supplied classification (FR-021-AC-46). The existing
  entry's signature is unchanged.
- That entry shall run `CheckedPackageV2::read` over the retained bytes and
  proceed only on `Admitted` (a `Refused`, `Incomplete` or `CatalogUnavailable` result is a typed generation refusal), then run `acquire_checked_closure`,
  `select_checked_callable` and `checked_function_declarations` through the
  genuine owner path and convert the reachable declarations host-side with
  `checked_composite_declarations`, the conversion the emitted
  `PreparedFunction::new` also calls. The genuine `PreparedFunction::new`
  environment construction runs on the host only in the emitted differential
  of FR-021-AC-45, so the entry does not claim a generation-time environment
  failure. It shall emit the
  results as literal descriptors, not Rust `const` items of the FSV types
  (`NodeKey`, `ValueType`, `UnionMember` and `Identifier` hold heap or `Arc`
  state and have fallible constructors), and the harness shall rebuild the
  values from them with the genuine constructors inside the proof. The
  descriptors are exactly: each reachable declaration's key, qualified name,
  form, members (identifier, value type, presence, union bindings) and
  `NominalDeclaration::node()` (the final key `seal_union_verified` needs);
  the selected signature's parameters and result; the result location; and the
  `TypeEnvironmentLimits` and `Cancel` sources, so both sides of the
  differential use the same limits. The `Cancel` source is a fresh
  `Cancel::new()` with the optional already-present cause from the request.
  The uncancelled and already-cancelled states are the two described states.
  Widening this set requires a spec amendment. The harness shall build the type
  environment through the genuine
  `TypeEnvironment::bounded_with_cancel` and `seal_union_verified` calls and
  run the generated `PreparedFunction::ready` and `finish` result-membership
  guards (`admits`) unchanged; no pre-built `TypeEnvironment`, membership
  verdict or environment refusal is emitted as data. A descriptor rebuild
  that fails inside the proof is a failed assertion, never a skipped or
  assumed-away path. The generation-time host rebuild has no refusal of its
  own (descriptors come from genuine values), so a failed rebuild in the
  AC-45 test is a test failure. Generation-time failures are typed refusals with no
  harness (FR-021-AC-46). Whether the cut fits the 16 GiB compile budget is
  measured under IR-1244.

- When an emitted function body returns `Outcome::Completed(value)`, the
  generated body shall compare that value with the same checker-issued
  `CallableSelection::signature().result()` supplied at registration, using
  the admitted FSV type environment's `admits` operation. If `admits` returns
  `Ok(false)`, the generated body shall return
  `Outcome::Refused(Refusal::CheckedInvariant { cause:
  CheckedInvariantCause::GeneratedUnexpectedOutcome })` at that body boundary,
  with `Evaluation::location` naming the generated body's result occurrence.
  This is a generated oracle checked-result refusal, as with the existing
  in-body checked-invariant causes, rather than a scheduler protocol fault:
  `Body::resume` returns `Ok(Transition::Done(Evaluation))`, not
  `Err(InternalFault)`. `Ok(true)` completes with the original value.
  An `Err(EnvironmentFailure)` from `admits` decided no membership and shall
  retain `BodyFailure::QsvEnvironment` through `CallFailure::Body`, never a false
  verdict, completed value or genuine invariant fault. Boolean/Integer result
  membership allocates no storage: its Allocation/Capacity mapping has inspection
  evidence with **no execution credit**. The first shipped body family whose
  genuine result-membership walk requests storage activates TC-057's explicit
  execution condition and IR-1235; no failure or unrelated family is invented.
  The body forwards `Undefined`, `Refused` and `Incomplete` variants, payloads
  and admitted charges unchanged. Their evaluation locations follow the stop
  boundary rule below. The selected signature is never
  replaced by a CG-derived or caller-supplied result type.
- When a generated exact-function scalar or equality body stops at its result
  expression with `Undefined`, `Refused` or `Incomplete`, its evaluation shall
  carry the selected body's checked result occurrence as `Location::root` with
  `Origin::Body { function, index }`. The function name and body index come
  from the admitted declaring graph, including imported owners. Completed
  evaluations retain no result location. A stop before body execution keeps
  the location assigned by that earlier boundary; a nested call forwards its
  child's evaluation location. The generated result wrapper shall not change
  the stopped outcome, losses or admitted charges.
- Before executing a generated body that needs nominal types, its emitted
  preparation shall construct the FSV type environment from the actual
  checker-owned nominal declarations of the selected checked closure. If
  that construction returns `EnvironmentFailure::Refused(InvalidDeclaration)`,
  the generated body shall
  return `Outcome::Refused(Refusal::CheckedInvariant { cause:
  CheckedInvariantCause::GeneratedEnvironmentRejected })` before any body
  operation or body charge, with `Evaluation::location` at the generated
  declaration-construction occurrence and the original `InvalidDeclaration`
  in diagnostic evidence. An exhausted storage budget is a `WorkspaceLimit`
  stop and a cancelled handle is a `Cancelled` stop; both remain typed stopped
  outcomes. `Allocation` and `Capacity` stops are distinct typed body failures
  through `CallFailure::Body`, verified by inspection of the `eval::settle`
  arm. None is a declaration rejection or checked-invariant refusal. Native
  controls change only the storage budget or cancel handle the constructor
  receives in the test-only emitted copy. The declaration input must come from the selected
  owner's checked closure, with its keys, member order, presence and types;
  neither an empty default environment nor a synthetic declaration is a
  substitute. In the unmutated production body, each owner declaration
  occurs exactly once and construction succeeds. To prove this internal
  invariant guard can fire, the test shall mutate only the emitted
  pre-body assembly source so it submits one unchanged real owner declaration
  twice to the same shipped FSV constructor. Its duplicate-key
  `Refused(InvalidDeclaration)` is a real constructor result, not an injected
  error; no production hook or extra declaration is emitted. This producer
  uses the selected closure's public record/tuple/union views, including exact
  required/optional presence from FSL FR-485-AC-18 and original sealed identities.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-021-AC-1 | For a request whose required source views are admitted, every requested `call` item receives exactly one scheduled or typed-refused disposition; a refused item contributes no instruction root, concrete symbol or location entry, while an unrelated admitted item is unchanged. A plain-read V1 request with an eligible temporal-tag `Unsupported` record and `NotAdmitted` requested-root kind returns the whole-call AC-41 refusal before dispositions. | Test (TC-031) |
| FR-021-AC-2 | For each function-application corpus vector, the oracle's outcome, admitted charge sequence and consumed counters equal a direct application independently assembled from the request with a fresh meter through FSL FR-485 acquisition, callable selection and session application of the FSL interpreted callable, with no generated body registered in that direct registry. The historical Contract Runtime `exact` port cannot serve as the target or independent comparison. This criterion claims no agreement with the FSL value authority: that boundary is owned by filament-integration IR-842 (FR-014-AC-47, FR-021-AC-18). | Test (TC-031) |
| FR-021-AC-3 | Each scheduled item records the requested function name, actual declaring V2 `function` node id, and zero-based index among surviving schedule declarations sorted by `FunctionScheduleDeclaration.function_node_id` (complete structural identity). Each concrete exact-oracle claim also records the actual V2 function node id separately from its `ExactFunctionDeclaration.node_id` body-root expression key, and its zero-based original source function index, matching the FR-485 checked callable origin even when earlier functions are omitted or refused. Permuting either API's caller declaration order or adding a refused declaration leaves a healthy item's index and claim bytes unchanged. Any independent application a test builds for comparison is constructed from the request, never read back from generated code. | Test (TC-031) |
| FR-021-AC-4 | For an admitted callable, the oracle forwards arity, wrong-value-kind and dangling-reference Begin input refusals unchanged from `ApplicationBeginRefusal::Call(CallFailure::Input)` before any execution charge. An absent requested name retains CG `ExactFunctionRefusal::UnknownFunction`; an invalid owner or callable id is refused by FR-485 `lookup_callable` as `Unknown`, `Foreign(package_id)` or `WrongKind` before selection or Begin, never as a Begin input refusal. The schedule records ordered arguments without inventing a refusal result. Agreement with the FSL value authority remains owned by IR-842 (FR-014-AC-47). PLANNED pending IR-595; the FSL FR-485 facade is delivered, and the existing dangling-reference reachability gap remains open. | Test (TC-031) |
| FR-021-AC-5 | The schedule orders arity validation before per-argument validation, validates arguments in declared parameter order, then places `function.call` before body work; the FR-485 session is the target for the matching owner-path corpus run. | Test (TC-031) |
| FR-021-AC-6 | A function whose declared operator requirements name a capability no registered backend can discharge is marked `unsupported` at generation time, naming the capability, before any item naming it is applied; no oracle is emitted for such an item, and the disposition is never an `Outcome` variant, never an `InputRefusal`, and takes no `Meter`. | Test (TC-031) |
| FR-021-AC-7 | A tree-shaped 100,000-node V2 `expression`/`call` graph whose nested children are separate admitted nodes reached by `reference` produces a flat SSA instruction table on a 512 KiB stack when caller work and source-byte limits fit it; no CG analysis or emission depth cap participates. The schedule crate compiles. This compilation is not a claim that a concrete FR-485 oracle ran; no Contract Runtime `MAX_CALL_DEPTH` behavior is required. | Test (TC-031) |
| FR-021-AC-8 | The schedule marks only linked-package admission as applicable and never marks a kernel-mode package applicable. | Inspection (TC-031) |
| FR-021-AC-9 | The schedule preserves a `function.call` charge point and an incomplete stop before body work, and the denied charge is not applied; FR-485 session application is the target for the matching denied-charge vectors. | Test (TC-031) |
| FR-021-AC-10 | A declared parameter or result type reaching a `reference` composite form is refused with the typed refusal whose wire value is filament-spec-language#120 (a stable identifier; that issue is closed and is not an open blocker), with no schedule root or concrete code for that function. No meter charge is admitted for it; runtime charge evidence for reference-typed callables remains Planned. | Test (TC-031) |
| FR-021-AC-11 | With an admitted requested-root kind, model and relation lowering records map to the typed refusal whose wire value is filament-spec-language#120 (a stable identifier; that issue is closed); state, temporal nodes other than directly requested `formula` and `fairness` roots, and protocol lowering records map to filament-spec-language#121; the blockers remain distinct. A requested temporal clause keeps that blocker even if its first unsupported reachable node is a formula or fairness child. A plain-read V1 temporal-tag `Unsupported` record with `NotAdmitted` requested-root kind follows AC-41 instead of guessing from the first reachable tag. TC-031's defensive Model/State classifier case pairs those request roots with call items bound to a different checked source function, so it does not establish applied-call behavior. The source-bound applied-call leg is PLANNED pending a reader-admissible upstream representation. | Test (TC-031, defensive classifier case only); PLANNED (source-bound Model/State applied calls pending reader representation) |
| FR-021-AC-12 | A declared function whose own body fails to lower — an unlowerable node, a form none of this generator's classifiers admits, or a nested `call` naming a function absent from the request — refuses every item bound to that function with a typed reason, without changing an unrelated package's items. | Test (TC-031) |
| FR-021-AC-13 | Schedule source and claim-map bytes are identical across runs and request permutations in either API; entries order by call-node id, that API's declaration key (the actual function node id for `generate_function_schedules`, the admitted body-root expression id for `generate_exact_function_oracles`), then source argument-node ids, with the name tie-break AC-24 specifies. The exact-oracle claim still records the actual function node id separately as AC-3 requires. | Test (TC-031) |
| FR-021-AC-14 | The schedule crate declares `publish = false`, compiles without a Contract Runtime `exact` dependency, contains no charge amount or literal outcome/value standing in for owner execution, and stays within caller-selected source bytes and publication artifact limits. | Test (TC-031) |
| FR-021-AC-15 | Each scheduled call point has one constant-size location record with function origin, stable occurrence ordinal, parent ordinal, child ordinal and instruction slot. A charged query reconstructs the same path as an independent walk of the request V2 reference graph; no record embeds the entire root-to-point path. A 100,000-link chain uses O(100,000) map storage and generation work. | Test (TC-031) |
| FR-021-AC-16 | The schedule and its claim/location maps neither read nor depend on dynamic invocation `location` or `losses` fields, and make no assumption that FSL populates them. The concrete AC-38/AC-39 guards assign their statically bound result/declaration occurrence at those explicit failure boundaries; these writes do not derive schedule metadata from invocation fields. Forwarding an existing evaluation preserves its fields without reading them into the maps. | Inspection (TC-031) |
| FR-021-AC-17 | Each location record uses the request function binding and function-body ordering for its origin; the runtime cross-check uses the FR-485 session's location derived from the declaring checked graph's root call site, for own and imported callables. | Test (TC-031) |
| FR-021-AC-18 | No test name, trace tag, test output line or doc comment of the function-application corpus, no TC-031 step and no oracle-matrix row claims, or presents as evidence, agreement in outcome, refusal, charge order or consumed counters with the FSL-owned application authority; text that states this boundary is permitted. That agreement is not claimed by CG and is owned by filament-integration IR-842 (FR-014-AC-47). | Inspection (TC-031) |
| FR-021-AC-19 | The emitted schedule crate for scalar, equality and nested-call corpus cases contains zero `.unwrap(`, `.expect(`, `unreachable!`, `panic!`, `todo!` and `unimplemented!` tokens; the emitted concrete FR-485 scalar, equality and nested-call oracle source obeys the same prohibition. | Test (TC-031) |
| FR-021-AC-20 | For each scalar and equality instruction, the target-neutral schedule preserves completed, undefined, refused, incomplete and checked-invariant result distinctions without folding one into another. Forwarding FR-485's owner result variants remains Planned through IR-595. | Test (TC-031) |
| FR-021-AC-21 | A scalar `Negate` body is refused as `UnsupportedOperator` with no schedule root, whether or not it reaches a `filament.op.quantity.convert` node (a conversion is not refused by name, because FR-021 has no quantity body, operand or argument support: the generator refuses a body that is one as `UnsupportedOperator` and the schedules as `ScheduleRefusal::UnsupportedOperation`; an earlier check that fires first is the accepted result: `Unsupported` for a direct unsupported form of the root, `NotExpression` and the other root checks, `UnsupportedOperandType` for a quantity-typed parameter or result, and the argument's own refusal for a call argument, FR-014-AC-2); the generator contains zero `unreachable!`, `panic!`, `todo!` and `unimplemented!` invocations in `src/oracle/function/mod.rs`, excluding comments. | Test (TC-031) |
| FR-021-AC-22 | When two or more declarations share one declaring node id, none of them appears in the instruction table or in `location-map.json`, and every item naming one of them is refused with `ExactFunctionRefusal::DuplicateDeclaringNode { node_id }` (the shared node id; the smallest in node-id order when the item's name is held by duplicate groups on several node ids) before Stage 1 classification: never `UnknownFunction`, never `AmbiguousFunctionName` (the node-id refusal takes precedence when the declarations also share a name), never `DuplicateRequest` (two items on one `call` node naming different members, or one such item requested twice, each carry the node-id refusal), and no claim-map entry records another function's name, schedule root or function index. A declaration with its own distinct node id that shares a name with one of them is absent from the instruction table and `location-map.json`. A declared function whose nested `call` names such a function is refused as `UnknownCallee`. The refusal and these outputs are identical under every permutation of the request order. Every item naming a function with a distinct declaring node id, and not a duplicate name, has a claim-map entry equal to the one the same request produces with the duplicate declarations removed. | Test (TC-031) |
| FR-021-AC-23 | For an admitted FR-330 package carrying a `Failed` feature-accounting record, a function item retains that exact typed record, its `limit_kind`, `limit`, `consumed` and source occurrences in `PackageAccounting`, without relabelling bytes as work exhaustion. Under a ceiling one byte below the shorter of the separately measured body-root and call-root package lengths, Contract IR FR-038-AC-95 returns `Failed(Bytes)` for every root in each request, one shared `consumed` per request above the ceiling, and neither request exposes canonical package bytes or `wire()`. The two measured `consumed` values differ. With no admitted package, FR-039 refuses generation before CG emits any function claim or artifact. At a sufficient ceiling, the combined body-and-call lowering has a canonical package with every root `Lowered`; its larger size is not substituted for either isolated measured length. | Test (TC-031) |
| FR-021-AC-24 | Items on one `call` node, with equal argument operands, that name functions absent from the request's declarations each get their own claim-map entry. Requesting `zz_unknown` and `aa_unknown` on one node yields two entries, in that order: `UnknownFunction { name: "aa_unknown" }`, then `UnknownFunction { name: "zz_unknown" }` (function name compared byte-wise over its UTF-8 bytes, case-sensitively), and no `DuplicateRequest`; the entries are identical under both request orders. Requesting `Zz_unknown` and `aa_unknown` yields `Zz_unknown` first, because `Z` (0x5A) sorts before `a` (0x61). Requesting `zz_unknown` twice on one node still yields one entry, `DuplicateRequest`. Requesting a declared `add_fn` and `zz_unknown` on one node yields two entries: `UnknownFunction { name: "zz_unknown" }` ordered before the entry generated for `add_fn` (an item naming no declared function ranks before one that does), identical to the entries each item gets when requested alone. Requesting `zz_unknown` once yields `UnknownFunction { name: "zz_unknown" }` as before. Items on one `call` node naming the two members of a duplicate-node pair are two entries ordered by function name in the same byte order: with `m_multi` and `z_pair` declared on node id N2 and `m_multi` and `q_extra` declared on the smaller node id N1, requesting `m_multi` and `z_pair` yields `DuplicateDeclaringNode { node_id: N1 }` (for `m_multi`, whose name the smaller group also holds), then `DuplicateDeclaringNode { node_id: N2 }` (for `z_pair`), under both request orders; with `z_multi` and `a_pair` in place of `m_multi` and `z_pair` the order is `{ N2 }` (for `a_pair`) then `{ N1 }` (for `z_multi`). The name orders only items equal on the call node, declaring node id and arguments, so items whose declaring node ids differ are ordered by declaring node id first: with `a_pair` and `z_pair` declared on N2, `z_pair` and `q_extra` on N1, and `a_pair` alone on N3 (N1 < N2 < N3), requesting `a_pair` and `z_pair` yields `DuplicateDeclaringNode { node_id: N1 }` (for `z_pair`), then `DuplicateDeclaringNode { node_id: N2 }` (for `a_pair`), under both request orders, because `a_pair` resolves to the larger N3 and `z_pair` to N2. No new refusal variant is added for these duplicate/unknown-name cases. | Test (TC-031) |
| FR-021-AC-25 | Across one body, the counter charges each node entry, child edge, emitted instruction and location record once in source traversal order. A setting equal to the required units emits a complete schedule; one less refuses that function as `GenerationWorkExhausted { limit, consumed: limit + 1 }` before the denied action, with no partial root or location record and no change to an unrelated function. A failed Contract IR lowering record keeps its lowering refusal and incurs no generation charge. PLANNED (IR-511). | Test (TC-031) |
| FR-021-AC-26 | The target-neutral schedule's branch/stop edges order a denied left-operand charge to stop before the right operand charge, and, after the left completes, the right charge before the parent operation. Owner-path execution matching an equivalent shallow FR-485 body remains Planned through IR-595. | Test (TC-031) |
| FR-021-AC-27 | An admitted nested body consists of separate V2 expression nodes connected only by `reference` leaves under FSpec FR-322, with each expression node reached from one parent in this CG subset; callee argument 0 binds an exact V2 function node, parameter references bind the declared parameter slots, and remaining arguments preserve source order. Missing, cyclic, shared-expression, unbound-parameter, ill-typed or wrong-operation edges refuse with a typed cause before schedule emission. PLANNED (IR-511). | Test (TC-031) |
| FR-021-AC-28 | Under the default 1,048,576-byte source limit, a 100,000-instruction body that needs more bytes returns `SourceTooLarge` naming the default; raising the caller limit to its measured flat source bytes emits a complete compilable schedule crate, with deterministic ordinal-range modules if one artifact would exceed its publication limit. One byte below the measured count refuses before append with no partial output. PLANNED (IR-511). | Test (TC-031) |
| FR-021-AC-29 | A 100,000-call linear body produces 100,000 constant-size parent-linked location records; requesting its deepest path under sufficient query limits returns exactly 100,000 child ordinals, and a one-unit-below query limit refuses without a partial path. Generation does not materialize all paths. PLANNED (IR-511). | Test (TC-031) |
| FR-021-AC-30 | A requested generation work limit of `u64::MAX` returns `InvalidGenerationWorkLimit` before lowering or charging; at `u64::MAX - 1` the first denied count is representable in the `u64` refusal and never wraps or panics. PLANNED (IR-511). | Test (TC-031) |
| FR-021-AC-31 | No test name, trace tag, test output line or doc comment of the 100,000-node case, no TC-031 step and no oracle-matrix row claims, or presents as evidence, that a generated oracle compiled, ran on a 512 KiB stack or agreed with a shallow equivalent through FR-485 without an actual owner-path run; schedule-source compilation (AC-7) is not execution evidence. The planned FR-485 corpus remains distinct from FSL value-authority agreement (FR-014-AC-47). | Inspection (TC-031) |
| FR-021-AC-32 | Neither the schedule crate nor any concrete oracle requires `filament_contract_runtime::exact`, an alias, wrapper or compatibility layer; a concrete oracle uses `fsl_replay::acquire_checked_closure`, `CheckedClosureHandle::lookup_callable` and `registry()`, `ApplicationRegistry::register` and `begin_call`, and `CheckedApplicationSession::step` or `run` through the permitted FR-485 facade, without direct FSL evaluator or checker internals. CG and any emitted oracle crate hosting a generated body depend directly on `filament-eval`, `filament-exact` and `filament-semantic-value` beside `fsl-replay`, not on FSL re-exports of leaf types. `fsl_replay::replay` remains the separate Kani witness settlement entry. Close only after inspecting CG imports, emitted source, dependencies and the executed corpus. | Inspection (TC-031) |
| FR-021-AC-33 | With an IR-admitted `temporal`/`formula`, `temporal`/`fairness` or `expression`/`case` node used directly as an item's call-node id, and an authenticated requested-root kind for an IR `Unsupported` lowering record, the claim-map entry retains that id and is `Refused { refusal: ExactFunctionRefusal::Unsupported }`. For the separate declared-body-root case, an item names that function through a distinct, IR-admitted `expression`/`call` node that lowers successfully and has no duplicate, capability, or earlier item refusal; its claim retains the call-node id and carries the body's `ExactFunctionRefusal::Unsupported`. For an IR `Unsupported` lowering record the refusal's `unsupported_node_id` and `node_tag` match its first unsupported reachable node and tag, which can differ from either request root; for a lowered `case` root they name that root and `"expression"`. No affected item is scheduled, given an oracle symbol or location entry, omitted, or panicked, and an unrelated healthy function/item's claim, schedule source and location map are byte-identical to a run without it. AC-11's temporal-clause blocker and existing duplicate/capability/lowering precedence remain unchanged. A plain-read V1 temporal-tag `Unsupported` record with `NotAdmitted` requested-root kind follows AC-41; its `node_tag` alone cannot establish this outcome. | Test (TC-031) |
| FR-021-AC-34 | Given one authentic strict-reader-admitted `CheckedPackageV2` of less than 1,048,576 bytes containing 129 distinct functions with two bound Integer parameters each, 128 acyclic `filament.op.function.call` body-root edges forming one chain and a terminating admitted Scalar body, the public function generator schedules all 129 functions and all 128 call edges from that same checked graph. Use the default 1,048,576-byte Contract IR reader/lowering ceilings and default 1,048,576-byte generated-source ceiling; only the caller-selected generation work limit may be raised to the measured required units. The requested chain item has exactly one `Scheduled` claim naming its root instruction slot, the generated flat SSA schedule contains 128 call instructions with ordered two-argument operands and compiles within the default source limit, no item is refused with `LoweringByteLimitExceeded`, and no `SourceTooLarge` error occurs. Source, claims and location map are byte-identical under request permutation. AC-23's real Scalar/Equality and requested call-item `Failed` mappings, AC-12's isolation, call-node-first precedence and AC-27's source-binding refusals still apply. PLANNED (IR-768). | Test (TC-031) |
| FR-021-AC-35 | For a concrete FR-485 corpus request, the caller supplies all seven acquisition inputs and the separately admitted Contract IR package. CG calls `fsl_replay::acquire_checked_closure` once for the generated run and receives `CheckedClosureCompilation` with emitted package, admitted context and retained `CheckedClosureHandle`; it does not reconstruct a FSL checked closure from the V2 graph or emitted source. Acquisition failure remains `AdmittedRefusal` and yields no handle. | Test (TC-031) |
| FR-021-AC-36 | CG selects the own or imported declaring package explicitly by its admitted structural library name and compares its complete canonical V2 bytes, including the typed term sidecar, with the bytes retained by the same FSL acquisition. Imported bytes come from `CheckedClosureCompilation::owner_package_bytes`; own-unit bytes come from `package()`. CG resolves the function identity in its owning V2 frame through `ContractSourceKeyV1::from_v2_request(source, request)` and mechanically represents that structural key as the Exact `NodeKey`; no rehash, cross-frame index comparison, fabricated identity or name-only owner substitution occurs. CG calls `CheckedClosureHandle::lookup_callable(&owner, &key)` and receives a checker-issued opaque `CallableSelection` before registration. It registers the generated `BodyFactory` with that selection and `selection.signature()`; only `Ok(Admission::Accepted)` permits CG to pass that same selection, completed arguments, environment and caller-owned `Meter` to `begin_call`. A raw key alone is never authority. | Test (TC-031) |
| FR-021-AC-37 | A mismatch between the acquired unit's structural name or complete canonical V2 bytes and the CG request's admitted unit refuses the item as `ExactFunctionRefusal::OwnerIdentityMismatch` before registration, Begin, body invocation or application charge. The same refusal follows a mismatch between `CallableSelection::owner_package_name()` and the selected function's declaring admitted library name, or between the selection's read-only checker-issued structural key and that function's source-resolved structural identity. The selection comparisons run in a private post-lookup guard; TC-031 tests the key comparison with a genuine second selection and inspects the owner comparison as defense in depth under ADR-013 QC-18 and ADR-011 E3, without fabricating a selection or changing production lookup. A matching sibling retains its disposition. A FSL `lookup_callable` refusal remains distinguishable as its exact `CallableLookupRefusal::Unknown`, `Foreign(owner)` or `WrongKind` cause, not `OwnerIdentityMismatch`; non-`Accepted` registration and wrong-acquisition or leaf Begin refusals likewise retain distinct stable `cause_code` values and rendered details in the serializable claim-map variants and incur no application charge. | Test and Inspection (TC-031) |
| FR-021-AC-38 | With a genuine selected callable declaring Boolean result, mutate only the test copy of the emitted body to return Completed(Value::Integer(...)); the unchanged shipped result guard returns Done(Evaluation) with GeneratedUnexpectedOutcome at the actual result occurrence and the admitted charge prefix. The unmutated registered body completes with its admitted Boolean. No failure injection, caller-chosen result type or production hook is used. | Test (TC-031, TC-057) |
| FR-021-AC-39 | Native preparation consumes each selected owner record/tuple/union declaration once, preserving original keys, ordered member types, required/optional presence and sealed union identities. A test-only copy resubmits one unchanged authentic declaration to the same FSV constructor; its genuine duplicate-key Refused(InvalidDeclaration) yields GeneratedEnvironmentRejected at the declaration occurrence before body operations/charges, retaining the original typed diagnostic. No synthetic declaration, empty fallback, injected error or production hook is used. Actual constructor storage-budget exhaustion (WorkspaceLimit) and cancellation (Cancelled) remain distinct typed stops; Allocation/Capacity stops remain distinct typed body failures, verified by inspection of the eval::settle arm. | Test and Inspection (TC-031, TC-057) |
| FR-021-AC-40 | The generated guard uses the same checker-issued selection.signature().result() and actual owner FSV environment, never a replacement result type. Undefined, Refused and Incomplete retain their variants, payloads and admitted charge prefixes; their evaluation locations follow AC-43's stop-boundary rule. Err(EnvironmentFailure) remains BodyFailure::QsvEnvironment / CallFailure::Body, never false, Completed or a genuine invariant fault. Boolean/Integer result membership allocates no storage: Allocation/Capacity mapping has inspection evidence with no execution credit. The first shipped allocating-result membership family activates the actual-request execution condition in TC-057 and IR-1235. | Test and Inspection (TC-031, TC-057) |
| FR-021-AC-41 | For a plain strict-reader-admitted V1 package, after existing duplicate, capability and item-precedence checks, an eligible selected call item or declaration body with an admitted `Unsupported` accounting record whose `node_tag` is `"temporal"` and whose requested-root-kind view is `NotAdmitted` causes whole-call `OracleGenerationError::UnauthenticatedRequestedRootKind { request_index, node_id }` before claim map, schedule, oracle or partial publication. These V1 facts trigger refusal without deciding whether the requested root is direct `formula`, direct `fairness` or a temporal clause. For a direct call item the error names its own driver request index and call-node root; for a declared body reached through a distinct valid call item it names the body's declaration driver request index and body root, never that call item's index/root. The lowest eligible driver request index wins across both kinds, independent of function and item slice order. The first reachable `unsupported_node_id` and `node_tag` do not substitute for the requested root. The same canonical V1 bytes read through authenticated `read_with_source` retain AC-11's clause blocker and AC-33's direct formula/fairness `Unsupported` claim, including unaffected sibling results. A plain-read request without an eligible temporal-tag `Unsupported` record retains its existing result. | Test (TC-031) |
| FR-021-AC-42 | The emitted function-oracle crate, compiled with `cfg(kani)`, declares every `body_{symbol}` module `pub(crate)` with a `pub(crate)` `Factory` and omits every `oracle_{symbol}` host entry, and compiled without `cfg(kani)` is unchanged (all `oracle_{symbol}` entries present and behaving as AC-35 through AC-37 require). A source-level check of the emitted text proves the `#[cfg(not(kani))]` gate on each host entry and the module visibility; the Kani obligation and its explicit exclusions are as stated in Behavior, and no test, doc comment or matrix row credits the host glue to a Kani proof. | Test (TC-031), Inspection |
| FR-021-AC-43 | Given a checked scalar function whose result expression is stopped by a work limit of one, the generated oracle and an independent FR-485 application of the same checked source return the same `Incomplete` payload and admitted charge prefix. Both evaluations name the checked result occurrence with `Location::root(Origin::Body { function, index })`, including the same depth and last index. A completed invocation has no result location. The generated wrapper also assigns that occurrence to body-local `Undefined` and `Refused` results, while an earlier preparation stop and a nested child's location retain their own origins. | Test and Inspection (TC-031) |
| FR-021-AC-44 | For each non-nested function-body claim the Kani-harness entry emits (nested-call bodies are outside the Kani obligation per Behavior), the `cfg(kani)` items of the emitted crate rebuild the prepared function from the literal descriptors Behavior lists, call `TypeEnvironment::bounded_with_cancel` and, for each union declaration, `seal_union_verified`, and run `PreparedFunction::ready` and `finish` with their `admits` guard. The text of those `cfg(kani)` items holds no pre-built `TypeEnvironment`, membership verdict or environment refusal and no `CheckedPackageV2::read` call; `cfg(not(kani))` host items may call the reader. The descriptors come only from the entry's genuine reader, acquisition and selection path, never hand-built or caller-supplied. No test, doc comment, proof note or matrix row credits reader decode or admission to Kani. | Inspection, Test (TC-031) |
| FR-021-AC-45 | For every harness the entry emits, the emitted crate embeds under `cfg(not(kani))`, identically to the values the entry used at generation, every input of the genuine path (the retained package bytes, `CheckedPackageReadLimits` and evidence features, the `CheckedFunctionSource` fields: source identity, path, source bytes, package bytes, dependency input, stage and replay limits and body resources, and the function node id), and carries a `cfg(not(kani))` host test (`PreparedFunction` is private to that crate) that (a) runs the unmodified `CheckedPackageV2::read` over the embedded bytes and requires `CheckedPackageV2ReadResult::Admitted`; (b) runs acquisition, selection, `checked_function_declarations` and `PreparedFunction::new` through the genuine path over the reader's own `Admitted` output as the admitted unit and declaring package, requiring `Ok`, and (c) requires the value rebuilt from the descriptors to equal it field by field: environment (compared with `TypeEnvironment`'s semantic equality, which ignores `admission_work_units`, or the `EnvironmentFailure` refusal by its derived equality), parameters, result and location; `PreparedFunction` and `Cancel` have no equality, and the shared limits and cancel source are the same value on both sides. A reader result other than `Admitted`, a genuine `Err(CheckedFunctionError)`, a failed descriptor rebuild or any field difference fails the test, never skips it. | Test (TC-031) |
| FR-021-AC-46 | The Kani-harness entry refuses at generation time, with a typed refusal and no harness, const or partial bundle, each of six causes kept apart: the reader's `Refused(CheckedPackageRefusal)`; its `Incomplete(CheckedPackageIncomplete)`; its `CatalogUnavailable(CatalogReadError)`; and any `CheckedFunctionError` from acquisition, selection, `checked_function_declarations` or `checked_composite_declarations`, carried as its `CheckedFunctionErrorCode`; a requested claim whose selected body is a nested call, which is outside the Kani obligation per Behavior, refused with its own typed cause naming the function and emitting no harness, no const data and no host differential for it, decided before any name or index lookup can refuse first; and a requested function whose selected body is not a two-operand supported integer scalar or equality operator, whose qualified name is not a single segment, or which has no body index in the package's source order, refused as `KaniUnsupportedBody` with its reason (`BodyShape`, `QualifiedName` or `SourceIndex`) and never as `InvalidPlanState`, which stays reserved for renderer-internal inconsistency. IR-1244 adds six distinct `OracleGenerationError` variants for them (names chosen by the coder; no existing variant describes them). The entry takes the unit's (and, once IR-1122 lands, an imported owner's) retained bytes, reads them itself and uses only the reader's `Admitted` output as the admitted unit and declaring package; it accepts no separately supplied admitted package and no caller-supplied body classification: the entry takes no `ExactFunctionDeclaration`, and classifies the body form (`ExactFunctionBody::Call` or not) itself from the reader's `Admitted` graph for the function node id, so no caller input can bypass the nested-call refusal. An unrelated admitted request in the same call is unchanged. These are generation-time refusals, distinct from AC-47's run-time differential controls. | Test, Inspection (TC-031) |
| FR-021-AC-47 | Over a tagged fixture with a record or union declaration, a parameter and a result type that differ observably from each replacement below, AC-45's differential passes for the unmutated harness and fails for each of these adverse controls: one const declaration member's value type, identifier or presence changed; the const result type changed; one const parameter type changed; the const location changed; a second genuine source (source, acquisition and retained bytes all of the second source) whose selected declaration or signature differs, run against the first source's descriptors, giving a field difference; retained bytes that the reader admits but that differ from the acquisition's package (the second genuine source's bytes with the first source's acquisition kept), where the test asserts `Admitted` first and the failing step is the genuine path's `Err(CheckedFunctionError::OwnerIdentityMismatch)` from `select_checked_callable`'s comparison against the acquisition, not the reader; and the retained bytes truncated so the reader returns `Refused`. This criterion is a fixture test and is not required of every emitted harness; AC-45 is. | Test (TC-031) |

### Mutations these criteria detect

Each criterion is recorded with the mutation it exists to catch; a criterion without one is not
written.

| ID | Mutation that breaks it |
|----|-------------------------|
| FR-021-AC-1 | Abort the whole request on one refusal or assign a schedule root to a refused item. |
| FR-021-AC-2 | Compare only with the former runtime port or build the direct application from emitted source, so two matching errors pass. |
| FR-021-AC-3 | Read function identity from emitted source, so a mutated schedule and claim map agree falsely. |
| FR-021-AC-4 | Collapse distinct input refusals into one generic cause. |
| FR-021-AC-5 | Validate arguments in a different order or schedule `function.call` after body work. |
| FR-021-AC-6 | Schedule an unsupported-capability function as applicable or defer its refusal to a meter charge. |
| FR-021-AC-7 | Keep a fixed depth ceiling, recursively traverse the V2 graph, or emit nested Rust expressions; the deep compile case refuses or overflows. |
| FR-021-AC-8 | Mark a kernel-mode package applicable. |
| FR-021-AC-9 | Turn a denied `function.call` into a completed value or apply the denied charge. |
| FR-021-AC-10 | Schedule a function with a reference-typed signature instead of its typed blocker. |
| FR-021-AC-11 | Merge distinct upstream blockers or schedule a model, state, temporal or protocol node. |
| FR-021-AC-12 | Insert a stub instruction for a body whose lowering or classifier failed. |
| FR-021-AC-13 | Order claims by function name alone or by request position, changing output under permutation. |
| FR-021-AC-14 | Emit a hardcoded charge or result value, require the deleting Runtime `exact` dependency, or produce a crate that does not compile. |
| FR-021-AC-15 | Store every full root-to-node path or an empty path at every call point; the former is quadratic and the latter loses source position. |
| FR-021-AC-16 | Read dynamic location or losses as if a FSL application API populated them. |
| FR-021-AC-17 | Take function origin from request ordinal or emitted source instead of the binding, allowing claim and source to drift together. |
| FR-021-AC-18 | Claim or present as evidence agreement with the FSL-owned application authority in a test name, trace tag, output line, doc comment, TC-031 step or matrix row. |
| FR-021-AC-19 | Leave a panic token in schedule source. |
| FR-021-AC-20 | Fold one result distinction (completed, undefined, refused, incomplete, checked-invariant) into another in the schedule. |
| FR-021-AC-21 | Allow `Negate` to reach an unreachable arm instead of refusing it before schedule emission. |
| FR-021-AC-22 | Let duplicate declaring-node ids survive into the instruction table, collapse pair members, or choose a request-order-dependent refusal. |
| FR-021-AC-23 | Mislabel an admitted `Failed(Bytes)` record as work exhaustion, or synthesize a ContractPackage when Contract IR's byte ceiling returns no package so CG fabricates claims or artifacts. |
| FR-021-AC-24 | Key an item by the call node, applied function's declaring node id and arguments only, so every unknown name on one call node shares one key and the second name is reported as `DuplicateRequest` and lost (the `zz_unknown` and `aa_unknown` example fails); or key an item by its request position, so the same unknown name requested twice yields two entries (the `zz_unknown` twice example fails); or put the name ahead of the declaring node id in the key, so `add_fn` sorts before `zz_unknown` (the `add_fn` and `zz_unknown` example fails); or compare names case-insensitively, so `aa_unknown` sorts before `Zz_unknown` (the `Zz_unknown` example fails); or break ties by request position, so the order changes with the request order (the both-orders check fails, and so does the duplicate-node pair example, whose order is `{ N1 }`, `{ N2 }` for `m_multi` and `z_pair` and reversed for `z_multi` and `a_pair`). |
| FR-021-AC-25 | Skip instruction or location charges, check after emission, or expose a partial instruction root on refusal. |
| FR-021-AC-26 | Compute a right operand before testing the left stop condition; a denied left charge then admits a right charge. |
| FR-021-AC-27 | Treat a nested application as an inline recursive V2 term, bind callee by name alone, or accept an unbound/shared/cyclic expression edge. |
| FR-021-AC-28 | Keep the fixed 1 MiB source ceiling or check it only after publishing; the raised-limit deep source refuses or leaks partial output. |
| FR-021-AC-29 | Copy a full path into every record or fail to charge path expansion; the deep map grows quadratically or bypasses query limits. |
| FR-021-AC-30 | Accept `u64::MAX` and increment a `u64` at the first denied charge; the refusal wraps or panics. |
| FR-021-AC-31 | Count schedule-source compilation as execution evidence, or present an owner-path run as evidence without a FSL application API. |
| FR-021-AC-32 | Keep the deleted Contract Runtime `exact` port reachable through a re-export, wrapper or compatibility layer. |
| FR-021-AC-33 | Classify a directly requested formula or fairness root as the clause's QSL-121 blocker, classify a lowered `case` body or call item as `FormMismatch`, substitute the unsupported body root for the distinct valid call item and thereby mask the body's refusal, or omit the affected call item's claim while its healthy sibling is scheduled. |
| FR-021-AC-34 | Submit all 129 Call body roots to one Contract IR lowering request, duplicating their transitive suffixes until the unchanged 1,048,576-byte ceiling refuses an admitted public-generation chain. |
| FR-021-AC-38 | Supply an injected refusal instead of a real wrong completed value, alter the shipped result guard, use a caller-chosen result type, mislocate the result occurrence or discard an admitted charge prefix. |
| FR-021-AC-39 | Duplicate an owner declaration in production, invent a malformed declaration instead of resubmitting an authentic one, erase optional field presence, map a resource failure to GeneratedEnvironmentRejected or run a body operation before environment admission. |
| FR-021-AC-40 | Derive the result type outside the selected signature, turn an undecided membership error into false or Completed, relabel stopped outcomes, claim primitive storage-failure execution without an actual reservation or drop the first-allocating-family execution condition. |
| FR-021-AC-41 | Inspect an unavailable requested-root kind to decide whether the plain-read guard runs, infer a direct formula or fairness root from the V1 `node_tag` or a represented node, report the call item's index for a declaration-body refusal, or change the selected index when either slice is permuted. |
| FR-021-AC-42 | Leave an `oracle_{symbol}` host entry compiled under `cfg(kani)` (re-importing the FSL compiler into the proof), gate out the body module so the proof has nothing to drive, add a FSL-closure constructor from bytes, or credit registry/selection/begin_call behaviour to the Kani proof. |
| FR-021-AC-43 | Leave the generated body wrapper's stopped `Evaluation.location` empty, use the requested call site's origin in place of the checked result occurrence, or change a stopped payload or charge prefix while assigning the location. |
| FR-021-AC-44 | Hand-build or accept caller-supplied descriptors, emit a pre-built `TypeEnvironment`, a membership verdict or an environment refusal as data, drop `ready`/`finish` or the `admits` guard from the `cfg(kani)` items, call `CheckedPackageV2::read` under `cfg(kani)`, or credit reader decode to a Kani proof. |
| FR-021-AC-45 | Compare only some fields, compare the descriptors to themselves instead of to the genuine owner-path value, skip the `Admitted` requirement or the genuine `Err` check, run the genuine path over inputs not embedded identically to generation, feed it a package other than the reader's own output, or emit the differential for only some harnesses. |
| FR-021-AC-46 | Silently emit nothing, or a harness, for a nested-call body instead of its typed refusal; generate a harness from a reader-refused, reader-incomplete, catalog-unavailable or acquisition/selection-refused input, report an unsupported body, a multi-segment name or a missing source index as the renderer-internal `InvalidPlanState` or as a nested-call refusal, drop the refusal into a partial bundle, merge the reader's `Refused`, `Incomplete` and `CatalogUnavailable` causes or hide them behind an unrelated variant, accept a separately supplied admitted unit or declaring package instead of the reader's own output, or let a caller-supplied body classification override the entry's own. |
| FR-021-AC-47 | Accept a differential that passes after one const member, the result type, a parameter type, the location, a second genuine source, admitted bytes differing from the acquisition's package or truncated bytes is applied; or use bytes the reader refuses and so never reach the `OwnerIdentityMismatch` step. |

## Dependencies

- **Upstream**: [FR-014](./FR-014-exact-scalar-oracles.md),
  [FR-018](./FR-018-composite-equality-oracles.md), Contract IR FR-036/FR-038
  (admitted CheckedPackage V2 lowering), FSpec FR-322 (flat V2 body grammar)
  and FR-460 (no depth caps).
- **FSL owner path**: FSL FR-485 specifies checked-closure acquisition,
  callable selection, generated-body registration and application through
  `fsl_replay` and the shared filament-eval leaf, subject to FR-262's
  authoritative root call site. The FR-485 facade is available on FSL main
  through merged #1483; CG still must implement and verify the IR-595 consumer
  against its leaf root-site behavior. FR-485 is the sole permitted CG
  application route under T12-A. This target does not establish independent agreement
  with the FSL value authority, which remains IR-842's obligation.
- **Owner declaration and resource contracts**:
  QSL-1105 and FSL FR-485-AC-18 supply the selected owner's immutable nominal
  views with exact member types and presence. QSL-1107 supplies the typed
  body-resource channel. IR-1235 retains the
  conditional result-membership storage execution obligation.
- **Downstream**: [TC-031](../matrix/TC-031-function-application-oracles.md).

## Status

AC-7 remains unverified. The current source-bound V2 fixture's wire sizes were
measured before reader admission; no admission, lowering or generation was
attempted for these depth samples. The default reader byte limit is 1,048,576.

| Fixture | Serialized bytes | Within reader byte limit |
|---------|-----------------:|:------------------------:|
| Minimal checked-package base plus integer type | 11,505 | Yes |
| Base plus `FN_ADD` | 21,313 | Yes |
| One chain function | 39,423 | Yes |
| 128 chain functions (`MAX_CALL_DEPTH`) | 1,355,522 | No |
| 129 chain functions (`MAX_CALL_DEPTH + 1`) | 1,365,888 | No |

The required 100,000-node graph remains the AC-7 acceptance target. The
measured 128- and 129-function chain fixtures exceed the V2 reader's byte
budget. This result is limited to those serialized fixtures; whether a smaller
valid encoding fits remains unresolved under IR-768. These measurements do not
establish AC-7 admission or generation.

The target-neutral graph analysis, flat schedule, compact location map and
caller limits are planned in IR-511. The current implementation and existing
TC-031 corpus still use the former Contract Runtime `exact` port. Its
behavioral obligations are retained by AC-2 through AC-5, AC-8, AC-9,
AC-14, AC-16, AC-17, AC-19 and AC-20. The historical port is not the target
architecture and no compatibility surface is specified. TC-031 records the
schedule-compilation gate; it does not establish owner-path execution.
AC-2, AC-4, AC-5's corpus half, AC-9's agreement vectors, AC-17's runtime
check, AC-32 and AC-35 through AC-37 remain PLANNED pending the IR-595 CG
consumer and TC-031 verification against the delivered FSL FR-485 facade and
FR-262's root-call-site leaf behavior. IR-853 is Done;
its obsolete blocked-by text gives no acceptance credit. CG must replace the
RT `exact` imports and execute the FR-485 corpus before closing these rows.

## Out of Scope

- Producing dynamic invocation location and loss reporting inside CG; the
  planned FR-485 owner path returns them through the leaf evaluation result.
- Standalone expression evaluation outside a named function application.
- Counterexample replay, model graph, identity, reachability, temporal and
  protocol oracles.
- Constructing a function declaration without a lowerable admitted body.
