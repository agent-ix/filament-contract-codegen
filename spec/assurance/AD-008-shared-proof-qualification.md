---
id: AD-008
title: "Resource and agreement evidence for the shared proof route"
type: ArchitectureDescription
status: proposed
owner: filament-contract-codegen-maintainer
system: "Codegen agreement, proof preparation, tractability and retirement"
relationships:
  - target: ix://agent-ix/filament-contract-codegen/AD-003
    type: references
  - target: ix://agent-ix/filament-contract-codegen/AD-006
    type: references
  - target: ix://agent-ix/filament-contract-codegen/AD-007
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-056
    type: references
---
# AD-008 Resource and agreement evidence for the shared proof route

## System Boundary

Qualification starts with a strictly admitted checked occurrence and ends
with evidence about the operation and its production definition under the
selected representation. The same shared job, lowering and run path serves
every rule kind and shape. Codegen owns the link from the admitted operation
to its emitted fragment. Exact owns the production value semantics,
including intermediate results, definedness and applicable typed stops.
The runner owns the aggregate budget of 300 seconds and 16,000,000,000
bytes through child shutdown and any replay required for the verdict.

## Views

Agreement binds the emitted operator to its Exact definition.
Tractability binds observed resource use to the proof that produced it.

### Operation agreement

Each checked operation has one identity in the pinned catalog. Its
agreement record binds the applicable law or mode, ordered operands,
their complete domains, intermediate domains, representation, result
interval, typed refusal conditions, production definition and emitted
fragment. A row that admits plain machine code also binds checked
dependencies, revisions and negative controls. Qualification at a
primitive is combined with checked ingress and continuation evidence before
a caller uses the row. Public stop and observation behavior remains part
of the comparison where the operation exposes it.

At Codegen `47652cb2` the pinned Verification Contracts catalog
`e0ce4ffc` contains 198 operation identities, including 44 with explicit
law entries. The [machine agreement baseline](../../docs/qualification/ir1773-machine-agreement-baseline.md)
records the 18 legacy selectors and their catalog identities. Its
multiplication row admits i64 operands with an i64
product. The signed widening proof, ingress and continuation still need
one matching receipt before a caller can use a wider interval. The
guarded binary64 addition and multiplication experiments measured a
separate Verus bridge under explicit assumptions about native operators.
The production rows still require the Exact and emitted-fragment links.
See [binary64 receipts](../../docs/qualification/ir1773-verus-binary64.md).

### Resource observations and predictions

Compilation, symbolic execution, solver work, replay and teardown have
different costs. A memory observation refers to an exact artifact,
recipe, phase and scope. A timeout below the memory limit and a
compile-time memory kill keep distinct verdicts. Report a separate peak
for the whole child tree and retain its source.

| Case | Observed historical peak or stop | Encoding change and planning estimate |
| --- | --- | --- |
| IR-844, Meter charge schedule | The historical full-i64 symbolic schedule reached 42 GB in an uncapped solver run. Split shapes were killed around 16.1 GB and 12.7 million variables. | The current kernel uses Bounds and caller-owned StorageBudget. Qualify the actual owning body and first typed stop without reviving arbitrary-size charge accounting. Start with the shared 4 GB scalar target. This is a planning estimate for the new path. |
| IR-241, composite equality | Fixed admitted fixture identity removed a fixture SHA unwind failure. The changed fixture compiled at 3.75 GiB max process RSS, with the solver phase still unmeasured. | Admit the exact declaration and operands once, retain the real equality observation, and use a checked native occurrence count only for a qualified bounded domain. Use 12 GB as the aggregate composite target and retain the compile receipt as historical component evidence. |
| IR-1022, full `Int[0,1000]` checked clause | The original healthy run hit 16 GiB. A scratch variant reduced symbolic steps from about 1.97 million to 676 thousand, with 2.78 GB healthy and up to 11.8 GB on mutants under a different scope. | Preserve the full authored domain, sealed encoding and the independent compiled subject, including exact 999 playback. Use a qualified lossless width transformation at its checked boundary. Plan for about 3 GB healthy and 12 GB for solver work on adverse inputs, with up to 14 GB aggregate as the engineering target. The linked generated case still needs current observations. |
| IR-1244, retained reader and result guard | Both the full Factory and the reader-plus-result-guard diagnostic reached 17,179,869,184 B in compilation. Pretty-name maps were about 308 MB and 301 MB. No backend ran. | Perform strict admission and source binding once in preparation. Pass the admitted projection into the compiled proof with the real body, result membership and typed failure checks. Use 4–10 GB as the initial compile planning range. Measure a cold compile separately to locate remaining cost. |

