---
id: AD-001
title: Contract codegen architecture
type: ArchitectureDescription
status: accepted
owner: codegen-maintainers
system: filament-contract-codegen
relationships:
  - target: ix://agent-ix/filament-contract-codegen/ADR-001
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-002
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-003
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-004
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-011
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-013
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-015
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-018
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-251
    type: references
  - target: ix://agent-ix/filament-spec-language/FR-288
    type: references
  - target: ix://agent-ix/filament-specification/AD-016
    type: references
  - target: ix://agent-ix/filament-specification/FR-487
    type: references
  - target: ix://agent-ix/filament-contract-runtime/FR-276
    type: references
---
# Contract codegen architecture

## System Boundary

This boundary includes the accepted proof-spine amendment below and the
legacy generator surfaces whose behavior remains in scope.

### Accepted proof-spine amendment

This document's original boundary describes the earlier admitted-package,
per-backend Kani pipeline. For the accepted linked Rust proof spine, the
26 December proof-system handoff is controlling and supersedes the conflicting
generation, replay and settlement assignments below. FSL constructs one
borrowed `ProofJob` and negotiates once. Codegen `rule-function` creates one
checked prepared member from that job and the Driver-retained source snapshot;
Kani and Verus consume that member. Codegen does not create family-specific
proof routes, a second request or limits object, or predicted observations.
It uses `Exact` unless a private constructor validates current agreement
evidence for the exact operation and law; cost remains separate. The Driver
owns provider execution and replay invocation, and FSL owns result reading and
terminal settlement. No direct CG replay call or CG terminal-value map is
part of this spine.

The older sections remain useful for the legacy oracle, strategy and
`kani-bounded/1` surfaces where they do not conflict. Their named per-family
Kani generators, backend-local proof request, execution outcome mapping and
CG replay invocation cannot be used as acceptance criteria for the shared
proof job.

The code generator turns an admitted contract package into Rust oracles, property-test harnesses,
bounded Kani obligations and their evidence, runs one Kani obligation on the installed backend,
and hands every counterexample to FSL for native replay. It is the Kani backend adapter of the
AD-016 pipeline: it selects the runtime operation per IR node at arrow 3, settles capabilities at
arrow 4's single negotiation point and generates oracles there, generates harnesses at arrow 5, and
owns the execution half of arrow 6 and the reconstruction half of arrow 7.

The generator owns:

- oracle generation: the exact complete-V1 oracles of every scalar family, the Boolean connectives
  and the bounded-integer comparisons included (FR-014), composite and structural equality oracles
  (FR-018) and function-application oracles (FR-021);
- property-test strategies and harnesses (FR-002, FR-008 to FR-013);
- Kani obligation generation, by FR-015 alone;
- capability settlement at one `negotiate_*` point over the closed `BackendKind` (FR-019) and
  generation of the items FSL `route` routed (FR-022);
- the Kani backend adapter, one implementation of the adapter trait (FR-026): execution under the
  harness identity's ceilings (FR-017, FR-028), the one
  Kani transcript parser (`src/kani_transcript.rs`), the map from a run outcome to FSL's terminal
  value (FR-029), the witness join (FR-016), the counterexample
  submission to FSL (FR-024) and the generated subject ABI (FR-025);
- publication and vacuity evidence (FR-004, FR-005).

Outside the boundary, each a dependency `Cargo.toml` names:

- Contract IR reads and lowers the package through the `CheckedPackageV2` reader and lowering.
- `filament-exact` owns kernel values, scalar types, metering and outcomes. FSV
  (`filament-semantic-value`) owns declarations, equality and enum semantics.
  Contract Runtime retains its own residual functions and execution surface;
  it is not a re-export facade for the extracted owners.
- FSL owns replay/proof types and the executor behind root `fsl-replay`, and
  FR-394's package-bound `AdmittedContext` with genuine checker-issued enum
  declaration/case keys. No FSL implementation-layer import is permitted.
