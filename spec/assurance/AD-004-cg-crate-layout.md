---
id: AD-004
title: "CG crate layout: subsystem directories, one input model, one Kani generator"
type: ArchitectureDescription
status: accepted
owner: codegen-maintainers
system: filament-contract-codegen src layout (module tree, dependency direction, the one Kani generator, the Kani run and output edge, shared helpers, identities, IR node access)
relationships:
  - target: ix://agent-ix/filament-contract-codegen/AD-001
    type: references
  - target: ix://agent-ix/filament-contract-codegen/AD-002
    type: references
  - target: ix://agent-ix/filament-contract-codegen/AD-003
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-001
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-002
    type: references
  - target: ix://agent-ix/filament-contract-codegen/ADR-003
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-005
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-038
    type: references
  - target: ix://agent-ix/filament-contract-ir/ADR-0056
    type: references
---
# CG crate layout

AD-001 states what the generator is and which seams it has. This AD states how `src/` is cut so
that the code matches the subsystems in the Subsystem Registry of [spec.md](../spec.md): the
directory tree, which module goes where, which way imports may point, and what is deleted. It is
the design that IR-348 implements. It describes this repository only. Seams to IR, RT and FSL are
AD-001's. The replay seam (AD-002) and the evidence chain (AD-003) are the seam descriptions of
IR-324; both are merged, and this AD references them.

The accepted linked Rust proof spine supersedes any conflicting Kani-only
layout assignment in this historical crate-layout description. The layout
does not authorize separate Kani and Verus preparation, family-owned request
types, repeated live-source reads, or Codegen-owned replay/terminal
settlement. The controlling owner and qualification boundaries are in AD-001's
accepted proof-spine amendment and FR-022. The layout's existing modules may
be reused behind the shared prepared-member boundary.

The planned HP-1 two-call family (FR-022) lowers the genuine FR-180 checked
occurrence through that shared boundary and the existing `HarnessSpec` and
renderer. The family supplies two ordered independent lane bindings and the
relation goal. The shared renderer retains the feasibility cover after the
ordered premises and before either actual call. The family reuses the
existing E9 tuple replay and its original obligation binding. The proof
artifact and end-to-end producer integration remain IR-1466 work.

## System Boundary

In scope: every file under `src/`, the import edges between them, the public entry points that
`lib.rs` re-exports, and the helper, identity, node-access and version-profile code the modules
share. Also in scope are the two layout exceptions recorded in `spec/spec.md` (FR-005 and the
SuiteRegistry file), which the Subsystem Registry defers to this AD and which this AD settles.

Out of scope: behaviour. Every requirement keeps its id and its criteria. No requirement id is
minted here; the labels `L-1` and onward are local to this document, as the labels in the other
ADs are. Two places record the design intent of a behaviour change that its own requirement ticket
carries, and say so where they do: step 4c (a V2 input for the contract families) and step 5 (the
terminal map). They add no behaviour claim of their own. Also out of scope: IR's and RT's own
layouts, FSL's types, the error envelope, the `unreachable!` arms on RT enums and the test
conventions. They are listed under Risks as uncovered.

## Views

The layout is described from its original measured baseline, the target tree, the map from every module to its
subsystem, the dependency direction, the one Kani generator, the Kani run and output edge, the one
input model, the shared core, and the two recorded exceptions.