Historical data sources are [IR-844](https://linear.app/agent-ix/issue/IR-844),
[IR-241](https://linear.app/agent-ix/issue/IR-241),
[IR-1022](https://linear.app/agent-ix/issue/IR-1022) and
[IR-1244](https://linear.app/agent-ix/issue/IR-1244).

## Decisions

Keep semantic agreement independent of measured cost. Use Exact for a
call outside a qualified machine row's complete domain, or return the
applicable named refusal when there is no lawful route for the request.
Kani checks finite Rust executions. Verus checks implementation
obligations that need deduction or cannot finish with bounded
execution. Lean model evidence continues through FSL's checked import
in `fsl-export/src/evidence/lean.rs`. It binds the admitted theorem to the
exact exported proposition and the checked import closure.

Keep the measured tractability table as data. Match receipts to their
actual shape, route, law, input and intermediate bounds, selected
occurrence, dependency closure and tool configuration. Keep negative
controls, covers and typed stops. Preserve FR-056's old
generator/kernel-version matching behavior for historical readers.
A new row requires fresh evidence against the applicable current recipe.
The running clause path admits an otherwise supported shape with no
applicable cost row. The decided scalar wrapper retains its separate
stale-evidence disposition under FR-056-AC-18.

The existing `TractabilityTable` matches any listed operation in a
clause at or above the recorded width on the measured integer route.
Keep that interpretation for legacy data. A measurement of a complete
prepared job identifies its ordered operations and their admitted
shapes together. Sharing one operation or bit width is insufficient
to apply that observation to a different job. Preserve the shape and
law of non-integer operands even when integer width is absent. A
measurement of a complete job also retains its tool and configuration,
resource limit, stopping phase and artifact identity.

### Retirement inventory

Each deletion requires the shared path to carry the same semantic
subject, retained reported evidence and dependency census. Fresh
emission binds its own bytes and invocation to the result.

| Existing paths | What the shared route must carry before deletion |
| --- | --- |
| `crates/kani-gen/src/kani/generate/corpus/bounded_kani_corpus.rs` and its `src/lib.rs` exports `generate_bounded_kani_corpus_case`, `BoundedCorpusExpectation` and `BoundedCorpusCase::replay_counterexample` | Replace the surviving hand-built graph route. Keep the executable oracle, finite strategy, Kani harness, FSL source and locked dependency, and proof-dependency graph in the common artifact lifecycle. The result comes from the invoked tool and its replay. Preserve reachable, unreachable, identity-collision, malformed-dependency and mutation controls. |
| `crates/replay/src/replay/function.rs` corpus-only `replay_bounded_corpus_case` and `compile_corpus_fsl_package` | The captured witness reaches the same checked source/function and original FSL dependency bytes through the shared replay, including refusal and stop controls. |
| `crates/kani-gen/src/kani/generate/scalar.rs` and `collection.rs` domain derivation and operation renderers | Replace only the duplicate routes. Keep checked scalar and linked collection subjects, independent mutation and nonvacuity controls, typed input/result bounds and native package observations. |
| `crates/kani-gen/src/kani/generate/float_scalar.rs` arithmetic capability table and `arithmetic_detail` | Replace identity-wide cost refusals with measured dispositions for the applicable width, rounding law, subject and proof configuration. Retain the historical 600-second observations. Backend arithmetic disagreement is checked separately from resource exhaustion. |
| `crates/kani-gen/src/kani/generate/shadow.rs` and `shadow/composite.rs`, `crates/replay/src/replay/composite_shadow_route.rs` and `composite_artifact.rs` | Carry declaration/operand identity, source bytes, actual positive checks and real falsification through the common route. Bind the separately observed native result, refusal or stop to the captured artifact. Keep optional occurrence counts as recorded and preserve FSL FR-358 precedence. |
| `proofs/agreement/tests/installed.rs` direct Kani invocation and old operator-selector paths | Route the exact matching proofs and independent mutants through the shared resource owner and validated operation row. Retain per-selector verdict, cover checks and scope through teardown. |

## Risks

- Reusing a proof over an interval that contains only the final
  result can omit an invalid intermediate. Verify ordered domain
  inclusion in the shared agreement record and preserve a failing
  boundary control.
- A qualified operator can still exceed the budget when compiled and
  composed with its consumer. Measure healthy and adverse cases through
  the actual route, and label engineering estimates separately.
- Retiring a generator before its replacement preserves the observed
  witness or the actual caller-owned stop loses evidence. Run the same
  positive and adverse subjects and authenticate the native observation
  against the shared artifact before deleting the old entry.