- Kani and CBMC prove; the Rust compiler and proptest build and run what is generated.

## Views

Five views answer the concerns of this boundary: what is generated from which input, which runtime
surface generated code calls, how one obligation runs, how a counterexample reaches native replay,
and which failure states stay distinct.

### Generation view

The admitted `filament.checked-package/v2` remains the source of native meaning
for Contract IR lowering (ADR-001). The planned production CG decision boundary
is its one admitted FR-330 `ContractPackage` projection, under
[FR-039](../core/functional/FR-039-contract-package-consumption.md). Its typed
accounting and semantic graph supply production negotiation and generation;
the checked graph remains upstream of that boundary.

The routed path runs in four steps:

1. The driver passes the FR-331 backend provider envelope to `negotiate_backend_provider`
   (FR-019). The driver makes one projection per registered FSL descriptor into CG's own
   `BackendDescriptor`, copying its identity, advertised pairs and typed provider origin. Each
   item settles once, in the `negotiate_*` arm of its `BackendKind`.
2. FSL `route` routes each item that settled `supported`. The generator reads the candidate set
   and computes none.
3. `generate_routed` (FR-022) runs the generation arm of each routed item's `BackendKind`, keyed
   by request index. It settles nothing again.
4. The Kani arm calls `negotiate_kani_obligations` (FR-015) with one `ScalarClaim` item per routed
   item. Each harness embeds the FR-014 oracle of its claim and one non-vacuity cover.

FR-015 is the one Kani generator. Each of its harnesses embeds the FR-014 oracle of its claim,
records the ceilings it runs under and names its family (FR-028).

### V2 strategy admission view

FR-008's planned strategy request selects a checked clause id and authentic claim occurrence from
`CheckedPackageV2`. Contract IR owns the clause-context comparison accessor and decides operator,
operand provenance, observation, identity and exact i128 bounds (IR FR-038-AC-202 through AC-209,
implemented under IR-703). CG consumes that typed result, admits its narrower equal-domain i64
relation, then constructs FR-009 through FR-013 populations, census, runner and consumer fields.
CG must add a V2 comparison-oracle path for all six operators over the accessor's ordered operands. Its current exact scalar generator covers integer ordering but has no integer eq/ne
descriptor, so it cannot serve as the complete strategy comparison oracle. CG applies a typed
comparison-oracle refusal only to the selected claim; a sibling refusal does not poison it. Any
refusal leaves its selected request with no source bundle. CG uses neither a private V2 body decoder nor a second schema.

The active V1 strategy entry currently consumes `BoundPackage` and `ClauseRef`. Its replacement
change deletes that public V1 entry as it introduces the V2 selected-claim entry; it does not keep
both as supported strategy APIs. This gate is scoped to strategy and its harness. V1 Boolean/Kani
oracle consumers have separate retirement dependencies and are not claimed retired by this slice.
The FSL-produced ConfigVersion direct postcondition is the admission control; its let-bound alias
is a typed refusal. IR-703 is implemented; a CG-side real FSL producer fixture must exist before CG
V2 implementation can claim the corresponding runtime tests.

### Direct owning execution surface view

The direct-owner/enum ABI migration is planned under
[FR-018](../oracle/functional/FR-018-composite-equality-oracles.md) and
[interface-001](../core/functional/interface-001-codegen-api.md). Every generated
oracle calls the owner of its operation and interprets no expression itself:

- FR-014 scalar oracles call the kernel scalar operations over `rt::Integer` and the other exact
  scalar types.
- FR-018 equality oracles call FSV `check_type`, `check_equality` with their
  complete genuine enum index, and `CheckedEquality::evaluate`. A generated
  opaque prepared environment retains an optional immutable replay-root
  context, environment, private index, descriptors and expected package/item
  binding. Standalone None is valid only for context-free reconstruction;
  every reached nominal identity requires genuine owner context.
- FR-021 function-application oracles admit a `PackageDeclarations` through
  `PackageDeclarations::check` and apply one function through `CheckedPackage::call`.