The original measurement and step-2f item tables below are historical migration records, not a
current source inventory. At the current source state, the collection family uses `HarnessSpec`
and `render.rs` (step 4h, PR #588); the V1 Kani bundle, clause arm and routed form are deleted
(step 4f, PR #601); and state-clause falsification is parsed at the classifier boundary and
decoded from typed `Playback` (step 5 state-clause slice, PR #605). The remaining exceptions are
listed under Interim exceptions; no acceptance criterion is discharged by this inventory update.

### Original state (measured before migration)

Measured on this repository after the subsystem restructure (PR 213), by reading `src/lib.rs` and
grepping `src/`. Counts exclude `#[cfg(test)]` modules unless said so. The line numbers cited in
this section were read then and are not kept current; the item names are the reference. The step
2f item map below is keyed by item name, never by line.

- `src/` holds 26,687 lines in 27 modules, all flat. `lib.rs` declares them, and only
  `bound_strategy` is a directory (and the one `pub mod`, at `lib.rs:49`). The largest are
  `exact_scalar` (4170 lines), `kani_obligations` (2697), `composite_equality` (1702),
  `kani_execution` (1492), `bounded_kani_corpus` (1480), `exact_function` (1384), `oracle` (1306)
  and `state_frame` (1156).
- The directories do not match the spec subsystems. The registry names seven subsystems and
  `spec/` has a directory for each, but `src/` has none of them.
- **Import cycles.** The ticket names two. Re-measured, neither is a cycle in non-test code.
  `kani_execution` imports `kani_obligations`, `kani_transcript` and `state_frame`, and none of
  those imports it back; `kani_obligations` imports no `kani_execution` item. The one back-edge in
  the pair `kani_execution` and `kani_transcript` is `use crate::kani_execution::{classify_kani_run, ...}`
  inside `kani_transcript`'s own `#[cfg(test)]` module, which also imports `KaniInconclusiveReason`
  and `KaniRunOutcome`. Step 2f dissolves it by moving the tests that classify to
  `kani/classify.rs` (see the step 2f item map). No
  strongly connected component exists among the non-test `use crate::` edges. The structure that
  produces cycles is still there, for two reasons:
  - 12 files import at least one item through the crate root (`use crate::{..., OracleRequest, ...}`
    beside module paths, and `use crate::OperationClaim`), at the time of writing, measured after
    step 2c (an earlier draft of this AD said 17). The 12 are `bound`, `bound_coverage`,
    `bounded_kani_corpus`, `harness`, `kani`, `kani_obligations`, `routed_generation`,
    `state_frame`, `strategy`, `bound_strategy/census`, `bound_strategy/generation` and
    `bound_strategy/population`; the count includes `#[cfg(test)]` modules, and six further files
    use `use crate::{...}` with module paths only. Two more files reach a root item by an inline
    path, not a `use` line (`crate::GenerationDiagnostic` in `kani` and `kani_obligations`). So the real edge is hidden behind `lib.rs`'s
    `pub use` list and an import of a root item can close a loop with no module name in sight.
  - Utility modules sit in the wrong place. The V1 `kani` module is a helper library for the V2
    path (`kani_obligations`, `state_frame`, `kani_witness_join` and `bounded_kani_corpus` import
    `adapter_options`, `i64_literal`, `readable_component`, `KaniBindingRole`, `KaniSolver` and
    `deterministic_json` from it), and `exact_scalar` is a walker library (`kani_obligations` and
    `state_frame` import `bound_members`, `aggregate_members`, `operand_ranges`, `literal` and the
    `*_MEMBERS` tables from it).
- **Edges that would break a downward-only rule.** A rename cannot remove them, so the plan removes
  them first (step 2):
  - `bound_coverage` imports `BoundOracleGeneration` and `GeneratedBoundOracles` from `bound`
    (`bound_coverage.rs:8-11`). `bound` generates oracles, so it belongs to the oracle subsystem;
    FR-004 (evidence) already `depends_on` FR-014 (oracle).
  - `bound` imports `PublicationDiagnostic` (`bound.rs:9`, `:94`) and the publication limits, and
    `ArtifactBundle::new` returns `PublicationDiagnostic` (`publication.rs:86`). The bundle, its
    limits and its diagnostic are one unit that every generator builds, so they belong to `core`.
  - `kani_execution` imports the harness types `KaniObligationHarness`,
    `KaniScalarObligationHarness` and `ObligationKind` from `kani_obligations`, and
    `StateFrameHarness` and `StateFrameProperty` from `state_frame` (`kani_execution.rs:45-52`);
    its tests import the same `state_frame` harness types (`:903`, `:947`). `kani_witness_join` and `spine_replay`
    import `ObligationBinding` and `KaniObligationIdentity` from `kani_obligations`. These are
    harness and identity record types, and they belong below both the generators and the runner.
- **Harness generators.** Four modules hold seven Kani source templates:
  1. `src/kani.rs` `generate_kani_bundle` (`:314`; template at `:814`), a `proof_for_contract`
     harness over V1 (`KaniRequest` takes `TypedExpression`, `kani.rs:156-176`). It emits no
     `kani::cover!`. Nothing in `src/` calls it; it is public, and `tests/it/kani_generation.rs`
     drives it.
  2. `src/kani_obligations.rs` `render_scalar` (`:2016`, template `:2057`, cover `:2082`), the
     precondition harness (`:2187`, cover `:2190`) and the contract harness (`:2285`, cover
     `:2288`). One file, three templates.
  3. `src/state_frame.rs` (`:1075` comparison harness, `:1099` assertion harness), both with a
     cover, reached by `generate_state_frame_obligations`, a second public entry beside
     `negotiate_kani_obligations`.
  4. `src/bounded_kani_corpus.rs` (`:588`), a plain `#[kani::proof]`. It has no `src/` caller.
  The cites in IR-344 (`kani.rs:314`, `kani_obligations.rs:2016`, `state_frame.rs:1075` and `:1099`)
  are correct. The first and fourth emit no cover, as IR-464 says.
- **Which families are V2.** The scalar family (`ScalarClaim`, `lower_scalar_claim`, `render_scalar`)
  and the frame family (`state_frame`, which reads `CheckedPackageV2` nodes) are V2. The
  precondition, postcondition and invariant families, the contract family, are V1 only:
  `lower_clause` takes `&BoundClause` (`kani_obligations.rs:1069`), `ObligationKind::Precondition`,
  `Postcondition` and `Invariant` come only from V1 `ClauseKind` (`:1060-1066`), and the
  precondition and contract templates render that V1 lowering. No V2 contract arm exists.
- **Input models.** `negotiate_kani_obligations` takes `ObligationItem::BoundClause` (V1,
  `BoundPackage`) and `ScalarClaim` (V2) and refuses a mix. The V1 readers are `oracle` (the
  Boolean oracle), `harness`, `bound`, `bound_strategy`, `bound_coverage`, and in `kani` the bundle
  and the `BoundClause` arm. The enum and `i64` campaigns (`strategy`, which becomes
  `strategy/campaign.rs`) read no `BoundPackage`; `bound_strategy` (FR-008 to FR-013) is a V1 reader
  whose planned V2 replacement criteria are in the IR-364 gate below.
- **Helpers.** `fn artifact(path, contents)` is defined 9 times and each is a one-line
  call to `Artifact::new` (`oracle`, `kani`, `harness`, `strategy`, `bound_strategy/generation`,
  `kani_obligations`, `exact_scalar`, `composite_equality`, `exact_function`).
  `deterministic_json` is defined twice with two error types (`oracle.rs:1111`, `kani.rs:1045`),
  both plain `serde_json::to_vec` plus a newline, not RFC 8785. Hex encoding is written twice
  (`composite_equality.rs:1293` and a `{:x}` format of FSL's `ByteDigest` in the corpus). No `sha2`
  call exists in `src/`; digests go through `fsl_replay::ByteDigest` (corpus, `spine_replay`). Two
  test helpers named `sha256_hex` are identical.
- **Raw IR walking.** Four modules walk checked-package body terms by hand over
  `serde_json::Value`: `exact_scalar` (25 `.get("..")` calls), `state_frame` (31),
  `composite_equality` (11) and `exact_function` (3), 70 call sites in all (63 lines), plus
  `.as_str()`, `.as_u64()` and `.as_object()` calls on the results. `CheckedNodeTag` is used for tag
  comparison, and `CheckedNodeKind` is used nowhere in `src/`. Operator identity is a string kept
  in three tables (`exact_scalar`, `kani_obligations`, `state_frame`).
- **Identity types.** `module_symbol` and `harness_symbol` are `pub String` on three
  identity structs (`kani_obligations.rs:478` and `:535`, `state_frame.rs:218`), and
  `generate_routed` pairs harnesses to records by that string.
- **Version profile.** The emitted oracle crate's `Cargo.toml` template, with its runtime dependency
  spelling and `RUNTIME_REVISION` (`oracle.rs:13`), is written out in three emitters
  (`exact_scalar.rs:2817`, `composite_equality.rs:1573`, `exact_function.rs:1378`). Contract
  spellings (`filament.backend-provider/v1`, `filament.capability-kind/v1`, the bundle, proof-graph,
  corpus and coverage schema ids) are constants in six modules, and the request contract
  spellings are literals in `spine_replay.rs`.
- **A tool digest existed, and is deleted.** `ReplayInputs::backend_manifest` was "the digest of the tool manifest of
  the backend that found the counterexample" (`spine_replay.rs:197-199`, plumbed at `:360-361`),
  a public field.

### Target directory tree

```text
src/
  lib.rs                      declares directories, re-exports the public API, holds no logic
  core/                       leaf: depends on nothing else in the crate
    artifact.rs               Artifact, ArtifactBundle, its size limits and the generated-source cap
                              (`MAX_GENERATED_SOURCE_BYTES`), PublicationDiagnostic with
                              its code and PublicationDestinationState (no I/O)
    source_map.rs             SourceProbe, SourceRegion
    canonical.rs              the one caller of filament-canonical's encoder and digest
    identity.rs               HarnessSymbol, ModuleSymbol, HarnessPath
    ir/                       the one typed node-access layer over CheckedPackageV2
    profile.rs                the version profile: every spelling this build emits or requires
    diagnostic.rs             GenerationErrorCode, GenerationDiagnostic, GenerationTerminalState
    naming.rs                 bounded readable components, unique names, symbol derivation
    test_support.rs           `#[cfg(test)]` only: target-owned scratch directories shared across
                              subsystem unit tests; imports only std
  oracle/                     FR-014, FR-018, FR-021, FR-031 (boolean_v1.rs)
    claim.rs                  ClaimMap, ClaimDisposition, OracleGenerationError (was generation)
    scalar/                   was exact_scalar; step 2d moves it whole, step 3 splits it
      mod.rs                  public scalar API and generation orchestration
      derive.rs               descriptor derivation from admitted nodes
      lower.rs                checked-node access, bounds and operation validation
      render.rs               generated oracle source and artifact construction
    equality/                 was composite_equality
    function/                 was exact_function
    boolean_v1.rs             V1 Boolean oracle; deleted with V1 (see One input model)
    bound_v1.rs               V1 bound oracle generation (was bound); deleted with V1
  strategy/                   FR-002, FR-008 to FR-013
    harness.rs                tri-state harness (was harness); V1 input
    campaign.rs               enum and i64 campaigns (was strategy); no V1 input
    bound/                    was bound_strategy; V1 input
  evidence/                   FR-004
    vacuity.rs                LLVM coverage parse and clause classification
    bound_coverage.rs         V1 input until rebased
  kani/                       FR-015, FR-017, FR-025, FR-028 to FR-030
    abi.rs                    binding roles, primitive types, integer bounds, KaniSolver, options
    census.rs                 the proof-dependency census types (the FR-015 census input)
    identity.rs               the harness and identity record types, ObligationKind, ObligationBinding
    identity/constrained.rs   sealed constrained harness and complete method identity
    generate/                 the one generator
      spec.rs                 HarnessSpec and its one constructor (step 4b; shape decided in "The
                              HarnessSpec and render contract"; not created by 2f)
      render.rs               the one renderer: the only code that emits Kani attributes and macros
                              (step 4b; not created by 2f)
      negotiate.rs            negotiate_kani_obligations, the one public generation entry, with the
                              negotiation passes over a request's items (classify, name settlement,
                              assumption resolution) and the clause renderer's dispatch
      outcome.rs              the request and result vocabulary the entry and every family speak
                              (ObligationItem, UnsupportedObligation, ObligationRecord, ...); a leaf
                              inside generate/: it imports no family
      constrained.rs          complete model/census lowering through HarnessSpec
      outcome/constrained.rs  method request and typed refusal vocabulary
      render/constrained.rs   constrained template under the shared renderer
      scalar.rs  frame.rs       scalar and frame render through HarnessSpec and render.rs. The
                              separate IR-1084 frame port is step 4i. The former V1 precondition.rs and
                              contract.rs were deleted by 4f; V2 clauses live in clause/v2.rs
      collection.rs           the symbolic collection family: lowers an admitted model-field
                              collection claim to its typed domain and a HarnessSpec. Step 4h
                              moved its proof template to render.rs. It imports `outcome`,
                              `record`, `spec` and `render` from generate/
      clause.rs               the former V1 lowering was deleted by step 4f; this path now
                              declares the separate V2 lowering in clause/v2.rs
      record.rs               the validated harness path and the persisted per-harness record every
                              family's render step builds last; holds today's items only, and later
                              steps may move them
      v1_bundle.rs            HISTORICAL: `generate_kani_bundle` and what only it used; deleted
                              whole by step 4f
      census_validation.rs    INTERIM: `validate_dependencies` and the diagnostic type it returns;
                              the corpus calls them until 4g or a V2 census replacement.
                              `deterministic_json` was removed by PR #356
      lower/                  the Kani family lowerings CG took over from IR, and the profile admission
                              (at 2f: bounded_kani_profile.rs, bounded_collections.rs,
                              definedness_arithmetic.rs, finite_reference_graphs.rs, old names kept;
                              definedness_arithmetic.rs retired by FR-015-AC-109)
      corpus/                 corpus family (at 2f: bounded_kani_corpus.rs, old name kept, unsplit);
                              renders through render.rs from step 4g
    output/                   the one reader of Kani output
      diagnostics.rs          the bounded NoVerdict record: failure phase from the console markers and
                              the redacted stream tails (FR-017-AC-32 to AC-36)
      report.rs               typed report parse (--export-json)
      playback.rs             the concrete-playback block: the console-text extraction
                              (`select_counterexample`) and the block scan moved at step 2f;
                              typed entries and `PlaybackRefusal` from step 5
    classify.rs               KaniRunOutcome, KaniInconclusiveReason, vacuity rule
    run/                      launch, capture, timeout, execute_kani_obligation (at 2f: tool.rs,
                              harness.rs, launch.rs, report_file.rs, execute.rs)
    test_support.rs           `#[cfg(test)]` only: the test helpers that tests of more than one
                              kani/ file share (step 2f)
    terminal.rs               the terminal-value maps (FR-029, FR-030) and the public C-09 entry the
                              driver calls, with the replay-outcome input type it defines
                              (step 5; not created by 2f)
  replay/                     FR-016, FR-024
    witness.rs                types extracted playback entries against persisted bindings
    function.rs               was spine_replay
    frame.rs                  was frame_replay
    state_clause.rs           StateClauseReplay: the postcondition state-clause replay (FR-024-AC-11 to AC-19, IR-460)
  routed/                     FR-019, FR-022, FR-026
    capability.rs             was capability
    generate.rs               was routed_generation
    adapter.rs                RESERVED, not created by any step of Migration order: the adapter trait
                              and its one Kani implementation (the adapter contract of ADR-002; no
                              code of that shape exists today)
  publication/                FR-005
    publish.rs                write_bundle_atomic, published identity
```

`kani/terminal.rs` is created by step 5 (the terminal map); the layout reserves its place and step
2f does not create it, nor `generate/spec.rs` or `generate/render.rs` (step 4b). `routed/adapter.rs`
is reserved the same way but no step creates it: nothing in this crate is the adapter trait today,
so step 2g does not create it and the layout test (L-1) does not require it. Directory names equal the registry's subsystem names, which makes ADR-0056
rule 3 (one module maps to exactly one subsystem) true by construction.

The constrained method runner lives in `kani/run/constrained.rs`; its owner and
terminal conversion lives above it in `kani/terminal/constrained.rs`. Neither
runner nor shared identity imports a family generator or terminal mapper.

### Module-to-subsystem map

Every module at this base, with its target. "Retire" means deleted by the step named under
Migration order, not moved.

| Module today | Subsystem | Target | Fate |
| --- | --- | --- | --- |
| Shared unit-test scratch allocator (`discover_scratch`) | core | `core/test_support.rs` | `#[cfg(test)]` only; one target/dead-PID allocator shared across subsystems |
| `lib` | core | `lib.rs` | stays; re-exports by explicit list, no logic. The one `pub mod bound_strategy` path leaves (step 2e); callers use the re-exported names |
| `oracle` (shared parts: `Artifact`, diagnostics, `RUNTIME_REVISION`) | core | `core/artifact.rs`, `core/diagnostic.rs`, `core/profile.rs` | split; `RUNTIME_REVISION` deleted |
| `oracle` (naming helpers: `bounded_readable_component`, `readable_name_component`, `upper_camel`, `unique_names`, `unique_pair`, `oracle_symbol`, `reference_identifier`, `observation_name`, and the private `rust_component`; with their tests) | core | `core/naming.rs` | split (step 2d-0). `observation_name` becomes `pub(crate)`, because `reference_key` (V1 identity key, with `dependency_key`) stays in `oracle/boolean_v1.rs` and calls it; those two are expression bookkeeping, not naming. `dependency_parameters` and `typed_dependency_parameters` are not naming either: they run the V1 expression analysis and stay in `oracle/boolean_v1.rs` at step 2d. Because the V2 `kani_obligations` and `kani` import `typed_dependency_parameters` (and `generate_boolean_oracle`), that dependency predates this AD and step 6 must move or replace it before it deletes `boolean_v1.rs` |
| `oracle` (`MAX_GENERATED_SOURCE_BYTES`) | core | `core/artifact.rs` | split (step 2d-0): the one cap on a generated source, kept beside the bundle's size limits. Every user (the oracle, strategy, harness and Kani generators) sits above `core`, so rule 4 holds |
| `oracle` (`SourceProbe`, `SourceRegion`) | core | `core/source_map.rs` | split |
| `oracle` (V1: `generate_boolean_oracle`, `analyze_node`, `render_node`) | oracle | `oracle/boolean_v1.rs` | moved, then retired with V1 |
| `publication` (`ArtifactBundle`, limits, `PublicationDiagnostic`, `PublicationErrorCode`, `PublicationDestinationState`) | core | `core/artifact.rs` | split (step 2a); the destination state is a field of the diagnostic, so it moves with it |
| `publication` (writer, published identity) | publication | `publication/publish.rs` | split |
| `generation` | oracle | `oracle/claim.rs` | moved |
| `exact_scalar` | oracle | `oracle/scalar/{mod,derive,lower,render}.rs`; shared walkers to `core/ir/` | moved whole to `oracle/scalar/mod.rs` at step 2d; split with typed node access at step 3 |
| `composite_equality` | oracle | `oracle/equality/` | moved |
| `exact_function` | oracle | `oracle/function/` | moved |
| `bound` | oracle | `oracle/bound_v1.rs` | moved; V1 input, so `evidence` and `strategy` import it downward |
| `harness` | strategy | `strategy/harness.rs` | moved; V1 input |
| `strategy` | strategy | `strategy/campaign.rs` | moved; no V1 input |
| `bound_strategy/*` (5 files) | strategy | `strategy/bound/` | moved; V1 input |
| `vacuity` | evidence | `evidence/vacuity.rs` | moved |
| `bound_coverage` | evidence | `evidence/bound_coverage.rs` | moved; V1 input |
| `kani` (`KaniBindingRole`, `KaniPrimitiveType`, `KaniIntegerBounds`, `KaniSolver`, `adapter_options`, `i64_literal`, `readable_component`) | kani | `kani/abi.rs` | split (step 2f). `KaniSubjectBinding` is not an `abi` item: only the V1 bundle uses it, so it goes with the bundle below |
| `kani` (`ProofDependencyEdge`, `Kind`, `State`, `Request`, `ProofReadiness`, `ProofExecutionState`, `normalize_dependencies`, `dependency_readiness`) | kani | `kani/census.rs` | split (step 2b); IR-1044 adds the V2 generation-time execution state, and the FR-015 census input and corpus use the shared types |
| `kani` (`generate_kani_bundle`, `KaniArtifactBundle`, `ProofDependencyGraph`, `KaniRequest`, `KaniSubjectBinding`, bundle validation and rendering, except `validate_dependencies` and what it returns) | kani | `kani/generate/v1_bundle.rs` until step 4f; then none | Retired at step 4f. Step 2f moved them to the interim file `v1_bundle.rs`, which 4f deleted whole. `tests/it/kani_generation.rs` drove the V1 bundle and its V1-only calls retired with it; FSL's former consumer is tracked by its owner. |
| `kani` (`validate_dependencies`, `KaniDiagnostic`, `KaniErrorCode`, the identity and path helpers it uses) | kani | `kani/generate/census_validation.rs` | interim home (step 2f); stays until the corpus stops calling it (step 4g) or the V2 census input replaces it |
| `kani` (`deterministic_json`, `artifact`) | core | `core/canonical.rs` | Historical step-2f allocation. PR #356 removed `deterministic_json` and the `artifact` wrapper; neither has a current definition. |
| `kani_obligations` (harness and identity records, `ObligationKind`, `ObligationBinding`) | kani | `kani/identity.rs` | split (step 2b) |
| `kani_obligations` (the rest) | kani | `kani/generate/{negotiate,outcome,record,clause,scalar,precondition,contract}.rs` | split (step 2f), item by item as the step 2f item map says; it adds `outcome.rs`, `record.rs` and `clause.rs` to the four files this row first named, because the items the families share need a home below all of them |
| `state_frame` | kani | `kani/generate/frame.rs`; `StateFrameHarness`, `StateFrameProperty` to `kani/identity.rs` | moved whole at step 2f, unsplit; one entry with `negotiate` at step 4d |
| `bounded_kani_corpus` | kani | `kani/generate/corpus/bounded_kani_corpus.rs` | moved whole at step 2f, old file name kept, no split; its package lowerer retires at step 4g only after the admitted V2 arithmetic, symbolic collection and symbolic graph cases meet FR-015-AC-95 to FR-015-AC-102, including the typed graph population prerequisite and shared renderer. QSL-353 supplies emission-to-admission coverage, not that replacement. |
| `bounded_kani_profile`, `bounded_collections`, `definedness_arithmetic`, `finite_reference_graphs` | kani | At step 2f: `kani/generate/lower/{bounded_kani_profile,bounded_collections,definedness_arithmetic,finite_reference_graphs}.rs`; now the same directory without `definedness_arithmetic.rs` | Historical move: CG took ownership of three semantic-family lowerings and their request/result types; IR export removal follows the CG consumer move (IR-347). FR-015-AC-109 later retired the arithmetic lowerer and corpus arm. The collection and graph lowerers remain until FR-015-AC-110 and FR-015-AC-111. The corpus retains IR-owned profile, dispatch, validated finite input and typed outcome interfaces. |
| `kani_execution` | kani | `kani/run/{tool,harness,launch,report_file,execute}.rs`, `kani/classify.rs` | split (step 2f): classification to `classify.rs`, everything that launches or reads a file to `run/` |
| `kani_transcript` | kani | `kani/output/report.rs`, `kani/output/playback.rs` | split (step 2f): `counterexample_playback` and its four `PLAYBACK_*` constants to `playback.rs`, the typed report parse to `report.rs`. PR 210 (merged) put the report parse here |
| `kani_witness_join` | replay | `kani/output/playback.rs` (the block scan and `DecodeFailure`, step 2f); `replay/witness.rs` (the decode, step 2g) | split across two steps; the item map says which item goes where |
| `spine_replay` | replay | `replay/function.rs` | moved; `backend_manifest` deleted (IR-465) |
| `frame_replay` | replay | `replay/frame.rs` | moved |
| (new, IR-460) | replay | `replay/state_clause.rs` | the state-clause replay; no earlier file |
| `capability` | routed | `routed/capability.rs` | moved |
| `routed_generation` | routed | `routed/generate.rs` | moved |

The registry rows change to match in the spec PR of step 7: Core owns `lib` and `core`, Oracle owns
`oracle`, and so on, one directory per row.

### Dependency direction

```text
publication --> core
routed      --> replay, kani, strategy, oracle, core
replay      --> kani, core
kani        --> oracle, core
strategy    --> oracle, core
evidence    --> oracle, core
oracle      --> core
core        --> (nothing in this crate)
lib         --> everything (re-exports only)
```

Every arrow has a basis in code or spec. `evidence --> oracle` is FR-004's `depends_on` FR-014 and
the `bound_coverage` edge. `strategy --> oracle` is `bound_strategy` and `harness` calling oracle
generation. `kani --> oracle` is the scalar family embedding the FR-014 oracle. `replay --> kani`
is the identity and binding types the witness decode and replay read. `routed --> ...` is the
`BackendKind` match calling each generator.

### External evaluation seam (IR-595)

The internal arrows above do not grant an external evaluator import. `oracle`
currently emits target-neutral function schedules under FR-021; a schedule is
not an evaluated result. `replay` obtains witness settlements through the
public `fsl_replay` facade, and `kani/terminal.rs` maps their typed results
under FR-029. The concrete function oracle uses the public FSL checked-closure application
facade and direct leaf crates under FR-021-AC-32. Neither
module imports FSL evaluator/checker internals as an alternate path. FSL
FR-060 T12-A continues to constrain the CG replay adapter to the facade.

The CG concrete oracle and any emitted oracle crate hosting a generated
`filament_eval::BodyFactory` depend directly on the authoritative `filament-eval`
leaf beside `fsl-replay`; they also depend on `filament-exact` for values and
the meter and `filament-semantic-value` for the object closure. FSL
does not re-export these leaf types. FSL FR-485's
`fsl_replay` consumer API is delivered on FSL main through merged PR #1483, with
`acquire_checked_closure` returning a `CheckedClosureCompilation` whose
`handle()` supports `lookup_callable` and `registry()`. The registry accepts
a checked `CallableSelection` and generated `BodyFactory` through `register`,
then starts a metered `CheckedApplicationSession` through `begin_call`; the
session's `step` or `run` delegates to the one leaf evaluator. FSL's reference
adapter and the leaf's authoritative root call site sit behind this facade.
The CG consumer compares the complete acquired unit and declaring-owner
package bytes, retaining the typed sidecar, before selecting or registering a
callable. Imported owner bytes come from the same acquisition through
`owner_package_bytes`; no package is recompiled for the comparison.
CG's `oracle` module uses this application facade for checked callables; CG's `replay` module keeps
using `fsl_replay::replay` for Kani witness settlement. Neither module imports
RT or FSL evaluator/checker internals for the new path, and neither copies an
evaluator. FR-021 records the concrete-oracle criteria. IR-853's target decision is Done. FR-044's evaluator corpus is a
separate case-record contract and does not itself deliver the consumer API.

The planned FR-018 admitted-context migration preserves this internal graph:
`oracle` accepts `Option<&fsl_replay::AdmittedContext>` from the external root,
not CG's peer
`replay::OriginalCompositeEqContext`. The existing source-retaining builder
in `replay` authenticates the original source/lock, calls root
`compile_admitted` under the admitted request limits, compares the complete
original checked package, and retains the genuine compilation/context pair.
A successful native request exposes its immutable context to the caller,
which always passes Some to generation. Standalone None permits genuine
context-free traversal and existing precise key-free refusals; Some with a
wrong package still fails before classification, including for primitives.
Every reached nominal identity requires genuine context and otherwise
returns MissingAdmittedContext, without fallback keys or Unsupported. This adds no `oracle --> replay` or FSL
implementation-layer edge and no second node inventory or identity issuer.

Generated equality's prepared environment privately holds the optional
facade context, FSV environment and complete enum index plus expected
package/item/descriptor binding. None is not source authentication. An empty
index is valid only after successfully resolving a zero-enum closure; it is
never a lookup/capability failure fallback. Nominal recipes require Some,
including through conversion targets and nested/recursive types. Every oracle
checks its private binding, supplied context when present and both comparison
types before same-index equality/evaluation, refusing faults without charge. Exact
kernel types/meters/outcomes come from `filament-exact`; FSV owns declaration,
equality and enum APIs; Runtime imports name only its remaining functions.
`core/profile` remains the sole emitted-manifest authority. Equality's
manifest/scratch consumers add root `fsl-replay` when they name its context;
ordinary scalar Boolean/integer proof manifests/body acquire no such leg.
No emitted key constructor or backend decoder is permitted. The enum-only
facade does not supply record/tuple keys; that precise owner-capability gap
is separate unresolved migration work, preserving existing composite routes.
These changes are planned until native generated ABI and owner dependency
qualification passes; they are not evidence of TC025/TC027 proof success.

Rules, each checkable:

- A directory imports only the directories to its right. `strategy`, `evidence` and `kani` are peers
  and import none of each other. `kani` and `replay` import nothing from `routed`, and the adapter
  trait, when it exists, is defined in the reserved `routed/adapter.rs` with the Kani
  implementation beside it. The driver
  (`filament-driver`, outside this crate) pairs a Kani outcome with a replay result, as FSL's merged
  ADR-011 T-13 says; no module of this crate does.
- Imports use a module path (`use crate::core::artifact::Artifact`), never an item re-exported
  from the crate root. `lib.rs` is the only file that names a root re-export.
- Inside `kani/` the order is `abi`, `census`, `identity`, then `generate` and `output`, then
  `classify`, `run`, `terminal`. A file imports only earlier names in that order. `output` imports
  `identity` and `abi` and nothing from `generate`, `classify` or `run`. `run` imports `identity`,
  `output` and `classify` (and `abi`, for `KaniSolver`), not `generate`: the harness and identity
  record types it needs live in `kani/identity.rs` (step 2b), so a harness is run from its identity
  and its source text.
- Inside `kani/generate/` the order is `outcome`, `record`, `spec`, `render`, `census_validation`, then the families
  (`scalar` and `collection`, then the V2 `clause`, `frame`, `lower`,
  `corpus`), then `negotiate`, which imports `outcome`, `scalar`,
  `collection`, `clause` and `frame` (the `StateFrame` arm of step 4d
  calls the frame family's role function; none of `lower`, `corpus` or
  `census_validation`) and is imported by none. `collection` imports `outcome`, `record`, `spec` and `render` from
  this directory, besides `core`, `kani::abi` and `kani::identity`, and imports no other crate
  path, so never `negotiate`, `lower` or `corpus` either (the layout test lists exactly these
  seven prefixes for `collection.rs`); `scalar` and `collection` share a rank, so neither imports the other. `spec` imports `outcome` (for `MAX_OBLIGATION_UNWIND`), `core::identity` (for `HarnessPath`), `kani::abi` and `kani::identity` (for the typed collection predicate); `render` imports `spec`, `outcome`, `core::artifact` and `kani::abi`, and not `record`; a family that has been ported (scalar at 4b, collection at 4h) imports `spec` and `render`. A family file may import `outcome` and `record` and never `negotiate`: the passes that read the whole request
  (classification, name settlement, assumption resolution) are `negotiate`'s, and what lowers or
  renders one item is its family's. `corpus` imports `lower` and `census_validation`;
  `frame` imports `outcome`, `spec` and `render` after step 4i. `kani/test_support.rs` is
  `#[cfg(test)]`, imports `identity` and `abi` and no generator, and may be imported by any test
  module under `kani/`.
- A `#[cfg(test)]` module obeys the same direction as the file it sits in. A test that needs a
  generator as a fixture lives in `tests/it/`, not in the runner's file. The back-edge in the pair
  `kani_execution` and `kani_transcript` (the `kani_transcript` tests that import
  `classify_kani_run`, `KaniInconclusiveReason` and `KaniRunOutcome`) is not moved to `tests/it/`:
  it needs no generator, it is a classification test, and classification is a later file than the
  report parse, so those tests move to `kani/classify.rs`, which may import `output`. The tests
  that need only the report parse stay with `output/report.rs`. The step 2f item map decides each
  test by name.
- The classifier's former L-6 exception is closed by step 5: `classify_kani_run` takes
  `Option<CounterexamplePlayback>` beside the typed report. `kani/output/playback.rs` extracts
  that value from console text; `kani/classify.rs` does not read the text. The edge from
  `classify` to `output` remains in the allowed direction.
- `serde_json::Value` is named only in `core/ir`, `core/canonical` and the report parser. No other
  file reads a field of a body term.
- `BoundPackage` and `BoundClause` remain in the V1 oracle, strategy and evidence readers.
  Step 4f deleted the V1 Kani arm and routed form; neither type is named in `kani/`,
  `routed/` or `replay/`.

### The one Kani generator

FR-015 is the one generator (ADR-001 Q1, AD-001). In code that means one renderer, one spec type,
one identity record, one cover rule and one entry, not one function:

- `kani/generate/spec.rs` defines `HarnessSpec`: the proof attribute, the validated `HarnessPath`
  (defined in `core/identity.rs`), the symbolic inputs with their domains, the assumptions, the subject
  call, the assertions and the cover. Its fields, invariants and constructor are decided in "The
  HarnessSpec and render contract (step 4b)" below.
- **Cover rule (IR-464).** A non-empty cover list is not a non-vacuity check. The rule is where the
  covers go: `render.rs` emits every cover after all assumptions, after the subject call and after
  every assertion, as the last statement of the body, never before, so a cover is reachable only
  when the assumptions are satisfiable and no failing assertion shares its valuation, and the cover states
  the property's own reachability (for the scalar family, that the oracle's `Completed` branch is
  reached; for the precondition family, that the precondition holds). The constructor refuses a
  spec without exactly one cover (decision H-3), and the order is fixed by the renderer, not by the family. A frame harness's
  `kani::cover!(true, ...)` satisfies the rule once it follows the subject call and the frame
  assertions, as FR-015-AC-7 states. Test (L-4): a harness whose assumptions are unsatisfiable does not classify
  `Verified` under real Kani. The corpus has no symbolic input; FR-015-AC-55 gives its harness a cover after its assertion (IR-464), and FR-015-AC-58's inspection of emitted text guards every emitter, and stays beside this constructor once a family renders through it; see step 4g.
- `kani/generate/render.rs` is the only code that emits `#[kani::proof]`, `#[kani::proof_for_contract]`,
  `kani::requires`, `kani::ensures`, `kani::any`, `kani::assume` and `kani::cover!`. A layout test
  checks string literals in non-test source (not comments, so doc prose that names them passes).
- The scalar, V2 clause, collection and frame families return `HarnessSpec`s. A ported family
  formats no proof-module structure (attributes, macros, layout or cover placement). The
  statement shape supplies checked expression fragments (`ExprText`, decision H-2); the
  collection shape supplies its typed domain and predicate; the frame shape supplies its
  provenance header, validated state and subject paths, ordered fields and ranges, comparison
  operator, and assertion messages for renderer escaping. `render.rs` owns the proof-module structure for
  all three shapes. Collection was ported at step 4h and frame at step 4i.
  `generate_state_frame_obligations`
  becomes a frame arm of `ObligationItem`, so `negotiate_kani_obligations` is the one public
  generation entry; ADR-004 owns what the frame arm asserts.
- A historical migration proposal would have collapsed `ScalarObligationIdentity`,
  `KaniObligationIdentity` and `StateFrameIdentity` into one `kani/identity.rs` record with
  family-specific typed variants. Those records still exist in `kani/identity.rs`; current replay
  carries the FSL producer-issued structural `ObligationIdentity` unchanged and does not compute
  an obligation digest from a Kani record.

### The HarnessSpec and render contract (step 4b)

This subsection decides the shape SR-785 left open (its FND-005 held the `HarnessSpec` design for
this step) and states what step 4b changes. It decides only what the scalar family needs. Every
member another family needs (a `proof_for_contract` target, contract attributes, a frame's
`requires`/`ensures`, a collection's typed domain) is added by the step that ports that family, as
an edit to this subsection; 4b adds no variant, field or helper for a family it does not port.
Steps 4c to 4h are not specified here. Step 4i adds `FrameSpec` and
`FrameAssertion` as a typed `HarnessShape::Frame`: the state and subject paths, ordered state
fields, admitted ranges and role assertion are data; `render.rs` owns their Kani structure and
places the frame's one literal-true cover after the assertions. The frame constructor validates
paths, fields, ranges and the unwind bound. This is the frame exception to the scalar
constructor's literal-true-cover refusal, preserving FR-015-AC-7.

**Decision H-1. The shape of `HarnessSpec` (`kani/generate/spec.rs`).** A `HarnessSpec` is a typed
description of one harness, with no Kani spelling in it. This table records the shared fields
and the step 4b statement shape; collection and frame add their own typed shapes in steps 4h
and 4i:

| Field | Type and meaning |
| --- | --- |
| `label` | The text of the `// Obligation: <label>` header line. The scalar lowerer supplies ``exact-scalar `<operation identity>` ``. `render` writes the fixed header: the line `// SPDX-License-Identifier: MIT OR Apache-2.0`, the Obligation line, a blank line, then `oracle_source`, then one newline, then the module wrapper (the bytes `render_scalar` writes today, `scalar.rs` lines 463 to 470). |
| `path` | The validated `HarnessPath` (module and harness symbols), defined in `core/identity.rs` and built by `harness_path` in `record.rs`; neither moves. It is the only source of the `mod` and `fn` names and of the artifact path `src/generated/<module>.rs`. |
| `oracle_source` | The generated FR-014 oracle source, placed verbatim after the header and before the harness module. It is opaque to `render.rs`. |
| `proof` | `ProofKind`. Step 4b defines one variant, `Proof` (`#[kani::proof]`). Step 4c adds `ProofForContract` with its own spec change. |
| `body` | An ordered list of `Statement`: `Input`, `Assume`, `Let`, `Call` and `Assert`. See below. |
| `cover` | Exactly one `Cover`: a condition (`ExprText`) and a message. See H-3. |
| `unwind`, `solver` | The loop bound (`1..=MAX_OBLIGATION_UNWIND`) and the `KaniSolver`. They are not emitted into the source; they are the run options. |
| `options` | The proof option vector and the witness option vector (IR-1022, FR-015-AC-9): the proof vector is `adapter_options(path, unwind, solver, false)` without `-Z concrete-playback` and `--concrete-playback print`, and the witness vector is that proof vector with `-Z concrete-playback` inserted before `--harness` and `--concrete-playback print` appended (byte-equal to the single vector `adapter_options` emitted before IR-1022). Both are computed once by the constructor from `path`, `unwind` and `solver`. The family's identity record reads `unwind`, `solver` and both vectors from the spec, never from the request a second time, so the run options and the identity cannot disagree. |

`Statement` variants (all fields typed, none is a line of Rust):

- `Input { name, ty, domain, then }`: a symbolic input. `ty` is a `KaniPrimitiveType` from
  `kani/abi.rs` (4b uses `I64`). `domain` is an inclusive `[minimum, maximum]` pair of the same
  type. Render emits `let <name>: <ty> = kani::any();` and `kani::assume(<name> >= <minimum> &&
  <name> <= <maximum>);`. `then` is the ordered list of `Let`s that must follow this input
  immediately (the scalar harness copies the input to `<name>_native` and shadows it with its
  `rt::Integer`); it keeps today's per-operand grouping, which byte identity needs.
- `Assume { condition }`: an extra `kani::assume(<condition>)` after the inputs. The scalar family
  uses none. It is in 4b's shape for one reason: the L-4 control (FR-015-AC-117) is a hand-built
  spec with an unsatisfiable `Assume`, since no scalar claim can carry an unsatisfiable input
  domain (the constructor and the lowerer both refuse one). At 4b only that test constructs it, so the variant carries
  `#[cfg_attr(not(test), allow(dead_code))]`, scoped to it, so that `make lint` (clippy
  `--all-targets -D warnings`) stays green; the attribute is removed when 4c's lowerer builds an
  `Assume`. 4c may extend its use; it adds no field here.
- `Let { name, ty, mutable, init }`: a binding. `ty` is an optional annotation of a spec-local `LetType`
  whose only variant at 4b is `I128` (nothing else is constructed, so no unused variant exists
  for `make lint` to reject), because the scalar harness writes `let exact: i128 = ...`. It is not
  `KaniPrimitiveType`, which is public API with `Boolean` and `I64` only and which 4b does not
  widen.
  `init` is an `ExprText` or `Init::UnlimitedMeter` (the all-`u64::MAX` `rt::Meter` of the
  generated oracle runtime, whose multi-line spelling `render.rs` owns because every family that
  calls a generated oracle shares it).
- `Call { result, callee, args }`: the one subject call. `args` are `Borrow(name)` or
  `BorrowMut(name)`.
- `Assert { condition, message }`: `assert!(<condition>, "<message>");`.

**Decision H-2. A statement-shape `ExprText` is an expression only.**
For that shape, `ExprText` is one Rust expression as text, for the native `i128` expression, the
outcome `match` and the `matches!` of the cover: the family's own meaning, not harness structure.
It is a validated newtype whose constructor refuses text that:

- does not parse as a `syn::Expr`;
- spells `kani::` or `#[`;
- contains a block, `unsafe`, `async`, closure, loop (`loop`, `while`, `for`) or `let` expression
  anywhere in its tree (a `match` is allowed: the scalar outcome check is one); or
- contains a macro invocation other than `matches!`, or a `matches!` that has a guard
  (`if ...`). The arguments of `matches!` are parsed as an expression and a pattern, and the
  checks above apply to the expression, so a macro, block or closure nested in it is refused too.

So an `ExprText` cannot hold a statement, an assertion, a panic or a cover, and R-1 item 2's
promise that nothing a lowerer supplies changes where the cover goes is enforced rather than
hoped for. Adding a macro to the allowlist is a spec change here. An `ExprText` may span lines;
`render.rs` preserves its text and indentation verbatim, including lines after the first. A typed
expression tree was considered and rejected for 4b: it would be a second Rust AST inside the crate
for four arithmetic expressions, and `syn` is already the validity check on the rendered whole.
The cost is that an `ExprText` is checked for parse, form and the absence of Kani spellings, not
for meaning; the real-Kani lane remains the meaning check.

For the statement shape, a `message` (of an `Assert` or the `Cover`) is a string with no `"`,
`\`, `{`, `}` or line break; its constructor refuses one that has any, as a typed error, rather
than escaping it, because the scalar assertion message interpolates the operation identity and
an escape rule would change bytes. `label` follows the same rule except that it may hold
backticks and may not hold a line break. The frame constructor applies this rule to its fixed
cover message; the frame assertion messages may contain braces and are escaped as Rust string
literals by `render.rs`.

**Decision H-3. Invariants enforced by the `HarnessSpec` constructors.** A refusal is a typed
`HarnessSpecError`; none is a panic. Items 1 and 5 apply to every shape. Items 2-4 and the
statement-specific part of item 6 apply to `HarnessShape::Statements`.

1. Exactly one cover. The AD's earlier wording was "at least one"; FR-015-AC-7 says every
   generated harness has exactly one non-vacuity cover, and L-4 follows it. The statement
   constructor refuses zero or two covers; the collection and frame constructors create one
   cover each. No family can add a second cover through its source data.
2. Exactly one `Call`, and every `Input` and `Assume` precedes it. Every `Assert` follows it.
3. A binding name is bound once, except that a `then` `Let` may rebind its own input's name (the
   `rt::Integer` shadow). Every name, `result` and `callee` is a valid Rust identifier.
4. Every `Input` domain has `minimum <= maximum` and lies within the type of `ty`. An inverted or
   out-of-type domain is a typed refusal, not a harness whose assumption is unsatisfiable.
5. `unwind` is in `1..=MAX_OBLIGATION_UNWIND`.
6. For the statement shape, every `ExprText` satisfies H-2, every message satisfies its message
   rule, and the cover condition is not literal `true`. That last rule makes the scalar cover
   express the property's own reachability. The collection shape derives its cover from the
   typed cardinality endpoints. The frame shape stores one literal-true cover under
   FR-015-AC-7, after its subject call and assertions; its fixed cover message is validated,
   while assertion messages are escaped by the renderer as described above.

Placement is not an invariant of the spec because the spec does not choose it: the cover is held
outside the statement `body` and outside the collection and frame assertion data, so no family
can put it elsewhere.

**Decision H-4. Ownership and visibility.** Each family lowerer constructs its `HarnessSpec`
(`scalar.rs` at 4b); nothing else constructs one, and `negotiate.rs` does not. `HarnessSpec`,
`Statement`, `ExprText` and `HarnessSpecError` are `pub(super)` to `kani/generate/` and are not
re-exported: they are not public API, and the public surface of the crate, its
`KaniScalarObligationHarness`, `ScalarObligationIdentity`, `ObligationRecord` and the
`negotiate_kani_obligations` signatures, does not change. A `HarnessSpecError` surfaced from a
lowerer is an internal invariant failing and maps to `UnsupportedObligation::InvalidGeneratedSyntax`
with the error text, as `harness_path`'s refusal does today (`record.rs`). The spec holds no
identity record: the family builds its own identity record (`ScalarObligationIdentity`) beside the
spec, from the same lowered claim, and `record.rs` joins identity and artifact as today.

**Decision R-1. `render.rs` contract (`kani/generate/render.rs`).** One function,
`render(&HarnessSpec) -> Result<Artifact, UnsupportedObligation>`:

1. It is the spelling site for every harness it renders: the proof attribute, `kani::any`,
   `kani::assume`, `kani::cover!`, `#[cfg(kani)]`, the `mod` wrapper, `use super::*;` and the
   generated-runtime ABI text the spec cannot say in a typed field (`Init::UnlimitedMeter`).
   At 4b that covered the ported scalar family only. Steps 4f and 4h subsequently removed the
   V1 bundle and moved collection rendering here. The corpus still spells its own template, so L-3 (render.rs is the only site for all seven spellings) remains open until 4g retires the corpus. Step 4i moved frame rendering here. After the
   port `scalar.rs` spells none of them.
2. It places the cover. For the statement shape it emits the header, oracle source, module
   wrapper, attribute and ordered `body`, then the cover as the function's last statement. For
   the frame shape it emits the header, module wrapper, symbolic state and range assumptions,
   subject call and role assertions, then the cover; the collection shape has the same
   cover-last rule after its claim assertion. Nothing a lowerer provides can move the cover
   before an assumption, call or assertion (IR-464, FR-015-AC-7).
3. It has explicit emitters for the statement, collection and frame shapes. The statement
   emitter handles each `Statement`, `ProofKind` and `Init` variant. The frame emitter owns the
   frame-only proof template; `FrameSpec` supplies its validated paths, fields, ranges,
   comparison operator, provenance header and assertion messages as data. The collection
   emitter likewise owns the collection proof template. Thus one file owns every ported
   family's Kani spellings and cover placement. FR-015-AC-113 verifies that statement specs
   with non-scalar labels, expressions and messages render their supplied data in the fixed
   statement structure.
4. Design rationale: it is a pure function of the spec, with no map or set iteration, no clock,
   no environment and no address-dependent formatting, so equal specs render equal bytes.
   The scalar harness wrapper and body preserve the pre-port template's actual whitespace: eight
   spaces before each `Input` declaration and no renderer-added indentation on other lines. Rust
   string continuations in that template strip its source indentation.
5. It validates what it renders as today's `render_scalar` does, in the same order and with the
   same refusals: first `ResourceLimitExceeded` when the source exceeds `MAX_GENERATED_SOURCE_BYTES`
   (core/artifact), then `InvalidGeneratedSyntax` when `syn::parse_file` rejects the source. Those
   two checks leave `scalar.rs`; the still-live corpus template keeps its own checks until 4g.
6. It returns the `Artifact` at `src/generated/<module>.rs`; it builds no identity and no record.
   It imports `spec`, `outcome` (for `UnsupportedObligation`), `core::artifact` and `kani::abi`,
   and not `record`.

**Decision P-1. The scalar port.** `scalar.rs` keeps `lower_scalar_claim`, `ScalarOperation`,
`derive_domain`, `unsatisfiable` and `scalar_stem` unchanged. `render_scalar` becomes
`scalar_harness` (same arguments and result), and it does four things in order: build the
`HarnessSpec` from the lowered claim (`path`, one `Input` group per operand, the unlimited-meter
`Let`, the oracle `Call`, the `exact`, `admitted` and `sound` `Let`s, the one `Assert` on `sound`,
and the `completed` binding with its cover condition), call `render`, build the
`ScalarObligationIdentity` from the same lowered claim and the spec's `unwind`, `solver` and
`options`, and call `record`. The helpers `native_expression` and `operand_names` stay as the
source of the `ExprText`s. The rename's whole surface is: the import and call in `negotiate.rs`
(`:85`, `:135`) and its module doc (`:23`), the doc mentions in `src/oracle/scalar/mod.rs`
(`:637`, `:3158`), `tests/exact_scalar_support/agreement_cases.rs` (`:98`, `:102`) and
`scalar.rs`'s own intra-doc links. The code PR may keep the old name instead; nothing in this
contract needs the rename.

**Decision P-2. The port is byte-identical.** For every claim `render_scalar` accepts today, the
rendered `Artifact` (path and source bytes), the `ScalarObligationIdentity`, the `options`, the
`ObligationRecord` and every digest derived from them equal what the pre-port renderer computes.
The port introduces no explicitly-specified difference. Rationale: byte identity makes the
evidence a comparison, needs no new real-Kani run to establish that the old verdicts still hold,
and keeps the identity digest of AD-003 stable for callers. A difference of any kind, including
whitespace, is a spec change to this subsection before it is a code change, and if one is
accepted the real-Kani lane of P-3 item 2 becomes mandatory for it.

**Decision P-3. Evidence for the port (TC-025 steps 42 to 47).**

1. A differential test. The code PR keeps the body of today's `render_scalar` as a `#[cfg(test)]`
   reference function, test-only, and compares the ported path against it, byte for byte, over a
   fixed claim set: each of the four operations (`add`, `subtract`, `multiply`, `negate`), a claim
   with a literal operand, a claim with an inferred operand, a claim with each operand at an `i64`
   extreme, and claims at two unwind values (including `MAX_OBLIGATION_UNWIND`) and two ceilings
   values. The compared values are the artifact path and bytes, the identity, `options` and the
   record. There is no bless or regenerate mode: the reference is code, not a stored file. The
   reference copy is deleted when step 4g retires the scalar render path or sooner if the reviewer
   agrees that the L-4 and AC-58 evidence has replaced it.
2. The `kani` lane scalar tests of `tests/it/kani_obligations.rs` run once under the installed
   backend after the port, as the smoke that the rendered source still verifies: the existing
   scalar mutation control (`tests/it/kani_obligations.rs:2950`, FR-015-AC-37: the oracle's `Add`
   swapped for `Subtract`) classifies `Falsified`, and the unmutated harness classifies `Verified`
   with its cover satisfied. This lane is a smoke, not the proof of equivalence: item 1 is.
   FSL's `left + right + 1` control (QSL-342 QI #10, L-5) is a filament-integration test and not
   part of this PR's evidence.
3. The L-4 control: a new hand-built `HarnessSpec` with an unsatisfiable `Assume`, rendered by
   `render` into a generated crate and run under the installed backend, does not classify
   `Verified` (it classifies `CoverUnsatisfied`). No scalar claim can carry this, so it is
   built from the spec, which is why `Assume` is in the 4b shape.
4. The FR-015-AC-58 inspection still drives every emitting entry point; the ported scalar
   harness is emitted by `render`, so that inspection now reaches `render.rs` for scalar. The
   guard's list of driven files loses `scalar.rs` and gains `render.rs`.
5. Constructor and renderer tests over hand-built `HarnessSpec`s that no family produces (see
   TC-025 steps 42 and 43).

**Not decided here, left to the steps that need it.** The `ProofForContract` variant and contract
attributes (4c); the frame harness's `true` cover and its roles (4d); the collection family's typed
domain (4h); the corpus template (4g); anything about `negotiate_kani_obligations` beyond the
renamed call. Whether `record.rs` is absorbed into the spec is not decided: `record.rs` is
unchanged by 4b.

**The contract families need a V2 input.** At this AD's original baseline, the precondition,
postcondition and invariant families existed only over V1 (see Current state). IR-489 has since
authored the V2 input spec, and IR-948 has delivered precondition and postcondition slices. V2 invariant rendering still
refuses and remains open under IR-266; FSL-authored clause and mutation controls remain under IR-917. The immediate step 4f retirement does not
claim those controls passed. Step 4c's design intent: a clause claim names a precondition, postcondition or
invariant clause node of an admitted `CheckedPackageV2`, and the contract lowering reads that node
and embeds the FR-014 oracle of its Boolean connectives, bounded-integer comparisons and the
integer arithmetic expressions in the clause body (the control's shape is a population-rule
postcondition, `amount < 1000` implies `amount + 1 <= 1000`, so arithmetic in a clause is in
scope, or the control cannot move onto this arm), as the scalar family embeds the oracle of its
claim and as `state_frame` already reads postcondition clause nodes from V2. The exact input type is the spec change's to define. That change is an
FR-015 amendment in this repository's spec lane. IR-364 does not carry it: IR-364 covers the V2
strategy chain (FR-008 to FR-013; the FR-002 and FR-004 V2 criteria are IR-815), not FR-015.

What happens to the other generators:

| Generator | Fate |
| --- | --- |
| `generate_kani_bundle` | Deleted in the immediate step 4f retirement PR, without waiting for 4c, 4d, 4e or a FSL exemplar move. Its public entry leaves `interface-001`. FR-003's optional stubbing was dropped by the IR-311 ruling. |
| `kani_obligations` scalar, precondition, contract renderers | The scalar renderer becomes a family lowerer. Step 4f removes V1-only precondition and contract rendering; V2 precondition and postcondition slices already delivered under IR-948 survive, while invariant rendering remains open under IR-266 and FSL-authored clause mutation work continues under IR-917. |
| `state_frame` renderers | Become the frame lowerer. |
| `bounded_kani_corpus` renderer | Keeps its own template until step 4g (an interim exception to L-3; its cover is FR-015-AC-55, IR-464). QSL-353 supplies emission-to-admission evidence but does not itself supply a symbolic corpus. Step 4g retires the hand-built lowerer by family as the V2 arithmetic, collection and graph cases and the typed model-derived symbolic domains of FR-015-AC-96 to AC-102 are backed; FR-015-AC-109 has retired arithmetic, while collection and graph remain under FR-015-AC-110 and FR-015-AC-111. Admitted cases render through `HarnessSpec` and `render.rs`. Until the final slice, the hand-built path returns a generated-case `BoundedCorpusExpectation` under FR-015-AC-91, never a run verdict. After step 4g, corpus generation returns no `KaniOutcome`: a verdict comes only from a run (FR-015-AC-95). |

**Requirement (regression test the one generator must keep passing).** FSL's real-Kani arithmetic
control, recorded as QSL-342 QI #10, passes at every step of the migration, on the path that
serves it at that step. A lowered `+` mutated to return `left + right + 1` must classify
`Falsified`, and `decode_falsification` must name `amount_current = 999`. The unmutated control
must prove with every cover satisfied. The control already exists in filament-integration, the
repository above both CG and FSL (`tests/fsl_kani_exemplar.rs`, 4 of 4 exemplar tests; relayed,
not checked here). That test is the regression requirement: it runs in a repository above both, so
it needs no CG-side copy and no copied fixture. Before step 4f it passed through `generate_kani_bundle`, a V1 path. Step 4f retired that path. The FSL-owned
exemplar move and a passing V2 control remain open follow-up work, not prerequisites for deleting
deprecated V1 code. Until they land, this regression requirement is unmet, not waived or narrowed.
A CG-side control is described only if the `fsl-replay` facade offers a way to
build the package: CG may depend on the `fsl-replay` facade and `fsl-package` only (`Cargo.toml`, FSL arch-lint T12-A,
FSL FR-059 FB-05), and `fsl-package` holds data types such as `ObligationIdentity`, not a lowering entry; the
V1 control's package is built by `filament_spec_language::lowering::lower_for(.., IntegerIrV1)` in
FSL's root crate (as the SR-662 review found; not checked here), which CG cannot call. If the
facade offers no way, a CG-side control is a need routed to FSL, not a fixture. This AD did not
run the control.

### The Kani run, report and witness (questions c and d)

Where the report file lives. The runner already owns the run's directory: it sets
`CARGO_TARGET_DIR` from `KaniExecutionRequest::target_directory` and runs in
`crate_directory`. The report is run evidence, not a generated artifact, so it is never part of an
`ArtifactBundle` and is never published. Decision: `kani/run` passes
`--export-json <target-dir>/filament-kani-report-<pid>-<seq>.json` (a name unique to the launch, as
PR 210 implements and FR-017 states), removes only that file before launch and after reading it
(a report left by another run must never read as this run's verdict, and runs sharing a target
directory never touch each other's file), reads it once after
the process exits, and hands the bytes to `kani/output/report.rs`. The evidence record carries the
parsed typed result, never the path. A report that is absent after a clean exit, unreadable, over
the size cap or of an unknown schema is a typed refusal and never `Inconclusive`, as PR 210
specifies. With harness batching the file stays one per Kani process in that process's
`target_directory`; the parser returns one typed result per harness keyed by `HarnessPath`, and
the runner refuses a batch whose report lacks or duplicates a requested harness. PR 210's
"exactly one harness result" check becomes "exactly one result per requested harness".

Where the runner, report parser and witness decode sit. One module reads Kani's output.

| Concern | Home | Reads |
| --- | --- | --- |
| Launch, capture cap, timeout, process-group kill, harness-in-crate check | `kani/run/` | process only |
| Report parse | `kani/output/report.rs` | the JSON file, typed |
| Playback extraction | `kani/output/playback.rs` | the printed block, as a payload; Kani's report carries no concrete playback |
| Run classification and vacuity | `kani/classify.rs` | the typed report and `Option<CounterexamplePlayback>` extracted by `kani/output/playback.rs`; step 5 removed the console-text input |
| Witness decode | `replay/witness.rs` | `decode_falsification` and the V2 clause entry take typed playback entries from `kani/output/playback.rs`; state-clause, function and frame replay entries take typed `Playback` |
| FR-029 map: `KaniRunOutcome` to a terminal value | `kani/terminal.rs` | typed run outcome only |
| C-09 map: IR's `KaniOutcome` with the replay outcome to `TerminalValue` | `kani/terminal.rs`, a public entry | typed outcome and the replay-outcome type it defines; total over the pair (step 5) |
| Pairing the two inputs | the driver, outside this crate | runs the replay and calls the C-09 entry with both |
| Building the replay request; converting CG errors and FSL's result into the replay outcome | `replay/` | builds the request the driver passes to `fsl_replay::replay`, and converts results into `kani/terminal.rs`'s input type |

Who calls `fsl_replay::replay`. FSL's merged ADR-011 E9 and T-13 say the driver calls it with the
request CG's adapter builds. Today CG's `replay/` modules (`spine_replay`, `frame_replay`) build the
request and also call `replay` themselves (AD-001's Replay view). That is a deviation from T-13,
recorded here: the layout keeps `replay/` calling `replay` until the driver takes the call, at which
point `replay/` only builds the request and converts results. This AD does not schedule that move.

The former `kani_witness_join` text scan now lives in `kani/output/playback.rs`.
Step 2f moved the scan there, step 2g moved witness decoding to `replay/witness.rs`, and step 5
made the output reader return typed entries and a typed refusal. `replay/witness.rs` checks those
entries against persisted argument bindings and builds `fsl_replay::WitnessValue`. Replay imports
`kani`; `kani` never imports `replay`. There is one report-parser implementation and one
playback-parser implementation, even while several callers invoke them.
The step 5 end state requires one report parse per Kani process and one bounded
`parse_assertion_playback` call per replay at the caller-owned output boundary. The classifier's
counterexample selection is separate. The state-clause L-6 slice added
`kani/classify.rs::parse_state_clause_falsification` as the production entry that
checks for `KaniRunOutcome::Falsified` before parsing. It returns a typed
`StateClausePlaybackError::NotFalsified` for other outcomes; the old
`StateClauseReplayError::NotFalsified` becomes unreachable and is retired with this
signature change. For a falsification,
the helper computes the smaller caller and run byte and value limits in each
dimension, then passes the complete counterexample text and those bounds to
`kani/output/playback.rs::parse_assertion_playback` exactly once. The parser refuses
multiple assertion blocks and records `source_len` for the complete text; neither
`select_counterexample` nor a shortened block substitutes for it. Its parsed
`Playback` then reaches `StateClauseReplayInputs::decode_falsification`, which
checks the playback's module and harness path against `StateFrameIdentity` through
the shared decoder and recomputes the caller/run minimum for its own post-parse
checks; it does not inspect the run outcome or parse transcript text. The one
`WitnessDecodeLimits` type moves to `kani/output/playback.rs`, retaining its crate-root
re-export, so `classify` can import it without `kani` importing `replay`. The output
reader still imports neither `classify` nor `replay`, preserving the dependency order.
TC-026 covers the helper's pre-parse byte/value refusals and the decoder's
post-parse identity and limit checks. The existing non-falsified-run test moves
to the helper's pre-parse boundary. Function replay now accepts parsed `Playback` at every public
and helper entry and independently rechecks its byte and value limits before native execution.
The free function path uses the package's proving-run limits; the corpus method uses its required
caller-supplied limits. Existing function replay test callers parse the complete retained text once
under finite byte and value limits before passing `Playback` to the typed entry, retaining
`source_len` for replay's independent byte check. The CG function replay boundary is complete.
IR-1106 owns the later production intake in filament-driver, which currently stops at generation;
that external integration is not evidence of a CG production caller today. The frame replay
boundary also takes typed `Playback`, parsed once by its caller from the complete
retained output under the component-wise minimum of requested and proving-run limits. Frame replay
rechecks both limits before decoding. The removal of IR's witness-accessor re-parse (IR-277) is on IR's
side: CG imports no IR witness type already (AD-001), so nothing in CG depends on those
accessors. Batching (IR-277) touches `run/` only, plus the keyed parse above.

### One input model

The IR-311 ruling is: `CheckedPackageV2` is the one input model, the V1 `BoundPackage` is retired
entirely, with no side-by-side path and no adapter. The later immediate-deletion ruling removes
the requirement to wait for a V2 replacement before deleting a deprecated path. This AD keeps no
V1 boundary as a design goal. IR deletes its own
`BoundPackage` after CG stops naming it (IR's layout AD, pending; relayed, not read here). The AD
records only the work order the ruling allows, because the code still has V1 readers:

- Kani side: step 4f deleted the deprecated V1 arm and bundle. The V2 contract-family
  input remains partly open, and any unsupported former V1 consumer is recorded as a gap
  against its own requirement instead of kept alive through a compatibility path.
- Oracle, strategy and evidence side: `harness`, `strategy/bound`, `evidence/bound_coverage`,
  `oracle/bound_v1.rs` and `oracle/boolean_v1.rs` read V1. FR-008 to FR-013 and NFR-004 now carry
  planned V2 criteria over `CheckedPackageV2`, which `strategy/bound` has not yet implemented;
  FR-002 (`harness`, FR-002-AC-7 to AC-18) and FR-004 (`evidence/bound_coverage`, FR-004-AC-16 to
  AC-24) now carry planned V2 criteria too (IR-815), which no code implements yet. The V1 readers named above sit in their final
  directories, named V1 in the module map, and each is deleted in the PR that adds its V2
  replacement. A layout test fails if a V1 type is named anywhere else. This is a rule about where
  the leftover may be, not a second supported path. `strategy/campaign.rs` reads no V1 type.

### Shared core: helpers, identities, node access, profile

- **One canonical module** `core/canonical.rs` is the one place CG calls `filament-canonical` (its own
  repository, `agent-ix/filament-canonical`; RFC 8785): `to_vec(value, Limits)` and `sha256`. CG
  depends on that crate directly, spelled `branch = "main"`, with no `fsl-replay` re-export (FSL's
  ruling, relayed by the IR planner; historical migration context). Content artifact
  preimages are encoded by that encoder and never by `serde_json`; the FSL-issued structural
  obligation identity has no CG-encoded preimage. JSON artifacts and content digest preimages
  go through this module. Both
  `serde_json`-based `deterministic_json` copies are deleted, not kept; this changes the bytes of
  emitted JSON artifacts once, and regeneration stays byte-identical (NFR-001). The nine `artifact`
  wrappers are deleted and callers use `Artifact::new`. The corpus case digest moves to this module
  too. CG writes no hash or encoding routine of its own. Coupling: CG's own `Cargo.lock` already
  resolves `filament-canonical` from FSL's tag `quire-canonical-v0.3.0`, through `fsl-replay`
  (`Cargo.lock:1345-1347`). A direct `branch = "main"` dependency adds a second entry, and CG's own
  former `make deny` one-copy check (`scripts/check_one_copy.awk`) rejected it. That checker
  and the planned owned replacement retire under IR-1105; Cargo's manifest and lock remain
  the dependency authority. The historical step 1a precondition is not an active gate.
- **Separate structural identity and content digests.** CG carries FSL's producer-issued
  structural `ObligationIdentity` through replay without minting or hashing it. `core::canonical`
  computes bounded RFC 8785 content artifact digests; `core/identity.rs` contains harness and
  module symbol types, not a `ContentDigest` newtype. Other chain identities (`package_id`, byte
  digests of provided source) retain their owning FSL or IR authority. The historical step 5
  proposal removed `ReplayInputs::backend_manifest` and its tool-pin manifest members; that
  member is absent from current source.
- **Identity newtypes.** `ModuleSymbol` and `HarnessSymbol` are validated Rust identifiers, built
  once where a harness is generated. `HarnessPath` is the pair. `KaniSolver` replaces the `solver:
  String` field. `generate_routed` pairs a record with its harness by the harness symbol, which is all
  the record's `Supported` disposition names, and two harnesses with one symbol are a typed error
  (`DuplicateHarness`, carrying the second one's `HarnessPath`), not a silent `collect` overwrite. Bounds travel as typed integers and are not re-parsed from decimal
  text.
- **Model items come from `filament-contract-model` directly.** IR's merged AD-006 (the codegen
  consumption seam; checked at IR `origin/main`) has codegen declare `filament-contract-model` for
  model items and the IR root crate only for the rest, because the root crate re-exports model
  items through a `pub use filament_contract_model::*` glob that IR removes (AD-006's R3-C2: codegen
  first adds the direct dependency, then IR removes the glob). In this layout that touches
  `core/ir`, `oracle/` and `kani/generate/`, the modules that name model types, and it is step 1d.
  CG's lock then holds one `filament-contract-model` and one `filament-contract-ir` (`make deny`).
- **One typed node-access layer** `core/ir/`: the only code in CG that opens a `CheckedPackageV2` body
  term. It exposes a node view with a typed tag, typed member accessors and typed errors, and
  carries the internal typed operator source of [FR-038](../core/functional/FR-038-typed-operator-catalog.md)
  for V2 consumers. Its entries distinguish identity, family, operand arity and order, result kind,
  and applicable rendering data; reachable range is calculated only for the scalar Kani operations
  that have that calculation. This replaces repeated identity matches without making CG an
  admission or vocabulary authority. The four walkers (70 `.get` call sites at this base) migrate
  onto it, one module per PR, and the count outside `core/ir` goes to zero. If IR exposes a typed
  decoder, the callers
  switch to it and `core/ir` is deleted in the same change; CG's one source for CG-only rendering
  decisions remains internal without retaining a forwarding layer for node access.
- **The version profile in one place** `core/profile.rs`: the emitted oracle crate's manifest
  template (written once, called by the three emitters), whose first-party dependency
  sources (git URL and tag or commit revision) are derived by `build.rs` from CG's own `Cargo.toml`
  at build time, never spelled a second time, and every contract and
  schema spelling listed under Current state. `RUNTIME_REVISION` is deleted (see Decisions taken
  from the planner). A spelling FSL will export (AD-002's R-Q5) leaves this file
  when it does. The profile holds spellings this build emits or requires; it records no tool
  version and asserts no digest over a file.

### The two recorded exceptions

**FR-005 (CLI conformance; TC-001, TC-002, TC-007).** FR-005 is in `core` but depends on FR-002
(strategy), FR-015 (kani) and FR-004 (evidence), against ADR-0056 rule 4. Decision (the IR
planner, on IR-344): a `publication` subsystem, `spec/publication/`, owning FR-005 and its three
test cases, and the code directory `publication/`. There is no FR-005 exception. The move is a
follow-up PR (migration step 7), and the registry note in `spec/spec.md` that records the
exception becomes obsolete when it lands.

| | Publication subsystem (decided) | Accepted core exceptions (not taken) |
| --- | --- | --- |
| Benefit | Rule 4 holds everywhere. `core` shrinks to shared primitives, which is what rule 4 says it is. The requirement sits in the top layer where it depends on the lower ones, the same direction the code takes. The code needs no upward import: the bundle, its limits and its diagnostic move to `core/artifact.rs` (step 2a), and only the atomic writer is `publication/`. | No spec movement. |
| Cost | One registry row, one directory, one matrix index row; `git mv` of FR-005 and TC-001, TC-002, TC-007 with ids unchanged (ADR-0056 identifier rules); the `Owning crates/modules` column changes for `publication`. FR-005-AC-5 describes bundle limits enforced in `core/artifact.rs` but lives in `publication/`, a split the criterion's verification (TC-002) already spans. | The exception stays for as long as the requirement spans subsystems, and "core depends on nothing" stops being checkable. The next cross-cutting requirement has a precedent. |

Splitting FR-005 into a core publication requirement and an integration requirement was not
taken, because it mints ids.

**`core/matrix/suites.md` (SUR-001, a SuiteRegistry).** ADR-0056 has no matrix slot for it.
Decision (the IR planner, on IR-344): `spec/core/functional/suites.md`, by analogy with ADR-0056
rule 5, which puts "a registry every subsystem consumes" in `core/functional/`. SUR-001 lists the
commands that validate and run every subsystem (spec validation, coverage export, MSRV build, the
Kani lane), so every subsystem consumes it, and it depends on no subsystem's requirement.
ADR-0056 is not amended. The move is part of migration step 7.

## Decisions

Statements a test can check. Local labels; the repository assigns requirement ids when a
requirement is authored.

- L-1. `src/` has the directories `core`, `oracle`, `strategy`, `evidence`, `kani`, `replay`,
  `routed` and `publication`, plus `lib.rs`, and every module in the map above lives in the one the
  map names. Test: a layout test lists `src/` and compares with a directory list held in the test;
  once step 7 lands the registry rows by directory, it reads the registry instead. The scalar
  file split is an additional step 3 exit check: `oracle/scalar/` declares `derive`, `lower` and
  `render` from `mod.rs`, and the scalar-specific logic resides in those files as the target tree
  assigns. The step 2 layout test does not require those files before step 3.
- L-2. The import graph is acyclic and follows the dependency direction above, `#[cfg(test)]`
  modules included, and no file imports an item through the crate root. Test: a layout test that
  reads `use crate::` lines and flags a bare `crate::<Item>` path in code (inline types, calls;
  not string literals or comments, so intra-doc links are rewritten by step 2g-0 but not checked). It lands at the end of step 2, after the edge-removal steps, so it can
  pass when it lands.
- L-3. `#[kani::proof]`, `#[kani::proof_for_contract]`, `kani::requires`, `kani::ensures`,
  `kani::any`, `kani::assume` and `kani::cover!` occur in string literals of non-test source in
  `kani/generate/render.rs` only. Test: a literal scan that ignores comments. Steps 4f and 4h
  removed the V1 and collection exceptions. Step 4i removed the frame template from `kani/generate/frame.rs`; the corpus template in
  `kani/generate/corpus/bounded_kani_corpus.rs` remains until 4g. L-3 remains open for the corpus.
- L-4. A `HarnessSpec` has exactly one cover (FR-015-AC-7; decision H-3), and `render.rs` places every cover after all
  assumptions, the subject call and every assertion, as the last statement. Test: the constructor's refusal, and a real-Kani test that a
  harness with an unsatisfiable assumption does not classify `Verified`.
- L-5. FSL's arithmetic control passes at every migration step, on the path that serves it: the
  `left + right + 1` mutant is `Falsified` with `amount_current = 999`, and the unmutated control
  proves with every cover satisfied. Test: filament-integration's exemplar tests (4 of 4), real Kani,
  run against CG's branch by each step's PR as a local run with a `[patch]` of CG into
  filament-integration, with the transcript in the PR (as step 2 requires for PR 210); a distinct
  CG-side control only if the facade allows it without copying fixtures. Immediate V1 retirement may leave L-5 unmet until the FSL-owned
  exemplar migration and passing V2 run. L-5 is retained as an open obligation, not a deletion gate.
- L-6. Kani output is read in `kani/output/` only, and the classifier, the terminal maps and the
  witness decode take typed values. Test: a grep for Kani's banner, check and playback wording
  outside that directory, over non-test source: the test modules that embed real Kani captures as
  fixtures (`kani/classify.rs`, the decode tests) are not scanned. Step 5 removed the former
  console-text classifier input and moved decoded-value comment parsing into
  `kani/output/playback.rs`; witness decoding still compares the resulting typed
  `RenderedValue`. The output reader supplies `CounterexamplePlayback` for classification and
  typed entries for witness decoding. Function replay entries now accept parsed `Playback` and
  recheck its byte and value bounds before decoding. `replay/function.rs` no longer reads Kani
  output text. Test callers perform the bounded parse of the complete retained counterexample;
  IR-1106 owns production driver intake. Public frame replay now accepts parsed `Playback`, with
  complete-source length and value count checked against requested and proving-run bounds before
  decoding; its caller performs the bounded parse in `kani/output/playback.rs`. The state-clause L-6 slice makes its decode entry take parsed
  `Playback` from `kani/output/playback.rs`
  through `kani/classify.rs::parse_state_clause_falsification` after that helper's
  falsified-run check and bounded parse. It retains harness identity,
  selected clause, generated postcondition assertion, property and state-field draw-order
  checks before binding values. CG's replay text intake is complete at the frame, function and
  state-clause boundaries; L-6 retains the other residuals stated above.
- L-7. The report path is `<target-dir>/filament-kani-report-<pid>-<seq>.json`, unique to the launch,
  removed only by its own run before launch and after reading, and absent from every
  `ArtifactBundle`. Test: a stand-in launcher that leaves another run's report, and concurrent
  runs in one target directory.
- L-8. `serde_json::Value` and `.get("` appear for body terms only in `core/ir`. Test: a grep
  gate.
- L-9. The canonical byte encoder and the content digest are called from `core/canonical.rs` only.
  Generated source maps and proof graphs pass their finite typed records through that boundary and
  carry RFC 8785 JSON plus one newline, bounded to 16 MiB including the newline. A counted,
  non-retaining projection preflight refuses an oversized artifact before allocating its JSON
  tree. Corpus case names hash a separate 1 MiB canonical preimage without a newline.
  `deterministic_json` and `fn artifact(` have no definition. Test: a source check and
  exact generated bytes, names, and typed encoding refusals.
- L-10. `module_symbol` and `harness_symbol` have no `String` field outside `core/identity.rs`, and
  two harnesses sharing a harness symbol are a typed error in `generate_routed`. Test: a duplicate-key
  test on its pairing helper, because unique name assignment makes the duplicate unreachable from
  the public entry.
- L-11. The oracle crate manifest template, the runtime dependency spelling and every contract
  and schema spelling are defined in `core/profile.rs` once; the dependency sources it emits are
  derived from CG's own `Cargo.toml` by `build.rs`.
- L-12. `BoundPackage` and `BoundClause` are named nowhere in `kani/`, `routed/` or `replay/`, and
  after the last V1 reader is replaced nowhere. Until step 4f the interim exceptions, listed by
  file, were the V1 arm in `kani/generate/{outcome,negotiate,clause}.rs` and the V1 clause
  form and preflight in `routed/capability.rs`. Step 4f removed these paths and their V1-only
  tests; the L-12 end-state remains absolute.

### Migration order

Each step is one PR (several for steps 2, 3 and 4) and keeps CG's own main green. Step 4f
deletes the deprecated V1 path before its V2 replacement; affected external consumers are tracked
with their owners and the unbacked criteria remain open.
Per the ruling there is no compatibility layer anywhere in it. It is the order IR-348 files its
tickets in. The planner tracks these numbers: 4e is the public generator entry, 5 is the terminal
map, 6 is the V1 reader deletions and 7 is the publication move.

1. **Shared core, no moves.** Precondition for 1a, a testable condition: FSL's `filament-canonical`
   dependency and CG's resolve to ONE lock entry, so `make deny` passes with the direct
   dependency. That needs FSL to move `filament-canonical` to `branch = "main"`, which waits on the
   owner. 1a (and IR-274) does not merge before it; the driver's lock is the second consumer to
   check. 1a:
   `core/canonical` calling `filament-canonical` directly (RFC 8785, `to_vec` and `sha256`; AD-003),
   deletion of both `deterministic_json` definitions and the nine
   `artifact` wrappers, and the corpus case digest moved onto it. 1b: identity newtypes
   threaded through `kani_obligations`, `state_frame` and `routed_generation`, with the typed
   duplicate error. 1c: `core/profile`, with `RUNTIME_REVISION` deleted. 1d: declare
   `filament-contract-model` directly and import model items from it, before IR removes the root
   glob (IR's AD-006, R3-C2).
2. **Edge removal, then directories.** Precondition: PR 210 has landed, after this AD is approved
   and with a local `make kani` transcript from its head. 2a to 2b are definition moves in the flat
   layout, each removing an edge a rename cannot: 2a moves `ArtifactBundle`, its limits,
   `PublicationDiagnostic`, `PublicationErrorCode` and `PublicationDestinationState` (a field of the
   diagnostic), `SourceProbe` and `SourceRegion` out of `publication` and `oracle` into the modules
   that become `core`, together with what those types hold so that `core` imports nothing: `Artifact`
   and the generation diagnostic types (`GenerationTerminalState`, `GenerationErrorCode`,
   `GenerationDiagnostic`). In the flat layout they are `artifact`, `diagnostic` and `source_map`.
   2b moves the proof-dependency census types (including `ProofDependencyState`, a field of the
   edge and the request) to `census` (flat `kani_census`), and the harness and identity record
   types, flat `kani_identity` because `identity` is already `core/identity.rs` (`KaniObligationHarness`,
   `KaniScalarObligationHarness`, `ObligationKind`, `ObligationBinding`,
   `KaniObligationIdentity`, `ScalarObligationIdentity`, `ScalarObligationArgument`,
   `EmbeddedOracle`, `StateFrameHarness`, `StateFrameProperty`, `StateFrameIdentity`,
   `StateFrameScope`, `StateFieldDomain`, `StateComparison`) to `identity`, since the harness
   records hold them and `identity` would otherwise import `generate`, so
   `kani_execution`, `kani_witness_join` and `spine_replay` stop importing the generators.
   2d-0 is the third definition move and lands after 2c, before 2d: it moves the shared naming
   helpers out of `oracle` into `core/naming.rs` (`bounded_readable_component`,
   `readable_name_component`, `upper_camel`, `unique_names`, `unique_pair`, `oracle_symbol`,
   `reference_identifier`, `observation_name` and the private `rust_component`) and
   `MAX_GENERATED_SOURCE_BYTES` into `core/artifact.rs`, and points every importer at the new
   module path. `observation_name` becomes `pub(crate)` because `reference_key`, which stays in
   `oracle`, calls it; that visibility is the only edit to a moved item. The tests of
   `unique_names` and `oracle_symbol` (in `oracle.rs`, traced to FR-022-AC-9 and TC-033) move to
   `core/naming.rs` with the items, their trace tags unchanged. Without this step
   `core/naming.rs` is never created, because 2d moves `oracle.rs` whole, and L-1 cannot pass.
   It carries no behaviour change: the items otherwise move unchanged and the generated output
   is byte-identical. 2c to 2g are `git mv` plus path fixes, imports by module
   path, no logic change, one PR per subsystem in leaf order: 2c `core`, 2d `oracle` (with `bound`
   landing as `oracle/bound_v1.rs`), 2e `evidence` and `strategy` (the one `pub mod
   bound_strategy` path leaves here; its callers in `tests/it/` and any item reached only by
   that path are re-exported by name or made private in the same PR), 2f `kani` (every flat `kani*` file, `state_frame` and the four `bounded_*`,
   `definedness_arithmetic` and `finite_reference_graphs` files, with the `run`, `output`, `classify`
   split of `kani_execution` and `kani_transcript`, the split of `kani.rs` and `kani_obligations.rs`
   and the scan half of `kani_witness_join`; a verbatim item move: items move unchanged between
   files, with no logic edit and byte-identical output; and the test back-edge, which dissolves
   rather than moves to `tests/it/`. The step 2f item map below names the destination file, the
   visibility and the owning step of every item, so the PR has nothing left to decide), 2g
   `replay`, `routed`, `publication` (with the decode half of `kani_witness_join`).
   The crate-root imports (L-2) are rewritten by the steps that move the files: each of 2d to
   2g rewrites every root-path import in the files it moves to a module path, and 2g-0, a sweep
   PR before the layout test lands, rewrites any that remain (`use crate::{..., Item}` and
   `use crate::Item`, in `#[cfg(test)]` modules too; `lib.rs` keeps its re-export list). The
   sweep also covers inline paths in code, `crate::Item` outside a `use` line, and intra-doc
   links that name a root item; it leaves string literals (the template text `"crate::State"`
   and the like) alone. At the time of writing there are two inline code paths,
   `crate::GenerationDiagnostic` in `kani.rs` and in `kani_obligations.rs`, and ten intra-doc
   links naming a root item, in six files (`generation`, `kani_obligations`, `spine_replay`,
   `kani_witness_join`, `kani_identity`, `oracle`). 2g-0 changes paths only. The layout test
   (L-1, L-2) lands with 2g; it reads `use` lines and also flags `crate::<Item>` with no module
   segment in code outside string literals. It does not read comments, so the doc links are
   rewritten by 2g-0 and not checked by the test.
3. **Typed node access and the scalar split.** `core/ir` with the
   [FR-038](../core/functional/FR-038-typed-operator-catalog.md) operator source, then
   `state_frame`, `exact_scalar`, `composite_equality` and `exact_function` onto it, one PR each.
   The `exact_scalar` PR starts from the step 2d result, where the complete implementation is in
   `oracle/scalar/mod.rs`. It moves shared checked-node walkers into `core/ir`, moves descriptor
   derivation to `oracle/scalar/derive.rs`, node lowering, bounds and operation checks to
   `oracle/scalar/lower.rs`, and source and artifact rendering to `oracle/scalar/render.rs`.
   `mod.rs` keeps the public scalar types and entry points and orchestrates those stages; it does
   not retain their implementations. File-local helpers and tests move with the behavior they
   exercise. The exit check inspects those module responsibilities and the step 3 scalar file
   layout, then runs the existing scalar generation and agreement tests plus the repository gate
   on the code PR. The public API, claim/refusal outcomes and emitted artifacts remain equivalent;
   this step introduces no old-path forwarding module or other compatibility layer. L-8 lands
   with the last typed-node-access PR.
4. **The one generator.** Step 4f, the deprecated V1 retirement, has landed and is independent
   of 4a to 4e. Those steps remain the work needed to back the V2 requirements and controls.
   - 4a: confirm the regression requirement (L-5) on the supported V2 path after the FSL-owned
     exemplar migration. A CG-side control is added only if the `fsl-replay` facade offers a way
     to build the package (`call_site(...).package`, or FSL source plus `fsl_replay`); otherwise
     that need is routed to FSL. No copied QI test and no FSL-emitted package file.
   - 4b: `HarnessSpec`, `render` with the cover rule, and the scalar family ported. Its design is
     decided in "The HarnessSpec and render contract (step 4b)" (H-1 to H-3, R-1, P-1 to P-3), and
     its criteria are FR-015-AC-112 to FR-015-AC-117 with TC-025 steps 42 to 47. Scope: `spec.rs`,
     `render.rs`, the scalar port, the differential test that proves it byte-identical (P-2, P-3) and the
     rename of `render_scalar` (surface listed in P-1). It does not touch the precondition, contract, frame,
     collection, corpus or V1 templates, and it leaves L-3 unlanded (L-3 also needs the
     IR-1084 frame renderer port and 4g after completed 4f and 4h); after 4b the FR-015-AC-58 guard's list of
     driven files loses `scalar.rs` and gains `render.rs`.
   - 4c: the V2 contract arm. IR-489 authored its FR-015 input spec; IR-948 delivered V2
     precondition and postcondition slices. IR-266 owns unrendered V2 invariant support;
     IR-917 owns remaining FSL-authored clause and mutation
     controls through `HarnessSpec`. QSL-1154 owns moving the filament-integration exemplar to the
     supported V2 arm. Step 4f deletes only V1-only templates and does not remove delivered V2
     slices or reintroduce a V1 template.
   - 4d: the V2 census input (FR-015-AC-22/25/44/45) is implemented by IR-1044 for supported
     `ObligationItem::V2Clause` items, using the typed requests in `kani/census.rs`. Valid sorted
     dependencies, derived readiness and `not_run` are in the sealed harness identity and persisted
     record; malformed declarations produce typed invalid records with no harness. Tagged focused
     tests over an admitted FSL precondition supply generation-time evidence, not an installed-Kani
     verdict. The frame family is ported separately, with `generate_state_frame_obligations`
     becoming an `ObligationItem` arm.
   - 4e: **CG's one public generator entry exists** (`negotiate_kani_obligations` with the scalar,
     contract and frame arms, the public path for everything `generate_kani_bundle` served). This
     step also adds the routed public V2 contract-clause `KaniForm`, its typed form identity,
     preflight and tests in `routed/capability.rs`. The form takes an admitted
     `CheckedPackageV2`, the selected checked clause node and its obligation role; preflight
     authenticates that selection and role against the checked graph and uses the 4c V2
     contract-family lowering and its typed refusal. It does not accept a `BoundClause` or
     repackage the retired V1 arm. The preceding spec change must cover FR-019's routed form and
     retain the precondition, postcondition and invariant obligations of FR-019-AC-25,
     AC-26 and AC-33 while assigning their V2 representation. The V2 route and its tests
     must pass before the FSL-owned follow-up moves its control.
     This is the step the leader reports to the planner when it lands. A FSL-owned follow-up
     then moves FSL's filament-integration exemplars, which formerly called `generate_kani_bundle`,
     onto that entry; it is a FSL ticket, not CG work.
   - 4f: immediate deletion of deprecated `generate_kani_bundle`, `KaniArtifactBundle`,
     `ProofDependencyGraph`, the V1 obligation arm, bundle validation, V1-only readers and callers,
     with the matching `interface-001` edit. Also remove `routed/capability.rs`'s public
     `KaniForm::V1BoundClause`, its `KaniFormName` identity and V1 clause preflight, plus their
     V1-only tests. Delete rather than adapt V1 input or retain a forwarding entry. The census types
     in `kani/census.rs` stay: the V2 census input needs them, and the corpus imports them until
     4g. `validate_dependencies` (census validation, and the `KaniDiagnostic` it returns with the
     identity and path helpers it uses) is not bundle validation for this purpose: the corpus calls
     it until 4g (`bounded_kani_corpus.rs`), so 4f leaves it in place. The items of
     `census_validation.rs` (`validate_dependencies`, `KaniDiagnostic`, `KaniErrorCode`) are removed once their last caller is gone: the V1 bundle path
     (removed at 4f) and the corpus (removed at 4g), or earlier when the V2 census input replaces them. It is not in `kani/census.rs`
     because it returns the V1 bundle's error type. Step 2f put it, with `KaniDiagnostic`,
     `KaniErrorCode`, the helpers and (at that time) `deterministic_json`, in `kani/generate/census_validation.rs`,
     and everything else of the bundle in `kani/generate/v1_bundle.rs`, so 4f deletes `v1_bundle.rs`
     whole. Remove V1-only error variants and helpers that have no remaining caller; retain
     `census_validation.rs` items required by the corpus until 4g or V2 census replacement.
     The V2 census (4d), V2 contract family (4c), public route (4e), installed Kani control and
     FSL exemplar move are not deletion gates. IR-1044 now backs FR-015-AC-22/25/44/45 on the
     supported V2 generation path; the other V2 family and installed-Kani obligations stay open.
     No criterion is deleted or rewritten. Former external consumers
     are inventoried and routed to their repository owners; this PR does not copy their files.
   **Criterion and evidence disposition for 4f (2026-10-27 owner ruling, IR-348).** Each
   requirement file retains the original criterion text and identifies a retired V1-only row
   or an open surviving obligation. No row is marked retargeted solely because a similar V2
   criterion is planned.

   | Criteria | Status after V1 retirement | Owner |
   | --- | --- | --- |
   | Retired V1-bundle-only claims | Original criteria removed from the active requirement artifacts. No V2 proof is inferred from the old Kani run or differential. | IR-348 |
   | FR-031-AC-18 | The bundle-consumer half retires; the native saturating divide/remainder refusal stays open. | IR-348 records the split; IR-1045 owns native implementation. |
   | FR-015-AC-7/53/58 | The V1 contract/bundle portions retire; exact cover-last and emitting-entry controls remain open for the surviving V2 precondition, scalar, state-clause, frame-effect and corpus families. | IR-348 for test-list update; IR-917 for V2 clause proof controls. |
   | FR-015-AC-2/8/9/10/11/12/13; FR-031-AC-10 | Their only tagged V1 `BoundClause` tests retire. Surviving V2 identity, assumption, refusal and native-consumer claims stay open; no coverage is carried forward from the removed tests. | IR-348 for status/test replacement; IR-266 for unrendered invariant support. |
   | FR-015-AC-19/20/24; FR-005-AC-4 | The prior V1 evidence retires. Original transition, oracle, playback and cross-lane agreement claims stay open until measured on supported paths. | IR-348 records the gap; IR-917 owns the FSL-authored V2 clause control. |
   | FR-015-AC-22/25, AC-44/45 | IR-1044 implements the typed V2 clause census and tests its invalid/no-harness cases and full persisted valid records. This is generation-time evidence on a supported FSL-emitted precondition, independent of `ProofDependencyGraph` retirement; no installed-Kani result is inferred. | IR-1044; independent acceptance pending. |
   | FR-015-AC-40/41 and other V2 clause rows | Remain independently planned or partly implemented; IR-489 authored the 4c spec, IR-948 delivered precondition/postcondition slices; V2 invariant still refuses. IR-917 owns FSL-authored clause/mutation controls. | IR-266 for invariant; IR-917 for remaining control. |
   | FR-019-AC-25/26/33 | V1 `BoundClause` roles and tests retire, while the surviving typed V2 form/status/refusal obligations stay open. | IR-348 for V1 route deletion and status register. |
   | NFR-006-AC-4; SUITE-008 | The `kani_generation` filter remains and must select V2 tests. The suite command stays in place; its test inventory and gate counts are reconciled after V1 tests retire. | IR-348. |
   | `interface-001`; QI IT-011 | Remove the deprecated public operation and update the direct external QI caller and its proof/control evidence without copying fixtures. | IR-348 for CG API; QSL-1154 for QI. |

   A test deletion does not discharge any surviving criterion. FR-015-AC-53/58 require
   inspection of the emitters that remain, and FR-005-AC-4 requires measured agreement or
   an explicit difference. The V2 census, clause and QI controls are not deletion gates.

   - 4g: the corpus, retired per family in three slices with no compatibility wrapper and no second
     public generator (IR-598, FR-015-AC-109 to AC-111); step 4b (IR-858) gates every slice. The
     arithmetic slice deletes the `Arithmetic` arm and `definedness_arithmetic.rs`; V2 does not
     serve divide or remainder (div settles `Unsupported(OperationNotRendered)`, rem stays a
     refused identity) until IR-854, which also owns `mod`. The collection slice can proceed
     after completed step 4h, and deletes the `Collection` arm and `bounded_collections.rs` only
     when its own symbolic replacement and control obligations pass. The graph slice, gated
     on IR-805, deletes the `Graph` arm, `finite_reference_graphs.rs`, the classifier, the corpus
     replay (`replay_counterexample` on the corpus case, `compile_corpus_fsl_package` and their
     identity helpers in `replay/function.rs`, with their only caller) and the whole public
     corpus API with the generation-time `KaniOutcome`. It removes the corpus's calls to
     `validate_dependencies`. With step 4f having deleted `v1_bundle.rs`, any remaining
     `census_validation.rs` item stays only for a live corpus caller; step 4g or the V2 census
     input removes each item when its last caller leaves. Until a family's slice lands, that
     family's corpus arm stays as it is,
     with its own template: it has
     no symbolic input (a ground `assert!` over literals), and its cover after that assertion
     (FR-015-AC-55, IR-464) is reachability past the assertion only. It is an interim exception
     to L-3 and, until it renders through `HarnessSpec`, outside L-4; FR-015-AC-58's inspection
     covers its text meanwhile. QSL-353 establishes emission-to-admission coverage but does not
     provide the symbolic corpus. After a family's V2 cases are backed
     from FSL-emitted packages admitted through Contract IR, and the collection and graph cases
     satisfy FR-015-AC-96 to AC-102, the hand-built package lowerer retires. The graph path first
     needs Contract IR's typed finite model-object population input; a caller expansion ceiling
     cannot replace it. The admitted symbolic cases render through `HarnessSpec` and `render.rs`
     under the cover rule; a case with no symbolic input does not render a proof. Generation
     returns no proof verdict (FR-015-AC-95); the installed backend supplies one under FR-017.
     L-3 remains open until 4g retires the corpus; steps 4f, 4h and 4i have landed in this branch. IR-347 moved the Kani family lowerings
     into CG; IR removal follows this consumer change. FR-015-AC-109 has retired CG's
     arithmetic lowerer, so the current CG lowerer set is collection and graph. The collection and graph
     corpus arms, replay and shared auxiliaries remain; this does not complete step 4g.
   - 4h (landed in PR #588): the collection family. `kani/generate/collection.rs` lowers an admitted model-field
     collection claim to a `HarnessSpec` and `render.rs` renders it under the cover rule, so the
     file no longer emits `#[kani::proof]`, `kani::any`, `kani::assume` or `kani::cover!` itself.
     It keeps its typed domain and its refusals. The collection proof template is now in
     `render.rs` and is subject to L-4; FR-015-AC-58's inspection covers the emitted text. Step 4h needs `HarnessSpec` and `render` from step 4b and is independent of
     4c to 4g.
   - 4i (IR-1084): the frame family. `kani/generate/frame.rs` builds a typed `FrameSpec`
     through `HarnessSpec::new_frame`; `render.rs` emits the symbolic state, bounds, subject call,
     role-specific assertions and one cover after every assertion. The frame family retains its
     admitted domain, roles, identity, refusals, and public route. The FR-015-AC-58 source guard
     leaves only the still-live corpus template outside `render.rs`; L-3 stays open for 4g.
5. **One output reader and the terminal map.** The playback scanning already sits in
   `kani/output/playback.rs` (step 2f moved it verbatim); this step changes the interface:
   `playback.rs` returns typed entries and its own typed refusal, `replay/witness.rs` takes them
   and `DecodeFailure` is built from that refusal, and `classify_kani_run` takes the extracted
   playback in place of the console text, which removes the interim edge from `kani/classify.rs`
   to `counterexample_playback`. The remaining transcript-taking replay entries listed under
   Interim exceptions are IR-348 step 5 completion work; each caller must pass typed playback
   to its decode entry before L-6 closes. Batching follows, in
   `run/` only. `ReplayInputs::backend_manifest` and the manifest members `spine_replay` builds
   from it are deleted here, with the tool pin QSL-351 drops. Step 5's reader and the C-09 map
   (`kani/terminal.rs`) produce `TerminalValue` (the FR-029 map from `KaniRunOutcome`, and the
   C-09 map from IR's `KaniOutcome` with the replay outcome). The `Inconclusive(cause)` types
   are merged in FSL 02530e7 (FSL has ruled, relayed on IR-465, vacuity stays `Proved{0}`, no
   `NonZero`; the tool pin is gone, #551), and the FR-029 map is built on them over the pair
   (outcome, replay settlement). The IR-outcome map (FR-030) is built the same way as
   `ir_outcome_terminal_value`, with `Declined` carrying IR's `Std001Code` as `DeclineCode::Std001`
   (FSL #634).
   - The map follows FSL's merged ADR-013 C-09 and ADR-011 T-13 (FSL #550, QSL-354; checked at FSL
     `origin/main`: T-13 says the driver `filament-driver` owns the S6b run, the E9 replay
     (`fsl_replay::replay`) and the FR-331 terminal record, CG owns the C-09 map and settles
     dispositions, and parity is settled inside `replay`). It adds no behaviour claim of this AD;
     FR-029 is amended by its own ticket, and the two causes are merged in FSL. The map is total over
     (Kani outcome, FSL replay result): a reproduced replay gives `Refuted`; a replay
     disagreement, or one that completes no value, gives
     `Inconclusive(InconclusiveCause::ReplayParity)`; a non-fault `ReplayRefusal` (identity
     mismatch, decode refusal, stale dependency, limit reached) gives
     `Inconclusive(InconclusiveCause::ReplayRefused)` carrying that refusal's catalog code; a
     fault (FSL `InternalFault`) gives `TerminalValue::Failed`. A refuted Kani outcome never
     becomes `Refuted` without a reproduced replay. The spellings are `replay_parity` and
     `replay_refused`.
   - Closed-set rule (FSL's ruling, relayed by the IR planner; design intent following FSL's
     merged C-09): `ReplayRefused` carries only FSL `ReplayRefusal` codes, a closed set FSL owns.
     CG-origin defects map to `TerminalValue::Failed`, with no CG code inside `ReplayRefused`:
     `SpineReplayError::{UnboundArgument, FieldDelimiter, Transcript, WrongArm, Identity}`,
     `FrameReplayError::{Transcript, Envelope, Name}`, `ReplayPackageError::InvalidFunction` (none
     carries a FSL code), the envelope failure, and a Kani playback outside the harness proof bound, which CG checks before building
     the envelope. AD-001's Failure view keeps each a distinct typed state before the map.
   - FSL's answer on CG-side refusals (relayed; keyed on when the refusal happens, and consistent
     with the when-rule in AD-003's R-Q1 as in the follow-up PR 216, which is not edited here):
     a refusal before Kani runs, when the obligation's own input is refused (IR's `Refused`,
     `InvalidInput` and `IncompleteInput` outcomes; nothing was proved), is
     `Declined(ProofRefusalCause)`, mapped by the IR-outcome map. A caller-lock refusal is not
     that case: in CG it is `DependencyLockError`, reached through `ReplayPackageError::Dependencies`
     (interface-001; FR-016-AC-16 to AC-19), which happens in replay setup AFTER Kani refuted, so
     it is the after-Kani case and not a `Declined` candidate. A replay setup refused on data
     after a refuted Kani run, by a FSL refusal that carries a code (`CallSiteRefusal` `Compile` or
     `UnknownFunction`, a dependency-selection refusal, and `DependencyLockError::Input`, which is CG
     applying the same rule), is
     `Inconclusive(ReplayRefused)` with that FSL code. FSL ruled this (relayed on IR-465): `Declined`
     is only for a refusal before any backend run, and FSL amends its FR-121 to say so.
     `InvalidFunction` and `Name` carry no FSL code and map to `Failed`;
     CG has no `DependencyLockError::Duplicate` (FR-016-AC-24, built): the lock admission dropped its own duplicate
     pre-check and builds FSL's dependency input, so FSL refuses a repeated identity as
     `invalid_package` and it arrives as `DependencyLockError::Input` (FSL ruling, relayed on IR-465,
     a FSL ruling recorded by the planner; AD-003 R-Q1). A decode failure (`DecodeFailure`, `EvidenceFailureCause::Decode`) is not in that list:
     it is a CG defect, a playback that does not type against the bindings CG persisted, and maps
     to `Failed` (AD-003, link 7). Faults stay `Failed`. `CallSiteRefusal::code()` and
     `DependencyInputRefusal::code()` are already in FSL `main`, so no code is missing;
     `Inconclusive(ReplayRefused)` is in FSL's types.
   - Layering. The C-09 map is a public entry in `kani/terminal.rs` that the driver calls; the
     driver runs the obligation and the replay and pairs the two, as FSL's merged T-13 says. Its
     first input is IR's `KaniOutcome` (ADR-013 C-09's `KaniOutcomeKind`); the FR-029 map from
     CG's `KaniRunOutcome` is the other entry. Its second input is a replay-outcome type that
     `kani/terminal.rs` defines from `fsl-replay` types (a FSL result, a FSL `ReplayRefusal`, a
     FSL fault) plus two CG-raised variants, so `kani` imports nothing from `replay`: a CG-origin
     defect, and a setup refusal on data (the after-Kani case above) that carries a FSL code from
     QSL-352; those codes already exist in FSL `main`. The setup-refusal variant carries the code of a
     `CallSiteRefusal` or a `DependencyLockError::Input`, which includes a repeated dependency identity (AD-003 R-Q1).
     `replay/` imports `kani` (downward) and owns the conversion: it turns its own errors
     (`SpineReplayError`, the envelope failure, the out-of-bound playback) and FSL's result into
     that type, so a CG-origin failure reaches the map as the CG-defect variant and becomes
     `Failed` there. `routed/` does not pair.
6. **V1 readers.** Each of `harness`, `strategy/bound`, `evidence/bound_coverage`,
   `oracle/bound_v1.rs` and `oracle/boolean_v1.rs` is replaced and deleted with its V2 criteria.
   IR-364 (the V2 strategy chain: FR-008 to FR-013 and NFR-004 over `CheckedPackageV2`) is
   owned by the IR team and is ordered before this step. The V2 criteria of FR-002 (`harness`) and
   FR-004 (`evidence/bound_coverage`) are ticket IR-815 and are also required before this step.
   FR-005 (CLI conformance) is outside the IR-364 chain. Its serialized-package input is defined
   by interface-001 `contract_package`, a V1 `BoundPackage`; its V2 input follows the open
   interface-001 direction (undecided, with the planner), and its FR-002 dependency follows
   IR-815. No
   V1 reader is deleted until its criteria exist. `typed_dependency_parameters` and `generate_boolean_oracle`, which the V2
   `kani` and `kani_obligations` import, are moved or replaced before `boolean_v1.rs` is deleted
   (see the `oracle` naming and V1 rows of the module map).
7. **Spec follows the code.** One spec PR: the registry rows by directory; FR-005 and
   TC-001, TC-002, TC-007 to `spec/publication/`; SUR-001 to `core/functional/`; `interface-001`
   and `tests.md` fixed. The same PR repoints every spec document that cites a flat source path
   deleted by steps 2a to 2g (`src/spine_replay.rs`, `src/kani_witness_join.rs`,
   `src/frame_replay.rs`, `src/capability.rs`, `src/routed_generation.rs`, `src/kani_transcript.rs`,
   `src/kani_execution.rs`, `src/oracle.rs`, `src/exact_scalar.rs` and the like), and the
   registry's module column. The list measured at step 2g, by a grep of `spec/` for each deleted
   flat file name: FR-016, FR-017, FR-021, FR-024, TC-026, TC-027, TC-035, ADR-002, AD-001,
   AD-002, AD-003, `interface-001` and `spec/oracle/matrix/tests.md`. Paths that name another
   repository's files (AD-003's `src/kani/outcome.rs` is IR's; FR-021's
   `src/exact/expression.rs` is RT's) are not stale. The step re-greps before it starts, because
   later steps delete more flat paths. `git mv`, ids unchanged. When this step lands, the registry note in
   `spec/spec.md` that records the FR-005 exception becomes obsolete and is deleted in the same
   PR, as is the SUR-001 note. A separate follow-up, not edited here: AD-001's Current state and
   Risks are stale against this AD (it lists the corpus and profile modules as V1, and says Kani
   publishes no machine-readable verdict while the `--export-json` decision says otherwise). The
   spec PR of this step is the place to fix them.

### Step 2f item map

Step 2f is a verbatim item move, but the first form of this AD named files, not items, and
several files (`kani.rs`, `kani_obligations.rs`, `kani_execution.rs`, `kani_transcript.rs`,
`kani_witness_join.rs`) are split across the new files. A coder cannot move an item whose
destination the AD does not state, and the first coder for 2f stopped for that reason. This map
states the destination of every item of every file step 2f touches. It was read from `src/` at
`origin/main` after step 2e (PR 228), by item name; no build was run for it, so the visibilities
below are the narrowest that a read of the call sites says the new file boundaries need, and the
coder confirms them by compiling.

**Counting rule.** An item is a column-0 `fn`, `struct`, `enum`, `trait`, `const`, `static`,
`type`, `impl` or `macro_rules!` (any `pub` form) outside the `mod tests` block, and a
four-space-indented item of those kinds inside it. `use` lines and the `mod tests` line are not
items. An `impl` block is one item. Methods, nested items, variants and fields belong to their
parent item. Every item of the files listed below is assigned to exactly one new file in these
tables; each table states the count it covers, and the per-destination rows add up to it.

| Source file | Production items | Test items | Total |
| --- | --- | --- | --- |
| `kani.rs` | 38 | 0 | 38 |
| `kani_obligations.rs` | 70 | 12 | 82 |
| `kani_execution.rs` | 46 | 37 | 83 |
| `kani_transcript.rs` | 31 | 21 | 52 |
| `kani_witness_join.rs` | 19 | 15 | 34 |
| `state_frame.rs` | 36 | 2 | 38 |
| `bounded_kani_corpus.rs` | 22 | 31 | 53 |
| `bounded_kani_profile.rs` | 3 | 5 | 8 |
| `bounded_collections.rs` | 1 | 2 | 3 |
| `definedness_arithmetic.rs` | 1 | 2 | 3 |
| `finite_reference_graphs.rs` | 1 | 0 | 1 |
| `kani_census.rs`, `kani_identity.rs` (step 2b files, renamed only) | 8, 16 | 0 | 24 |

#### What the move may and may not change

- An item's text is unchanged: no logic, name, signature, attribute, doc comment or string literal
  edit. The string `"kani_execution::classify_kani_run"` that `classify_success` hands to IR's
  `KaniOutcome::proved_from_checks` stays exactly as written: it is data, not a path, and changing
  it would be a behaviour edit.
- What may change: `use` lines and module paths; an item's visibility, widened to the narrowest form
  its new boundary needs (`pub(super)` for use inside the directory, `pub(crate)` for use outside
  it), as the Visibility column states, with only the fields the row names widened; the
  `//!` header of a split file, divided between its successors; the INTERIM header sentence that
  `v1_bundle.rs` and `census_validation.rs` each carry (the step that deletes the file); and
  intra-doc link paths. A row that
  says "unchanged" widens nothing.
- Files created: every file this map names, and the `mod.rs` of `kani/`, `kani/generate/`,
  `kani/generate/lower/`, `kani/generate/corpus/`, `kani/output/` and `kani/run/`. A `mod.rs` holds
  only module declarations and their comments, as the 2e `mod.rs` files do. Files not created:
  `generate/spec.rs` and `generate/render.rs` (step 4b) and `terminal.rs` (step 5). Template text
  stays where it is today (`render_scalar`, `render_precondition`, `render_contract`, and the
  state-frame and corpus templates); where it goes later is for the steps that own it.
- `lib.rs` replaces the flat `mod` lines of the moved files with `mod kani;` and points its
  `pub use` list at the new module paths (`kani::generate::outcome::...`, `kani::run::...` and so
  on). The set of re-exported names does not change, so no test code under `tests/` changes (comment lines and assertion or failure message strings that cite a deleted source path may be updated, paths only).
- Files outside the move whose imports of moved items are rewritten to the new module paths:
  `spine_replay.rs` (`kani_identity` and the `DecodeFailure` import), `routed_generation.rs`
  (`kani_identity`, and the test module's `kani::KaniSolver`, which becomes `kani::abi::KaniSolver`),
  the inline `crate::kani::validate_dependencies` calls in the corpus, the flat `kani_witness_join.rs` (`kani::abi`, `kani::identity`,
  `kani::output::playback`), and the intra-doc links in `oracle/scalar/mod.rs` that name
  `kani_obligations::render_scalar`.
- `kani_census.rs` becomes `kani/census.rs` and `kani_identity.rs` becomes `kani/identity.rs`,
  whole, as 2b prepared; the latter imports `kani::abi` where it imports `kani` today.

#### Decisions

- **D-1. The two halves of `kani_witness_join`.** Step 2f moves the scan half, which is Kani's
  text and so belongs in `kani/output/`; step 2g moves the decode half to `replay/witness.rs`. The
  scan half is `HARNESS_MARKER`, `CHECK_MARKER`, `check_clause`, `select_assertion_block`,
  `read_block`, `unescaped_quote`, `bracketed`, `concrete_entries`, the `Playback` and `CheckKind`
  types, and `DecodeFailure` with its `new`. `DecodeFailure` goes with the scan because the scan
  raises it in every refusal and `kani` must not import `replay`; `decode_falsification` raises
  it too and imports it from `kani/output/playback.rs`, the downward direction. The decode half
  is `WitnessSchemaError`, `argument_types`, `byte_width`, `decode_falsification`, `decode_values`,
  `boolean_comment` and `first_out_of_domain`. `boolean_comment` is not scan: its one caller is
  `decode_values`, which cross-checks a value against Kani's decoded-value comment, and the target
  design has `replay/witness.rs` compare the rendered value; it stays with the decode half and is an
  interim exception (below). After 2f the flat `kani_witness_join.rs` holds the decode half and its
  whole test module, and imports the scan half from `kani::output::playback`. All 15 of its tests
  stay with the decode half, because they exercise `decode_falsification`; the one that calls
  `read_block` and reads the `check_text` of a `Playback` does so through the `pub(crate)` the scan
  half gains, which points downward.
- **D-2. `kani.rs` (historical step-2f allocation).** `kani/abi.rs` holds only what `abi` is named for: binding roles, primitive
  types, integer bounds, `KaniSolver`, `i64_literal`, `adapter_options` and `readable_component`.
  `KaniSubjectBinding` is not an `abi` item: only the V1 bundle uses it (as a field of
  `ProofDependencyGraph` and in the bundle's ABI), so it goes with the bundle. The bundle is
  retired at 4f. Before that deletion, `tests/it/kani_generation.rs` drove the bundle and
  FSL's V1 control used it. Step 2f placed it in `kani/generate/v1_bundle.rs`, a file that
  step 4f deleted whole.
  `validate_dependencies` must outlive 4f while the corpus calls it, and it returns
  `KaniDiagnostic`, so `KaniDiagnostic`, `KaniErrorCode` and its required validation helpers
  stay in `kani/generate/census_validation.rs`. Step 4f deletes any helper and error variant
  used only by the bundle; later steps remove the remaining items when the corpus stops calling
  them. At step 2f, `deterministic_json` went there rather than into `v1_bundle.rs` because the
  corpus called it; PR #356 subsequently deleted it. The private `artifact` wrapper went with
  the bundle and has also been deleted.
- **D-3. `kani_obligations.rs`: where the shared items live.** The file does five jobs: the
  request and result vocabulary, the negotiation passes over a request's items, the scalar family,
  the V1 clause lowering the precondition and contract families share, and each family's
  renderer. The first form of this AD named four files (`negotiate`, `scalar`, `precondition`,
  `contract`) and no home for the items several families use. The split is by dependency, not by
  count, because the family files and `negotiate.rs` must not import each other (L-2): `Outcome`
  holds the lowered clause form and the lowered scalar form (`Lowered` and `LoweredScalar`), the
  family files build those forms, so if `Outcome` lived in a family the family files and
  `negotiate.rs` would form a cycle. `Outcome` itself is `negotiate.rs`'s; `outcome.rs` holds the
  vocabulary the families name. Three
  rules settle every item. (1) What the entry returns or takes, and so what every family names
  (`UnsupportedObligation`, `DerivedDomain`, `ObligationItem`, the dispositions, the limits), is a
  leaf, `outcome.rs`. (2) What reads the whole request is the entry's, in `negotiate.rs`: the
  classifiers (`classify`, `classify_clause`, `classify_node`, `classify_claim` and its guard
  `refuse_unknown_node_kind`), `assign_names`, `reject_duplicates_and_mixtures`,
  `resolve_assumptions` and `unify_subject_signatures`, and the clause renderer's dispatch
  `render`, which picks `precondition.rs` or `contract.rs` and so imports both, which `clause.rs`
  cannot. (3) What lowers or renders one item is its family's: the scalar family (including
  `derive_domain` and `unsatisfiable`, which only `classify_claim` and the scalar tests call, so
  they are not shared across families) in `scalar.rs`; the V1 clause lowering that precondition and
  contract both use (`lower_clause`, `ClauseOracle`, the subject ABI, slots, `call`,
  `contract_contexts`, `symbolic_arguments`) in `clause.rs`; `render_precondition` in
  `precondition.rs` and `render_contract` in `contract.rs`. `clause.rs` is justified by the AD
  itself: step 4c gives the precondition and contract families a V2 input and says the V1
  lowering takes `BoundClause`, so the shared V1 lowering is its own interim file. Step 4f
  deletes its V1-only contents and the V1 `precondition.rs` and `contract.rs` renderers, then
  step 4c supplies separate V2 lowering and rendering through `HarnessSpec`. The three items
  that `render_scalar` and `render` called at step 2f (`harness_path`, `record` and
  `artifact`) were placed in `record.rs`, below both files: in `negotiate.rs` they would be imported by
  `scalar.rs` against the order, and in `scalar.rs` they would be a helper of one family that the
  other's dispatch borrows. PR #356 deleted the `artifact` wrapper; current `record.rs` defines
  `harness_path` and `record`, and no `fn artifact(` remains in `src/`.
  `generate/mod.rs` holds declarations only.
- **D-4. `kani_execution.rs`.** Classification is `kani/classify.rs` (`KaniInconclusiveReason`,
  `KaniRunOutcome`, `ClassifiedRun`, `classify_kani_run`, `classify_report`, `classify_success`,
  `inconclusive`). `run/` holds five files: `tool.rs` (the backend and its location), `harness.rs`
  (the three-kind harness view), `launch.rs` (spawn, capture cap, timeout, process-group kill),
  `report_file.rs` (the unique report path, stale removal and bounded read, all of L-7) and
  `execute.rs` (the request, refusal and evidence types, `execute_kani_obligation`, the launch
  command, `launch_evidence` and the harness-in-crate file read). `classify` imports `output` and
  `identity`; `run` imports `classify`, `output`, `identity` and `abi`; `launch.rs` imports nothing
  of the crate. `read_file` stays in `execute.rs`, its one caller, though it returns
  `KaniToolError`.
- **D-5. `kani_transcript.rs`.** `output/report.rs` is everything but `counterexample_playback`
  and the four `PLAYBACK_*` constants, which are `output/playback.rs`, beside the scan half of D-1.
  The split follows what each reads: the report is JSON, the playback is console text.
- **D-6. The test back-edge, per test.** The AD said both that the edge `kani_transcript`'s
  tests have into `kani_execution` lives in `tests/it/` and that it moves to the classify side.
  It is the second, and no test goes to `tests/it/`: the edge needs no generator, it is a
  classification test, and `kani/classify.rs` may import `output`. The decision is per test, by
  what the test calls. A test that calls `classify_kani_run`, `classified`, `KaniRunOutcome` or
  `KaniInconclusiveReason`, or that uses the real-capture fixtures (`Capture`, `capture!`,
  `mutated`), moves to a `real_capture` test module in `kani/classify.rs`, which may import
  `output`; a test that needs only the report parse and no fixture moves to `output/report.rs`; the
  one playback test moves to `output/playback.rs`. The fixtures are `include_str!`d by a path
  relative to the file that holds the macro, so they change with the file: from
  `src/kani_transcript.rs` the path is `../tests/fixtures/kani-report/<name>.{json,stdout,exit}`;
  from `src/kani/classify.rs` it is `../../tests/fixtures/kani-report/<name>.{json,stdout,exit}`.
  Only `classify.rs` includes them. Three parse-only tests call `mutated`, which reads a fixture,
  so they go with the fixtures, not with `report.rs`:
  `tc_027_a_report_without_exactly_one_harness_is_refused`,
  `tc_027_an_unknown_line_is_none_and_a_non_numeric_line_is_refused` and
  `tc_027_an_unnamed_check_category_is_a_property`. `real_capture` thus holds 13 tests and 5
  helpers, `output/report.rs` 2 tests, `output/playback.rs` 1.
- **D-7. Test helpers shared by several new files.** `kani_execution`'s tests share helpers with each
  other across what become five files and `classify.rs`. A helper used by the tests of one new file
  stays in that file's test module. A helper used by the tests of more than one goes to
  `kani/test_support.rs`, declared `#[cfg(test)]` in `kani/mod.rs`, with its visibility widened to
  `pub(crate)`: `state_frame_harness`, `report`, `PASSED`, `COVER_OK` and `COVER_NO`.
  It imports `identity` and `abi` and no generator. The subsystem-independent
  `discover_scratch` allocator lives in `core/test_support.rs`, declared `#[cfg(test)]` in
  `core/mod.rs`; it imports only `std` and is called directly by tests across subsystems.
  `classify.rs` holds two test modules, `real_capture` (D-6) and `synthetic` (the four `kani_execution` classification tests
  with `classify`, `COVER_PLAYBACK` and `ASSERTION_PLAYBACK`), because both define a helper named
  `report` or `classify`/`classified` with a different signature; neither is renamed.
  `a_precondition_harness_with_no_checks_is_decided_by_its_cover_not_the_zero_checks_rule`
  calls `launch_evidence`, so it goes to the `execute.rs` tests, not to `classify.rs`, which may not
  import `run`.
- **D-8. Unsplit files.** `state_frame.rs` is `generate/frame.rs`; `bounded_kani_corpus.rs` is
  `generate/corpus/bounded_kani_corpus.rs`; the four thin files keep their names under
  `generate/lower/`, as the 2e directories kept theirs. The corpus is not split at 2f: its
  lowerer is retired at 4g and splitting 1,484 lines first only moves code that is about to
  change. `frame.rs` imports `MAX_OBLIGATION_UNWIND` from `outcome.rs`, not from the old crate-root
  path; the corpus imports `lower::*`, `census_validation` and `kani::census`. The inherent
  `impl StateComparison` in `state_frame.rs` is an impl for a type that lives in
  `kani/identity.rs`; it stays in `frame.rs`, unchanged, because moving it is a logic-free but
  non-verbatim edit and 4d reshapes the frame family anyway.

#### Interim exceptions

Each is a place where the target of this AD is not yet true, stated so that no step stops for it.

| Exception | Where | Removed by |
| --- | --- | --- |
| `validate_dependencies` and the diagnostic type it returns | `kani/generate/census_validation.rs` | 4g or the V2 census input; `deterministic_json` was already deleted by PR #356 |
| The corpus keeps its own template, with its cover after the assertion (FR-015-AC-55) | `kani/generate/corpus/bounded_kani_corpus.rs` | step 4g retires the corpus template; step 4h already moved collection rendering to `render.rs` |
| The remaining collection and graph finite lowerers | `kani/generate/lower/{bounded_collections,finite_reference_graphs}.rs` | IR-347 replaced the step-2f forwarders with CG-owned lowerings and request/result types; IR removes its former exports afterwards. FR-015-AC-109 has retired arithmetic; collection and graph remain until FR-015-AC-110 and FR-015-AC-111. |
| `generate_state_frame_obligations` is a second public entry beside `negotiate_kani_obligations` | `kani/generate/frame.rs` | step 4d |

#### Item tables

Visibility: "unchanged" widens nothing; "pub(super)" and "pub(crate)" name the form a private item
(or a private field, where the cell says fields) is widened to. A test row's visibility is "n/a".

**`kani.rs` (38 items).**

| Old items | Count | New file | Visibility | Note |
| --- | --- | --- | --- | --- |
| `KaniBindingRole`, `KaniPrimitiveType`, `impl KaniPrimitiveType`, `KaniIntegerBounds`, `KaniSolver`, `impl KaniSolver` | 6 | `kani/abi.rs` | unchanged | `pub` types and `pub(crate)` methods |
| `i64_literal`, `adapter_options`, `readable_component` | 3 | `kani/abi.rs` | unchanged | `pub(crate)` |
| `KaniErrorCode`, `impl KaniErrorCode`, `KaniDiagnostic` | 3 | `kani/generate/census_validation.rs` | unchanged | `pub`; `validate_dependencies` returns them (D-2) |
| `validate_dependencies` | 1 | `kani/generate/census_validation.rs` | unchanged | `pub(crate)`; the corpus calls it |
| `validate_plain_identity`, `validate_path`, `single_diagnostic` | 3 | `kani/generate/census_validation.rs` | pub(super) | the bundle's validation and rendering call them |
| `deterministic_json` | 1 | `kani/generate/census_validation.rs` | unchanged | Historical step-2f item; PR #356 later deleted it. |
| `KaniSubjectBinding`, `KaniRequest`, `ProofDependencyGraph`, `KaniArtifactBundle` | 4 | `kani/generate/v1_bundle.rs` | unchanged | `pub`; re-exported until 4f |
| `generate_kani_bundle` | 1 | `kani/generate/v1_bundle.rs` | unchanged | `pub` |
| `SubjectAbi`, `KaniSource`, `validate_request`, `derive_subject_abi`, `subject_binding`, `binding_matches_value_type`, `predicate_arguments`, `result_access`, `render_kani_source`, `render_framing`, `result_type`, `render_symbolic_arguments`, `render_result_bounds`, `map_clause_diagnostics`, `kani_symbol`, `artifact` | 16 | `kani/generate/v1_bundle.rs` | unchanged | private, used only inside the bundle |

Rows add to 6 + 3 + 3 + 1 + 3 + 1 + 4 + 1 + 16 = 38.

**`kani_obligations.rs` (70 production items, 12 test items).**

| Old items | Count | New file | Visibility | Note |
| --- | --- | --- | --- | --- |
| `MAX_OBLIGATION_ITEMS`, `MAX_OBLIGATION_UNWIND`, `ObligationItem`, `KaniObligationRequest`, `KaniObligationError`, `ObligationSubject`, `DerivedDomain`, `UnsupportedObligation`, `InvalidObligationItem`, `ObligationDisposition`, `ObligationRecord`, `KaniObligationOutcome`, `impl KaniObligationOutcome` | 13 | `kani/generate/outcome.rs` | unchanged | `pub`, re-exported by `lib.rs`; the vocabulary of the entry (D-3 rule 1) |
| `negotiate_kani_obligations` | 1 | `kani/generate/negotiate.rs` | unchanged | `pub`, the one entry |
| `validate_request`, `ItemState`, `ItemIdentity`, `Outcome`, `impl Outcome`, `supported_without_harness`, `NameKey`, `clause_key` | 8 | `kani/generate/negotiate.rs` | unchanged | private; the negotiation state |
| `classify`, `classify_clause`, `classify_node`, `refuse_unknown_node_kind`, `classify_claim` | 5 | `kani/generate/negotiate.rs` | unchanged | private; the classifiers map an item to an `Outcome` (rule 2). `classify_clause` is the V1 arm |
| `assign_names`, `named_oracle_source`, `reject_duplicates_and_mixtures`, `anchor_operation`, `resolve_assumptions`, `SubjectGroup`, `unify_subject_signatures` | 7 | `kani/generate/negotiate.rs` | unchanged | private; passes over every item of the request |
| `kind_name`, `render` | 2 | `kani/generate/negotiate.rs` | unchanged | private; `render` is the clause renderer's dispatch (rule 2); `kind_name` has `render` as its one caller |
| `harness_path`, `record`, `artifact` | 3 | `kani/generate/record.rs` | pub(super) | Historical step-2f allocation; PR #356 later deleted `artifact`, while `harness_path` and `record` remain. |
| `LoweredClause`, `ClauseOracle`, `Symbols` | 3 | `kani/generate/clause.rs` | pub(super), fields pub(super), except `ClauseOracle.parameters`, which stays private | the lowered V1 form; `negotiate`, `precondition` and `contract` read the fields |
| `Parameter` | 1 | `kani/generate/clause.rs` | unchanged | private; only `abi` and `call`, in `clause.rs`, read it, so a private field of private type compiles |
| `obligation_kind`, `lower_clause`, `clause_stem`, `symbols`, `contract_contexts`, `abi`, `call`, `symbolic_arguments` | 8 | `kani/generate/clause.rs` | pub(super) | called from `negotiate`, `precondition` and `contract` |
| `SlotContext`, `Abi`, `impl Abi` | 3 | `kani/generate/clause.rs` | pub(super), fields and `access` pub(super) | `negotiate` and `contract` read them |
| `oracle_function_symbol`, `slot` | 2 | `kani/generate/clause.rs` | unchanged | private, one file's helpers |
| `LoweredScalarClaim` | 1 | `kani/generate/scalar.rs` | pub(super), fields `node_id`, `operation_identity`, `module_symbol` and `harness_symbol` pub(super), the rest private | `negotiate`'s `Outcome::LoweredScalar` and `assign_names` read those four; widening `operation` would expose the private `ScalarOperation` (`private_interfaces`) |
| `scalar_stem`, `ScalarLoweringRefusal`, `lower_scalar_claim`, `derive_domain`, `unsatisfiable`, `render_scalar` | 6 | `kani/generate/scalar.rs` | pub(super) | `classify_claim`, `assign_names` and `negotiate` call them |
| `ScalarOperation`, `impl ScalarOperation`, `not_symbolic`, `count_bounds` | 4 | `kani/generate/scalar.rs` | unchanged | private to the scalar family |
| `render_precondition` | 1 | `kani/generate/precondition.rs` | pub(super) | called by `render` |
| `render_contract` | 1 | `kani/generate/contract.rs` | pub(super) | called by `render` |
| `CONTRACT_COVER` | 1 | `kani/generate/contract.rs` | unchanged | private; its one user is `render_contract` |
| Tests: `tc_025_every_clause_kind_maps_to_at_most_one_obligation_kind` | 1 | `clause.rs` tests | n/a | calls `obligation_kind` |
| Tests: `tc_025_derive_domain_reads_binding_shaped_range_members`, `tc_025_range_members_are_read_by_name_not_position`, `tc_025_inverted_ranges_are_unsatisfiable_and_ordered_ranges_are_not`, `tc_026_a_domain_outside_i64_is_a_typed_refusal_not_a_panic` | 4 | `scalar.rs` tests | n/a | call `derive_domain`, `unsatisfiable`, `lower_scalar_claim` |
| Tests: `render_probe_package`, `render_probe_clause`, `render_probe_request`, `render_probe_lowered`, `render_refuses_a_generated_source_over_the_byte_ceiling`, `render_refuses_a_generated_source_that_fails_to_parse`, `render_refuses_a_frame_as_not_a_clause_oracle` | 7 | `negotiate.rs` tests | n/a | call `classify` and `render`; they build a `BoundPackage` fixture, which `kani/` may name until 4f |

Rows add to 13 (`outcome.rs`) + 23 (`negotiate.rs`: 1 + 8 + 5 + 7 + 2) + 3 (`record.rs`) + 17
(`clause.rs`: 3 + 1 + 8 + 3 + 2) + 11 (`scalar.rs`: 1 + 6 + 4) + 1 (`precondition.rs`) + 2 (`contract.rs`) =
70 production items, and 1 + 4 + 7 = 12 tests.

**`kani_execution.rs` (46 production items, 37 test items).**

| Old items | Count | New file | Visibility | Note |
| --- | --- | --- | --- | --- |
| `KaniTool`, `KaniToolError`, `impl fmt::Display for KaniToolError`, `impl std::error::Error for KaniToolError`, `KaniInstallation`, `impl KaniInstallation` | 6 | `kani/run/tool.rs` | unchanged | `discover_from` stays private; its tests move with it |
| `KaniExecutableHarness`, `impl From<&KaniObligationHarness> for KaniExecutableHarness`, `impl From<&KaniScalarObligationHarness> for KaniExecutableHarness`, `impl From<&StateFrameHarness> for KaniExecutableHarness` | 4 | `kani/run/harness.rs` | unchanged | `pub` |
| `HarnessView`, `impl KaniExecutableHarness` (`view`) | 2 | `kani/run/harness.rs` | pub(super), fields and `view` pub(super) | `execute.rs` reads the view |
| `LaunchOutcome`, `run_launcher_with_timeout` | 2 | `kani/run/launch.rs` | unchanged | `pub` |
| `LAUNCHER_POLL_INTERVAL`, `CAPTURE_LIMIT`, `STOP_DRAIN_LIMIT`, `wait_until`, `spawn_capture`, `capture_tail`, `kill_process_tree` | 7 | `kani/run/launch.rs` | unchanged | private; the capture tests move with them |
| `REPORT_FILE_STEM`, `REPORT_SEQUENCE`, `REPORT_LIMIT` | 3 | `kani/run/report_file.rs` | unchanged | private |
| `fresh_report_path`, `remove_stale_report`, `read_report` | 3 | `kani/run/report_file.rs` | pub(super) | `execute.rs` calls them |
| `KaniExecutionRequest`, `KaniExecutionRefusal`, `impl fmt::Display for KaniExecutionRefusal`, `impl std::error::Error for KaniExecutionRefusal`, `impl From<KaniReportRefusal> for KaniExecutionRefusal`, `impl From<KaniToolError> for KaniExecutionRefusal`, `KaniExecutionEvidence` | 7 | `kani/run/execute.rs` | unchanged | `pub` |
| `execute_kani_obligation`, `kani_launch_command`, `launch_evidence` | 3 | `kani/run/execute.rs` | unchanged | `pub` |
| `launch_command`, `read_file` | 2 | `kani/run/execute.rs` | unchanged | private |
| `KaniInconclusiveReason`, `KaniRunOutcome`, `ClassifiedRun`, `classify_kani_run` | 4 | `kani/classify.rs` | unchanged | `pub` |
| `classify_report`, `classify_success`, `inconclusive` | 3 | `kani/classify.rs` | unchanged | private |
| Tests: `state_frame_harness`, `report`, `PASSED`, `COVER_OK`, `COVER_NO` | 5 | `kani/test_support.rs` | pub(crate) | shared by the tests of several Kani files (D-7) |
| Tests: `discover_scratch` | 1 | `core/test_support.rs` | pub(crate), cfg(test) | target/dead-PID scratch allocator shared across subsystems (D-7) |
| Tests: `COVER_PLAYBACK`, `ASSERTION_PLAYBACK`, `classify`, `tc_027_run_classification_never_defaults_to_verified`, `a_report_with_no_successful_check_is_inconclusive_not_verified_even_with_every_cover_satisfied`, `tc_027_an_exhausted_unwind_bound_is_inconclusive_not_falsified`, `tc_027_an_unreadable_or_missing_report_is_refused_never_inconclusive` | 7 | `classify.rs` tests, `synthetic` module | n/a | call `classify_kani_run` only |
| Tests: `tc_027_a_state_frame_harness_reports_the_kind_of_what_it_proves` | 1 | `harness.rs` tests | n/a | calls `view` |
| Tests: `tc_027_the_launcher_resolves_through_cargo_home_then_path` | 1 | `tool.rs` tests | n/a | calls `discover_from` |
| Tests: `tc_027_the_report_is_read_bounded_and_refused_not_truncated` | 1 | `report_file.rs` tests | n/a | calls `read_report`, `remove_stale_report` |
| Tests: `a_precondition_harness_with_no_checks_is_decided_by_its_cover_not_the_zero_checks_rule`, `run_stand_in`, `run_stand_in_into`, `tc_027_execution_reads_only_the_report_its_own_run_exported`, `tc_027_the_launch_exports_the_report_after_the_harness_options`, `tc_027_concurrent_runs_in_one_target_directory_keep_their_own_reports`, `a_timed_out_launch_carries_no_exit_code_into_the_evidence` | 7 | `execute.rs` tests | n/a | call `launch_evidence`, `execute_kani_obligation`, `kani_launch_command` |
| Tests: `a_run_exceeding_its_budget_kills_a_real_grandchild_not_only_the_direct_child`, `process_gone_within`, `GRANDCHILD_REAP_WAIT`, `GRANDCHILD_KILL_TIMEOUT_LADDER`, `a_process_orphaned_just_before_the_kill_does_not_block_this_calls_own_return`, `a_run_finishing_within_its_budget_reports_its_own_exit_status_and_output`, `a_stream_longer_than_the_capture_limit_keeps_only_its_tail`, `capture_within`, `a_capture_thread_told_to_stop_returns_what_is_already_in_the_pipe`, `a_capture_thread_blocked_on_an_open_idle_pipe_stops_when_the_flag_is_set`, `a_capture_thread_stops_reading_when_its_drain_limit_has_passed`, `a_capture_thread_stops_within_the_drain_limit_while_a_straggler_keeps_writing`, `a_launcher_printing_more_than_the_limit_completes_with_bounded_text`, `a_timeout_of_duration_max_never_elapses_and_does_not_panic` | 14 | `launch.rs` tests | n/a | call `run_launcher_with_timeout`, `capture_tail` |

Rows add to 6 + 4 + 2 + 2 + 7 + 3 + 3 + 7 + 3 + 2 + 4 + 3 = 46 production items, and
6 + 7 + 1 + 1 + 1 + 7 + 14 = 37 tests.

**`kani_transcript.rs` (31 production items, 21 test items).**

| Old items | Count | New file | Visibility | Note |
| --- | --- | --- | --- | --- |
| `SUPPORTED_REPORT_VERSION`, `COVER_CATEGORY`, `UNWIND_CATEGORY`, `UNKNOWN_LOCATION`, `RawCheck`, `RawLocation`, `RawHarness`, `RawReport`, `RawMetadata`, `RawResults` | 10 | `kani/output/report.rs` | unchanged | private |
| `KaniReportRefusal`, `impl fmt::Display for KaniReportRefusal`, `impl std::error::Error for KaniReportRefusal`, `KaniHarnessStatus`, `KaniCheckStatus`, `KaniCheckClass`, `OtherCheckClass`, `impl OtherCheckClass`, `impl From<String> for KaniCheckClass`, `impl From<KaniCheckClass> for String`, `KaniCheckLocation`, `KaniCheckResult`, `impl TryFrom<RawCheck> for KaniCheckResult`, `KaniHarnessReport`, `impl TryFrom<RawHarness> for KaniHarnessReport`, `impl KaniHarnessReport` | 16 | `kani/output/report.rs` | unchanged | `pub` or `pub(crate)` as today; `KaniHarnessReport`'s fields are already `pub(crate)` |
| `PLAYBACK_HEADER`, `PLAYBACK_FENCE`, `PLAYBACK_ENTRY_POINT`, `PLAYBACK_COVER_MARKER` | 4 | `kani/output/playback.rs` | unchanged | private |
| `counterexample_playback` | 1 | `kani/output/playback.rs` | unchanged | `pub(crate)`; `classify.rs` calls it (interim) |
| Tests: `Capture`, `capture` (the `macro_rules!`), `classified`, `report`, `mutated` | 5 | `classify.rs` tests, `real_capture` module | n/a | the fixtures and their helpers (D-6) |
| Tests: `tc_027_real_kani_success_with_a_satisfied_cover_is_verified`, `tc_027_real_kani_failure_carries_the_assertion_playback_not_the_cover_one`, `tc_027_real_kani_unwinding_failure_is_inconclusive_not_falsified`, `tc_027_real_kani_a_run_with_no_successful_check_is_a_vacuous_proof`, `tc_027_real_kani_partly_satisfied_covers_are_cover_unsatisfied`, `tc_027_real_kani_success_without_a_cover_is_inconclusive`, `tc_027_the_console_banner_never_decides_the_verdict`, `tc_027_a_report_that_changed_shape_is_refused_not_classified`, `tc_027_a_report_without_exactly_one_harness_is_refused`, `tc_027_a_success_report_listing_a_failed_check_is_refused_never_verified`, `tc_027_real_kani_the_per_check_view_carries_id_class_location_and_status`, `tc_027_an_unknown_line_is_none_and_a_non_numeric_line_is_refused`, `tc_027_an_unnamed_check_category_is_a_property` | 13 | `classify.rs` tests, `real_capture` module | n/a | each calls `classify_kani_run` or `classified`, or uses `mutated` or `capture!`; the last two are parse tests that call `mutated`; include path `../../tests/fixtures/kani-report/` |
| Tests: `tc_027_a_class_spelled_cover_or_unwind_is_never_other`, `tc_027_the_per_check_view_has_one_serialized_wire_shape` | 2 | `output/report.rs` tests | n/a | report types only, no fixture and no `mutated` |
| Tests: `tc_027_playback_scanning_returns_the_property_block_and_stops_at_an_unterminated_fence` | 1 | `output/playback.rs` tests | n/a | calls `counterexample_playback` |

Rows add to 10 + 16 + 4 + 1 = 31 production items, and 5 + 13 + 2 + 1 = 21 tests.

**`kani_witness_join.rs` (19 production items, 15 test items).**

| Old items | Count | New file | Step | Visibility | Note |
| --- | --- | --- | --- | --- | --- |
| `HARNESS_MARKER`, `CHECK_MARKER`, `CheckKind`, `check_clause`, `unescaped_quote`, `bracketed`, `concrete_entries` | 7 | `kani/output/playback.rs` | 2f | unchanged | private to the scan |
| `Playback` | 1 | `kani/output/playback.rs` | 2f | pub(crate), fields pub(crate) | the decode half reads `harness`, `check_text` and `entries` |
| `select_assertion_block`, `read_block` | 2 | `kani/output/playback.rs` | 2f | pub(crate) | `decode_falsification` and one test call them |
| `DecodeFailure`, `impl DecodeFailure` | 2 | `kani/output/playback.rs` | 2f | `DecodeFailure` unchanged (`pub`); `new` pub(crate) | D-1; the decode half builds it too |
| `WitnessSchemaError`, `argument_types`, `byte_width`, `decode_values`, `boolean_comment` | 5 | flat `kani_witness_join.rs`; `replay/witness.rs` | 2g | unchanged | private to the decode |
| `decode_falsification`, `first_out_of_domain` | 2 | flat `kani_witness_join.rs`; `replay/witness.rs` | 2g | unchanged | `pub`, and `pub(crate)` for `spine_replay` |
| Tests: `argument`, `argument_types_preserve_order_and_type`, `argument_types_refuse_a_non_argument_binding`, `synthetic_transcript`, `two_value_transcript`, `decode_falsification_refuses_arity_and_width_mismatches`, `decode_falsification_decodes_a_matching_transcript`, `decode_falsification_refuses_a_transcript_whose_harness_symbol_disagrees`, `decode_falsification_names_each_value_by_its_binding_position`, `first_out_of_domain_is_inclusive_at_both_bounds`, `decode_falsification_refuses_a_disagreeing_comment_and_an_invalid_boolean_byte`, `decode_falsification_selects_exactly_one_assertion_block`, `decode_falsification_reads_a_multi_line_check_text`, `decode_falsification_decodes_negative_and_extreme_integers`, `decode_falsification_refuses_each_malformed_transcript_by_code` | 15 | flat `kani_witness_join.rs`; `replay/witness.rs` | 2g | n/a | all exercise `decode_falsification` |

Rows add to 7 + 1 + 2 + 2 + 5 + 2 = 19 production items, and 15 tests. The `pub use` line for
`decode_falsification` and `DecodeFailure` in `lib.rs` splits into two at 2f, one per module.

**Files moved whole.** Each file moves to its destination with every item, test items included,
assigned to that one file. The names are the full item list.

- `state_frame.rs` to `kani/generate/frame.rs` (36 production items, 2 tests; visibility unchanged).
  Production: `LOWERING_WORK_LIMIT`, `STATE_FRAME_LOWERING_TAGS`, `StateFrameRequest`,
  `StateFrameObligations`, `impl StateComparison`, `Side`, `UnsupportedFrameEffect`,
  `StateFrameRefusal`, `impl std::fmt::Display for StateFrameRefusal`,
  `impl std::error::Error for StateFrameRefusal`, `generate_state_frame_obligations`,
  `validate_request`, `is_identifier`, `short`, `lower_clause`, `Graph`, `impl Graph`, `Located`,
  `node_id`, `application`, `ClauseShape`, `Condition`, `impl ClauseShape`, `Observation`,
  `read_scope`, `integer_range`, `state_domains`, `render`, `RecordView`, `Abi`, `symbolic_state`,
  `assertion_message`, `HARNESS`, `Postcondition`, `postcondition_body`, `frame_body`. Tests: `scope`,
  `tc_025_an_operation_name_with_braces_cannot_break_an_assertion`.
- `bounded_kani_corpus.rs` to `kani/generate/corpus/bounded_kani_corpus.rs` (22 production items,
  31 tests; visibility unchanged). Production: `CORPUS_PROOF_GRAPH_SCHEMA`, `BoundedCorpusFamily`,
  `impl BoundedCorpusFamily`, `BoundedCorpusRequest`, `impl BoundedCorpusRequest`,
  `BoundedCorpusArtifacts`, `CorpusProofDependencyGraph`, `EmittedCorpusIdentities`,
  `impl EmittedCorpusIdentities`, `CaseIdentity`, `RequestIdentity`, `QueryKindIdentity`,
  `impl From<&BoundedCorpusRequest> for RequestIdentity`, `InputIdentity`,
  `impl From<&FiniteInput> for InputIdentity`, `impl CaseIdentity`, `BoundedCorpusCase`,
  `generate_bounded_kani_corpus_case`, `checked_method`, `render_arithmetic_oracle`,
  `render_graph_oracle`, `render_artifacts`. Tests: `InputEdit`, `Fixture`, `fixture`,
  `fixture_with`, `arithmetic`,
  `tc_023_generates_deterministic_complete_artifacts_for_every_supported_family`,
  `tc_023_declared_required_dependency_appears_in_the_graph`,
  `tc_023_missing_required_dependency_yields_incomplete_readiness`,
  `tc_023_duplicate_dependency_identity_is_refused_and_claims_no_identity`,
  `tc_023_assumed_dependency_kind_is_refused_and_claims_no_identity`,
  `tc_023_non_success_emits_no_partial_artifacts_or_boolean_claim`,
  `tc_023_unreachable_graph_request_classifies_as_false`,
  `tc_023_admitted_zero_arithmetic_is_a_proof_not_a_false_verdict`,
  `tc_023_provable_arithmetic_with_an_out_of_i64_range_operand_still_generates`,
  `tc_023_collection_oracle_evaluates_the_selected_ordered_population`, `case_name`, `emit`,
  `collection`, `tc_023_case_identity_is_independent_of_emission_order_and_run`,
  `tc_023_distinct_requests_get_distinct_names_paths_and_proof_symbols`,
  `tc_023_a_request_emitted_twice_is_refused_as_an_identity_collision`, `identity_of`,
  `assert_each_variation_changes_identity`, `checked`, `reach`,
  `tc_023_every_arithmetic_request_field_changes_the_identity`,
  `tc_023_every_graph_request_field_changes_the_identity`,
  `tc_023_every_collection_request_field_changes_the_identity`,
  `tc_023_every_input_and_profile_field_changes_the_identity`,
  `tc_023_identity_is_canonical_over_the_input_population_order`, `proof_symbol`.
- `bounded_kani_profile.rs` to `kani/generate/lower/bounded_kani_profile.rs` (3 production, 5
  tests). Production: `BoundedKaniProfile`, `impl BoundedKaniProfile`,
  `classify_bounded_kani_profile`. Tests: `profile`, `entry`, `superset_matrix`,
  `tc_023_census_reports_every_construct_including_ones_after_an_early_refusal`,
  `tc_023_missing_construct_is_rejected_with_kani_capability_missing`.
- `bounded_collections.rs` to `kani/generate/lower/bounded_collections.rs` (1 production, 2
  tests; historical step-2f inventory, live only until FR-015-AC-110).
  Production: `prepare_bounded_collection_query`. Tests: `fixture`,
  `tc_023_collection_order_duplicates_and_bounds_remain_exact`.
- At step 2f, `definedness_arithmetic.rs` moved to
  `kani/generate/lower/definedness_arithmetic.rs` (1 production, 2 tests); FR-015-AC-109 later
  retired this file and its tests. The historical production item was `prepare_checked_arithmetic`; tests:
  `tc_023_division_by_zero_remains_a_typed_refusal`,
  `tc_023_checked_domain_admits_exact_values_and_refuses_outside_results`.
- `finite_reference_graphs.rs` to `kani/generate/lower/finite_reference_graphs.rs` (1 production,
  no tests; historical step-2f inventory, live only until FR-015-AC-111).
  Production: `prepare_finite_graph_reaches`.
- `kani_census.rs` to `kani/census.rs` (8 items): `ProofDependencyKind`, `ProofDependencyState`,
  `ProofReadiness`, `ProofDependencyRequest`, `ProofDependencyEdge`, `normalize_dependencies`,
  `dependency_readiness`, `dependency_site`.
- `kani_identity.rs` to `kani/identity.rs` (16 items): `ObligationKind`, `ObligationBinding`,
  `EmbeddedOracle`, `KaniObligationIdentity`, `KaniObligationHarness`, `ScalarObligationArgument`,
  `ScalarObligationIdentity`, `KaniScalarObligationHarness`, `impl KaniObligationIdentity`,
  `impl ScalarObligationIdentity`, `StateFrameHarness`, `StateComparison`, `StateFrameProperty`,
  `StateFieldDomain`, `StateFrameScope`, `StateFrameIdentity`.

**What a reviewer checks for 2f.** For each row, the item's text at its new path equals its text at
the old path, apart from `use` lines, paths and the visibility the row states
(`git diff --color-moved` shows it); the generated output of every existing test is unchanged and
`make test` passes with no test code under `tests/` edited, path-only updates to comments and to assertion or failure message strings aside (the root re-exports keep their names); the
six `mod.rs` files hold declarations only; none of `spec.rs`, `render.rs` or `terminal.rs` exists;
and each interim file carries a header naming the step that deletes it.

## Risks

- A rename-only step that also touches imports is large in line count. It is reviewable only if
  it carries no logic change, so each of 2c to 2g (and 2g-0) must be refused if it does. The
  definition moves of 2a, 2b and 2d-0 and the verbatim item moves of step 2f (the splits of
  `kani`, `kani_obligations`, `kani_execution`, `kani_transcript` and the scan half of
  `kani_witness_join`) are the only edits beyond renames and path fixes; they relocate items
  unchanged and carry no behaviour change, and each is refused if its generated output is not
  byte-identical. The one edit a 2f move may make to an item is the narrowest visibility
  widening its new file boundary requires, as the item map states per item.
- The layout test reads `use` lines and bare `crate::<Item>` paths in code, not the compiler's graph. A path in a macro, a
  `super::` import or an intra-doc link (comments are not read) would escape it. The measured edge list in this AD was made the same way
  and has the same blind spot.
- IR-489 authored the step 4c spec and IR-948 delivered V2 precondition/postcondition slices.
  V2 invariant still refuses and is open under IR-266.
  IR-917's remaining FSL-authored clause and mutation controls can slip without delaying step
  4f's deprecated V1 deletion; their FR-015 obligations remain open until evidence lands.
- FSL's exemplars formerly called `generate_kani_bundle`. Step 4f made that legacy call unavailable.
  The FSL owner must move the control to the supported entry and measure any missing V2 behavior.
  An external consumer gap is recorded with its owner; it does not keep the deprecated path alive.
- Step 1a is blocked in CG itself: until FSL moves `filament-canonical` from its tag to
  `branch = "main"` (waiting on the owner), CG's lock would hold two entries and `make deny` fails.
- Batching with per-harness ceilings (FR-028) needs a rule for the batch's wall clock. This AD
  puts batching in `run/`. FR-028-AC-12 states the rule (Kani's own per-harness timeout T per
  member so a slow member keeps the others' results, an outer bound of N times T for a wedged
  backend, batches formed only from harnesses with equal options and equal T, FR-017-AC-21) as a
  default the owner may change; FR-017-AC-22 and FR-017-AC-23 own the per-harness split and the
  refusals.
- Typed node access depends on what IR exposes. If IR's decoder lands later than `core/ir`, the
  member names are spelled in CG once, which is still fewer than today's 70 call sites plus string
  tags, but not zero duplication with IR.
- Uncovered here, each already a finding in the CG design audit (SR-645): the error envelope (23
  public error-like types), the `unreachable!` arms on RT enums (37 at the audit, converted by #232;
  the remaining arms are tracked by IR-352), release-build truncation in
  `generate_routed`, and test conventions. A layout does not fix them; IR-348 carries the rest.
  [FR-038](../core/functional/FR-038-typed-operator-catalog.md) owns the typed operator behavior;
  this AD assigns its internal location to the typed-node-access step. The V1 bound relation's
  independent host evaluator remains with `strategy/bound` until the V2 strategy gate below.
  The hand-built bounded corpus's `checked_method` is removed at step 4g rather than migrated
  into this enduring source; its proof controls are stated there.

### Decisions taken from the planner

The IR planner answered the questions this AD first raised. Each is now a decision, with its
source. The planner's answers and FSL's review of this PR are inputs the AD adopted after checking
what it could against the code; the checks are stated.

| Topic | Decision | Source |
| --- | --- | --- |
| Publication subsystem | Yes. FR-005 with TC-001, TC-002 and TC-007 moves to `publication`; no FR-005 exception. The move is migration step 7, and the spec.md registry note becomes obsolete when it lands. | IR planner, IR-344 |
| Corpus (step 4g readiness clarified) | The original QSL-353 trigger supplies emission-to-admission coverage, a prerequisite but not the V2 symbolic replacement. CG's hand-built package lowerer retires only when the three family rows are backed from FSL-emitted, IR-admitted packages through the one V2 generator, the collection and graph obligations meet FR-015-AC-96 to FR-015-AC-102, and the shared renderer and real-run verdict boundary of step 4g hold. The graph path remains conditional on Contract IR's typed finite model-object population input. CG obtains packages through FSL's facade on source, never from copied fixtures or package files. | Original decision: IR planner, IR-344, IR-453, QSL-353; readiness clarification: FR-015-AC-95 to FR-015-AC-102 |
| Proof-dependency graph | `ProofDependencyGraph`, the V1 bundle's output type, retired at step 4f with `generate_kani_bundle`. FR-015's optional declared census per supported V2 clause is implemented with the typed request and readiness types in `kani/census.rs`, not the V1 graph. Tagged tests back FR-015-AC-22/25/44/45 for typed refusals and normalized persisted identity/readiness/not_run on an admitted FSL precondition. Installed-Kani control and the other V2 clause-family obligations remain open. No criterion is deleted or rewritten. | IR-348 V1 retirement ruling; IR-1044 V2 census |
| `RUNTIME_REVISION` | Deleted, not spelled once. Checked: the constant is read by the three emitters' manifest templates (a `rev = "..."` on the runtime dependency) and by tests (failure messages and `manifest.contains`). Nothing else decides on it: no code compares it with the runtime CG itself builds against, and CG's own `Cargo.toml` names the runtime by branch with the lockfile recording the commit. The emitted manifest needs a runtime source, not a pin, so the template names it the way `Cargo.toml` does. The cost is that an emitted crate follows the runtime branch as CG does. I did not build an emitted crate to confirm. | IR planner, IR-344; FSL concurs; repository CLAUDE.md |
| PR 210 | Lands before the directory moves, only after this AD is approved, and with a local `make kani` transcript from its head. A precondition of migration step 2. | IR planner, IR-344 |
| V2 strategy criteria | FR-008 to FR-013 and NFR-004 over `CheckedPackageV2` are IR-364, IR team, ordered before step 6; the FR-002 and FR-004 V2 criteria are IR-815, also ordered before step 6; FR-005 is outside the IR-364 chain; its V2 input follows the open interface-001 direction and its FR-002 dependency follows IR-815. | IR planner, IR-344, IR-364 |
| Public entry and external consumers | Step 4f deleted `generate_kani_bundle`. Step 4e supplies the supported V2 public entry, and a FSL-owned follow-up moves FSL's filament-integration exemplars onto it. Each other former consumer is inventoried and routed to its repository owner; no compatibility entry remains in CG. | IR-348 immediate-deletion ruling |
| Package source for tests | After QSL-353 the corpus builds packages through FSL's facade (`call_site(...).package`, or source plus `fsl_replay`), and the arithmetic control (step 4a) is filament-integration's existing test, with a distinct CG-side control only if the facade allows it without copying fixtures. CG copies no FSL fixture and no FSL-emitted package file. | FSL review of this PR |
| Terminal map dependency | Step 5's reader and the C-09 map (`kani/terminal.rs`) depend on FSL's `Inconclusive(cause)` types, merged in 02530e7 (FSL has ruled, relayed on IR-465, vacuity stays `Proved{0}`, no `NonZero`; the tool pin is gone, #551), and on the terminal value also taking the replay settlement; the FR-029 map and the IR-outcome map (FR-030, `DeclineCode::Std001`, FSL #634) are built. | FSL review of this PR |
| Canonical content encoding and structural obligation identity | CG calls `filament-canonical` through `core::canonical` for content artifacts and their RFC 8785 digest preimages. `core/identity.rs` has no `ContentDigest` newtype. Replay carries the FSL producer-issued structural `ObligationIdentity` unchanged; CG encodes no obligation preimage. The `serde_json` `deterministic_json` copies were deleted. The former step 1a one-copy lock precondition is historical, not an active gate. | AD-002, AD-003; `src/core/canonical.rs`, `src/core/identity.rs`, `src/replay/obligation.rs` |

SuiteRegistry (SUR-001): moves to `spec/core/functional/suites.md` in step 7; ADR-0056 is not
amended (IR planner, IR-344). V2 census generation is implemented by IR-1044; remaining FSL-authored
V2 clause and mutation controls are tracked by IR-917.

### Not verified in this AD

- The step 4b contract (decisions H-1 to P-3) was written against `render_scalar` at `origin/main`
  0e0f92e by reading it; no build or test was run. That the port is byte-identical is a claim the
  differential test of P-3 checks; the shape of `ExprText` and the statement list is the code PR's to
  confirm by compiling, and a disagreement is fixed in this subsection, not worked around.
- The arithmetic control was not run, and FSL's tests were not read. Which generator they route
  through, and whether the control's clause is a contract-family clause or a scalar claim, is the
  planner's statement on IR-344 and was not determined here.
- The 70-call count and the import edges are greps over `src/`, not the compiler's output, and no
  build or test was run for this AD. The crate-root import count (12 files) is a grep over
  `use crate::` blocks, not the compiler's output.
- PR 210 was read as a description and file list, not built, when this AD was first written. It
  has since merged: its report parse is `kani_transcript` and its runner changes are in
  `kani_execution`, and the step 2f item map reads them there.
- The step 2f item map was read from `src/` at `origin/main` after step 2e, by item name and by
  reading call sites; no build or test was run for it. The visibilities, the one-caller claims and
  the acyclic file order inside `kani/generate/` are the coder's to confirm by compiling, and a
  disagreement is fixed in this AD, not worked around in the code.
- Whether IR exposes a typed body-term decoder today was not checked; IR's layout AD is a separate
  ticket. The IR-347 CG lowering move is implemented here; IR export removal and its `BoundPackage`
  retirement remain separate work. The C-09 terminal cases were checked against FSL's merged ADR-011 T-13; the closed-set
  rule for `ReplayRefused` is relayed.
- The `filament-canonical` API names (`to_vec`, `Limits`, `sha256`) and FSL's tag pin were
  relayed and were not checked. The former one-copy gate is retired under IR-1105.

## IR-364 V2 strategy replacement gate

The strategy replacement consumes IR FR-038-AC-202 through AC-209's public clause-context
comparison accessor (IR-703, implemented in Contract IR) over `CheckedPackageV2`, a checked clause id and an
authentic claim occurrence. Contract IR owns operand provenance, observation, identity and exact
i128 bounds. `strategy/bound` owns CG's narrower equal-domain i64 admission, constructive
population and census. `strategy/harness` owns campaign execution; `oracle` must add the
planned six-operator V2 comparison oracle for the selected claim or its typed refusal. The existing exact scalar generator
does not cover integer eq/ne. The selected claim is the admission unit even when a sibling
claim is refused; generated output remains atomic for the selected request. A real FSL-produced,
IR-admitted ConfigVersion direct Post/Pre comparison is required before claiming this code path.

The same code change that introduces the V2 public strategy entry removes the V1
`BoundPackage`/`ClauseRef` strategy entry and its V1-only harness reader. This gate does not delete
V1 readers in `evidence`, `oracle/boolean_v1.rs`, `oracle/bound_v1.rs` or Kani before their own
replacement gates. The caller-constraint `strategy/campaign.rs` is unaffected.