Only the source-retaining preparation boundary calls root `compile_admitted`,
authenticates original source/lock, compares the complete recompiled package
and retains its context. That native route always supplies Some. Standalone
CG generation takes `Option<&fsl_replay::AdmittedContext>`, not a peer
`replay` module type: None does not authenticate source, and Some with a
wrong original package fails before even primitive classification. Missing
context at an actual nominal reconstruction is a typed refusal, not a key
fallback or a reclassification as Unsupported. Emitted code resolves `WireNodeId`/case
identifiers by genuine owner lookup and constructs no kernel key. The
facade's enum-only inventory leaves record/tuple owner-key lookup as separate
unresolved migration work; existing composite behavior remains required.
Scalar Boolean/integer proof execution has no added source-compiler leg.
The generated oracle remains the implementation under test; FSL context
preparation does not replace it with replay evaluation.

Each oracle takes a caller-supplied `Meter` and returns the runtime `Outcome` unchanged. A Kani
harness embeds its FR-014 oracle, so the prover proves the generated code through the same `exact`
operations the native oracle runs. A family whose production harness cannot verify within its
ceilings proves its claim over a bounded shadow instead, together with a refinement obligation that
the production code agrees with the shadow on the bounded domain (ADR-003, FR-028).

### Execution view

`execute_kani_obligation` (FR-017) runs these steps in order:

1. Check that the crate contains the harness source byte for byte.
2. Launch the installed backend under the memory and wall-clock ceilings the harness identity records
   (FR-028).
3. Read Kani's exported report once, in `src/kani_transcript.rs`, into a typed report.
4. Classify the run from that report into one `KaniRunOutcome`. A run that exceeds a ceiling is
   `inconclusive` with that ceiling's own reason.
5. Map the outcome to exactly one FSL terminal value in one total match (FR-029). A vacuous or cover-unsatisfied run maps to
   `Proved { success_checks: 0 }`, FSL's inconclusive vacuity record.

The caller retains the returned evidence.

### Replay view

A falsified run's concrete playback goes through these steps:

1. The witness join types the playback against the harness's persisted argument bindings (FR-016).
2. The backend adapter hands common CG intake one typed outcome: either a successful submission
   of assignments, backend identity, opaque obligation identity, declared domains,
   source/provenance and replay packet members, or a decode refusal carrying backend identity,
   obligation identity and typed cause. Native playback text stays inside that adapter
   (FR-024-AC-36).
3. Common intake checks every declared domain and FSL admission before replay. The adapter
   renders backend-witness values for `Witness::parse`; CG reconstructs FSL's `WitnessEnvelope`
   and reports the adapter's decode refusal or its own domain and admission refusals as typed
   evidence failures
   (FR-024-AC-37). FR-016 retains Kani-specific decoding and refusal ownership.
4. CG builds the replay request from the admitted envelope and the proving run's package
   reference, byte provision and limits, and calls `fsl_replay::replay`.

FSL recompiles the provided source and evaluates the selected function, so the verdict is
FSL's evaluation and never a value the generator supplies. A frame counterexample replays through
FSL's `replay_frame`. A corpus counterexample that has no backend transcript takes the `Input` arm
and settles `reproduced-without-witness`, which is never backend evidence.

For a minimized failure, CG owns an immutable lineage record referring to the exact FSL
envelope, opaque obligation and parent revision. FSL's envelope and packet have no lineage member;
CG neither copies nor extends them. Rejected candidates create no revision. A retained Witness
reduction uses its own backend re-run transcript, and Input remains Input (FR-024-AC-38 to
FR-024-AC-40). Prior envelopes remain equal to pre-proposal clones under FSL's
`WitnessEnvelope<P>: Eq`; prior CG record identity, parent, obligation and typed evidence fields
remain equal to captured values.

### Failure view

Invalid input, unsupported semantics, requires-bound, an absent backend, I/O failure, an incomplete proof, vacuity, a timed-out run, falsification, a malformed or
out-of-domain witness and a replay disagreement each stay a distinct typed state. None has a
success fallback, and no requirement converts one into another.

## Seams

| Seam | What crosses | Type owner | CG side |
|---|---|---|---|
| IR → CG | One admitted FR-330 `ContractPackage`, with typed accounting, source map, selected dependencies and represented bounds | Contract IR | Production CG consumes its admitted graph and never re-derives a bound from a caller descriptor ([FR-039](../core/functional/FR-039-contract-package-consumption.md), planned). |
| CG → `filament-exact` | Generated calls into `filament_exact` for kernel scalar operations, `Meter` and `Outcome` | `filament-exact` | Emits calls and charges nothing itself. |
| CG → FSV | Generated calls to `check_equality` and `CheckedEquality::evaluate` | `filament-semantic-value` | Passes checked operands and preserves the owner's outcome. |
| CG → RT | Generated calls into `filament_contract_runtime::scalar` for lazy Boolean evaluation and `filament_contract_runtime::exact` for runtime-owned package and function execution, including `PackageDeclarations::check` and `CheckedPackage::call` | Contract Runtime | Emits calls and charges nothing itself. |
| FSL → CG | The FR-331 envelope, its `candidates`, and the registered descriptor's typed `ProviderOrigin` | FSpec owns the envelope and candidate wire; FSL `route` computes candidates and its registry holds origin | The driver projects one FSL registry descriptor to CG's own descriptor, copying identity, advertised pairs and `origin()` without changing meaning. FR-019 reads that value; FR-022 generates for what was routed. No direct CG dependency on `fsl-route` and no origin member is added to FR-331 wire. |
| CG → FSL | `Witness`, `ReplaySource`, the counterexample envelope `WitnessEnvelope`, the replay request, `replay` and `replay_frame`; `ObligationIdentity` | FSL `fsl-replay`; `ObligationIdentity` from FSL `fsl-package` (no `fsl-replay` re-export) | Builds them and calls the facade. Target: no copy of these types in CG or in Contract IR; see Current state. |
| Backend adapter → CG common intake | Typed success submission (assignments, backend identity, FSL obligation identity, declared domains, source/provenance, replay packet members) or typed decode refusal (backend identity, obligation identity, cause) | CG intake; FSL owns envelope and identity types | Adapter keeps native text and decoding; common intake reports decode refusal, then checks domains and FSL admission for a successful submission before replay. |
| CG → FSL | The FR-331 terminal value of a run | FSL `fsl-replay` | The Kani adapter maps `KaniRunOutcome` to `TerminalValue` in one total match, one value per run (FR-029). An item settled `unsupported` at negotiation has no terminal value. |
| CG ↔ Kani | The option vector in, the exported JSON report and the printed concrete playback out | Kani | Only `src/kani_transcript.rs` reads either. The verdict comes from the report; the playback is a payload. |

## Decisions

- FSL owns the replay and proof types: `Witness`, `ReplaySource`, the counterexample envelope and
  the FR-331 terminal record in `fsl-replay`, and `ObligationIdentity` in `fsl-package` (FSL
  QSL-1109, CF-IR-04), which `fsl-replay` does not re-export. Contract IR holds no copy of them.
  CG uses FSL's `ObligationIdentity` and FSL's envelope, and keeps the Kani transcript parser as
  part of its backend adapter. The authority is the FSL API: `fsl-replay` defines four of the five
  types and `fsl-package` defines `ObligationIdentity`. `fsl-replay` already depends on
  `fsl-package`, so CG's direct dependency on it adds no crate to CG's graph.
- CG owns minimization lineage as immutable records referring to exact FSL envelopes, parent
  revisions and opaque obligation identities. The FSL envelope and packet are unchanged.
- CG builds `fsl_package::ObligationIdentity` with `new(node key, model, ordinal)` or
  `from_claim_occurrence(&OccurrenceKey)`, from FSL-supplied keys (`NodeKey` comes from FSL
  accessors; CG computes no digest) (AD-003 E-1). Obligation kind and arguments are not part of
  FSL's identity; CG keeps them in its own records. CG builds its envelopes as FSL's `WitnessEnvelope` (FR-024).
- CG replays only through `fsl_replay::replay`, the layer-6 facade (FSL ADR-013 TK-01), and frame
  counterexamples only through `fsl_replay::replay_frame` (FSL FR-116). No replay path takes a
  caller-supplied executor (FSL ADR-011 FB-07).
- Contract IR's admitted `CheckedPackageV2` is the one source input model;
  [FR-039](../core/functional/FR-039-contract-package-consumption.md) makes its
  one admitted FR-330 projection the production CG decision input. FR-015 is
  the one Kani generator, and FR-014 the one oracle generator for every family
  it covers (ADR-001).
- The Kani transcript parser belongs to CG's backend adapter. Kani's printed wording is read in
  exactly one module, and a backend's native counterexample reaches FSL only as FSL's
  backend-witness transcript.
- A backend adapter is one implementation of one adapter trait, reached only through an exhaustive
  match on the closed `BackendKind` enum, and it owns its own execution evidence type (ADR-002,
  FR-026). Adding a kind without an arm is a compile error (FR-019, FR-022).
- At registration, the driver's manifest-to-FSL-descriptor conversion supplies
  `ProviderOrigin::Linked` for a compile-time provider or `ProviderOrigin::Process` for a plugin
  `hello` to FSL `BackendDescriptor::new` or `admit` (FSL ADR-029 PV-1). The FSL registry holds
  that value and checks conflicts. FSL layer R owns the closed origin vocabulary and descriptor
  semantics (FSL FR-288, ADR-029 PV-1). CG's typed `ProviderOrigin` is a local projection of FSL's
  two-valued semantics under
  ADR-013 T-7, with no independently defined category: the driver maps both FSL
  variants exhaustively into CG's corresponding variants, with no wildcard, and tests each.
  CG never infers origin from identity text, executable or provider bytes, or an
  identity-to-origin side map. Built-in Kani remains linked.
  The later process-kind classification and settlement belong to IR-629 (FSL ADR-029 PV-4).
- Every harness is bounded: inclusive bounds from the declared model domains, and a memory ceiling
  and a wall-clock ceiling in its identity. A family proves the production code where it verifies
  within them, and a bounded shadow with a refinement obligation elsewhere. Coverage is reportable
  per family, and a tightened bound is always recorded (ADR-003, FR-028).
- The generator settles each capability once. Generation, execution and replay then take the
  settlement as given.
- Retire the reserved `FR-020` number as a separate CG temporal or protocol
  **semantic oracle** requirement; it has no artifact or matrix row to implement.
  FSL's trace evaluator and model-checking semantics own temporal truth and
  replay (FSL ADR-018 SM-1, SM-7 and DS-1). FSL FR-251 derives the timed
  monitor program carried by FSpec FR-487; RT FR-276 owns execution of that
  program and remains Planned. CG does not derive a temporal formula verdict,
  protocol successor relation or monitor update in a second oracle. Its own
  temporal/protocol backend obligations remain FR-019 capability settlement
  and FR-022 generation for routed items. FR-045 separately owns only HP-2
  induction solver run records over FSL-encoded queries; it is not a general
  temporal/protocol oracle. The temporal and
  protocol arms of FR-019-AC-34 through AC-41 remain Planned in the
  [routed matrix](../routed/matrix/tests.md); retiring the unused number gives
  none of them implementation credit. The current oracle tree contains scalar,
  equality, function and condition generators; `src/oracle/mod.rs` rejects
  direct temporal formula and fairness roots, and `src/routed/capability.rs`
  has only Kani and Process negotiation arms. FR-014 and FR-018 continue to
  require typed unsupported results for forms outside their oracle families.
- Generation and execution are separate claims. A generated harness records proof execution as
  `not_run`, and only an observed run with every cover satisfied is `verified` (FR-015, FR-017).
- Separate-obligation harnesses are lowered against `cadical` with no stubbing option, and every
  symbolic argument is assumed inside its IR `bounded_domain` (FR-015).
- State reaches a generated subject by `&mut` reference to a harness-owned value. The frame harness
  is written over AD-016's frame subject (ADR-004, FR-025).
- `quote`, `syn` and the bounded renderer emit Rust syntax. Stable ordering and path-independent
  names make regeneration byte-identical (NFR-001).

## Current state

The views and decisions above state the target. At this revision:

- `src/replay/witness.rs` decodes the playback into `fsl_replay::WitnessValue`; it imports no Contract IR witness type.
  The bounded-Kani corpus (`src/kani/generate/corpus/bounded_kani_corpus.rs`) generates and classifies cases and
  retains no counterexample packet. Its replay method (`BoundedCorpusCase::replay_counterexample`,
  with `compile_corpus_fsl_package` in `src/replay/function.rs`) is live today, serves only its
  graph and collection cases, and is dropped, not re-homed, by the final retirement slice
  (FR-015-AC-111); the real-Kani replays of FR-015-AC-99 and FR-015-AC-106 replace it.
- Function replay (`src/replay/function.rs`) decodes the persisted Kani playback, checks each
  decoded argument against its declared domain before replay, renders FSL's `Witness` and calls
  `fsl_replay::replay`. Its function path builds a replay request but no counterexample
  `WitnessEnvelope`. Frame replay (`src/replay/frame.rs`) checks decoded state-field ranges and
  the invocation's pre snapshot, constructs a `WitnessPacket`, admits it through
  `WitnessEnvelope::reconstruct`, then calls `fsl_replay::replay_frame`. That frame packet's
  `declared_domains` is still empty pending FSL's domain-key decision. The common typed intake
  of the replay view remains planned; the current paths perform their checks separately.
- V1 paths remain live: `src/oracle/boolean_v1.rs`,
  `src/kani/generate/v1_bundle.rs`, `src/kani/generate/corpus/bounded_kani_corpus.rs`,
  `src/kani/generate/lower/bounded_kani_profile.rs` and the `BoundClause` arm of FR-015's
  `ObligationItem`. The FR-002 and FR-008 to FR-013 strategy generators still read V1
  `BoundPackage`. FR-015's V2 contract-clause criteria remain planned, so AD-004's steps 4c
  through 4g have not yet retired these paths. The bounded-profile classifier, three
  finite-input lowerers and corpus emitter have interim ownership under FR-015-AC-82 to
  FR-015-AC-94; its current generated-case classification retires at AD-004 step 4g
  under planned FR-015-AC-95, reached by the per-family slices FR-015-AC-109 to AC-111. The corpus
  retains no counterexample packet or native replay result.
- No backend adapter trait exists yet. The runner enforces a wall-clock and memory ceiling,
  and `src/kani/terminal.rs` maps a Kani run outcome paired with its replay settlement to a
  FSL terminal value (FR-029); neither fact completes the planned adapter trait.
- FR-014, FR-015, FR-024 to FR-026, FR-028, FR-029 and the test matrix record which criteria each of these leaves
  planned.

## Risks

- Kani publishes no machine-readable verdict, so a Kani release that changes its wording changes
  what the transcript parser recognises.
- Kani tractability over production data structures is measured only for single scalar operations
  and, as of IR-241, for composite equality, where reaching the production `Value` type did not
  finish in the probes FR-028's Rationale records; composite equality therefore takes a bounded
  shadow (FR-015-AC-69). Which other families need one is known only once their runs are measured
  (ADR-003).
- The frame lowering waits on FSpec (ADR-004).
- Platform formatting and path behaviour can threaten byte reproducibility.
- The runtime release decision remains a human decision.
