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

The reusable equivalence-row identity is the checked operation and law,
covered typed domains, Exact production definition, emitted fragment and
recipe, and proof dependencies. Keep the checked artifact and its separately
attributed receipts with that row. Do not put arena-local `ProgramId`,
authored occurrence or order, or a staged-source digest in the reusable row
key. The concrete `PhysicalPlan` and launch record bind each admission and
use to the original `ProgramId`, current prepared program, positional law,
and ordered authored occurrences and sites, plus the actual staged source
digest. Measurements remain separate evidence and may key by the reusable
row and recipe.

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

### IR-1436 comparison by proof tuple

The four architecture gates are closed under their recorded dispositions.
The replacement tuples carry the ADR-005 targets and the phase estimates
above. The observed historical cases use different inputs, encodings or
measurement scopes. A comparison against a prediction requires the
matching tuple, phase and peak definition.

| Tuple and encoding change | Predicted peak for the replacement | Retained observations | Same-tuple prediction check |
| --- | ---: | --- | --- |
| IR-844 full-i64 three-charge schedule. Use checked bounded scalar work in the current Bounds and StorageBudget owner with the first typed stop preserved. | 4 GB scalar planning target | The monolithic solver reached 42 GB uncapped and died in propositional reduction under the 40 GiB scope. The later u64 units transition and occurrence/saturation proofs measured 1.18 GB and 0.69 GB under a 24 GiB scope. The split units proofs and adapter lemma carry the closed gate. | Unmeasured for the replacement schedule. |
| IR-241 bounded composite equality over the admitted declaration and operands. Admit the identity once and preserve the actual equality and stop observations. | 12 GB aggregate composite planning target | The fixed opaque-key candidate compiled in 26.68 s with 3.75 GiB max process RSS. The older full attempt failed a fixture initialization unwind check, and the fixed-key run produced no solver verdict. The bounded shadow and native refinement carry the closed gate. | Unmeasured for the production composite proof. |
| IR-1022 full `Int[0,1000]` postcondition, with a lossless width transformation and exact-999 playback. | 14 GB aggregate engineering target, with about 3 GB healthy and up to 12 GB solver work for adverse inputs | The original 16 GiB healthy run exhausted memory. The #800 thinner harness verified healthy in 44.6 s at 2.78 GB, with failing mutant playback at 999, 999 and 1000. The #805 two-phase run measured 2.80 GB healthy and up to 11.64 GB for the retained mutants. Both later records use 24 GiB cgroup leases. #800 includes Cargo compilation and #805 excludes compilation of the outer integration test binary. | Unmeasured at the current matching envelope and emitted source. |
| IR-1244 prepared-function compile without the symbolic retained reader. Preserve checked projection, result membership and typed refusal. | 4–10 GB compile planning range | The full Factory and retained-reader-plus-result-guard diagnostics both hit 17,179,869,184 B before the backend. S1's pre-decoded compile diagnostic reported `4.6G` and 90 s. Terra `r2572` later compiled in 355.424 s at 3,131,715,584 B peak PSS. A separate solver attempt, Terra `r2661`, timed out at 1,801.741 s and 7,335,997,440 B sampled PSS. | The compile observations use historical scopes and the solver attempt is a different phase. Current matching peak unmeasured. |

IR-1244 closed when the checked-rule route displaced the earlier
retained-reader Factory as the active proof entry. Its historical
compile and timeout observations remain relevant to reachability and
scope comparisons. [IR-1244 closure](https://linear.app/agent-ix/issue/IR-1244#comment-5981bdc6)

The IR-1436 research and subsequent #1041 delivery provide a separate
paired result for IR-948. The final reviewed head `902df5aa` verified
healthy and reached its cover (Titan `r20511`). The under-debit mutant
falsified and reproduced its decoded witness natively (Titan `r20515`).
The sampled product peaks were 117,239,808 B and 31,019,008 B. The
enclosing cgroup peaks were 8,608,862,208 B and 151,035,904 B. The first
scope includes compilation. Those distinct scopes should stay in the
record even for the same run.
[ADR-005 §10](https://github.com/agent-ix/filament-specification/blob/a40aadd025b6cd14fcf8d9b0776fa9d22f91a3fe/spec/decisions/ADR-005-kani-generation-ownership.md#10-qualification-scale-and-experiments)
[IR-1436 research](https://linear.app/agent-ix/issue/IR-1436#comment-76caa764)
[IR-1436 installed receipt](https://linear.app/agent-ix/issue/IR-1436#comment-f793c98a)

### IR-1436 X8 containment evidence

The Codegen draft still uses its in-tree runner. Contract IR has shared
scope and reservation controls, with Codegen adoption tracked separately.
X8 requires the scope to cover retained host allocation, the actual
checker, all children and teardown. The following receipts establish
individual controls with the indicated limits.

| X8 observation | Retained evidence | Remaining whole-proof evidence |
| --- | --- | --- |
| Scope readback and refused reservation | Codegen #1067 confirmed waiter membership and cap before granting execution. Titan `r20499` completed 50 real-systemd immediate launches. Its pre-grant refusal keeps `started=false`; Contract IR #1396 tested exact page-floor admission and logical reservation denial (central `4336`, Terra `r3765`). | Read controller limits and verify refusal under competition from retained allocation and a live child within the enclosing scope. |
| Forked workers and kill race | The launcher controls kill a real grandchild. The live OOM control prevents the parent success marker. The orphan race control stops its drains and uses explicit test cleanup for the escaped orphan. | Exercise a late fork under the hard scope with a process census or `populated 0` after teardown, while the first stop remains authoritative. |
| Retained host memory | Contract IR `ProofBudget` tests account for retained reservations alongside competing child reservations. The Linux launcher applies child `memory.max` and retains terminal OOM evidence. | Touch real host pages during concurrent execution. Capture controller `memory.peak` for that enclosing scope with its baseline and provenance. Sampled process-group RSS cannot establish this peak. |
| Checker inspection | FSL settlement inspects the Lean artifact on the host before launching the external checker under its evidence budget. | Include both the structural inspection and the actual external checker in the admitted whole-proof lease and measure their timeout, flood and memory stops. |
| Output flood | The current Codegen process-group flood control stops an over-limit launcher. The shared deterministic control retains output exhaustion when cleanup cannot be confirmed. | Run combined stdout/stderr flood with a descendant in the hard scope and check teardown and suppression of its success marker. |
| Timeout during witness | The Codegen two-phase witness control enforces the unchanged absolute deadline and rejects a late healthy report. IR-1436 `r20515` separately records ordinary native settlement. | Exercise the witness timeout with a live descendant under the shared hard scope and retain the terminal process census. |
| Allocation failure after admission | Codegen's native equality preparation can inject a real allocator failure and retain the preparation error. | Inject after a successful shared retained-memory reservation. Check the typed allocation stop, release of the lease, absence of any backend start and suppression of publication. |

The existing controls support these individual invariants. The shared
route still needs the combined live containment receipt before X8 is
qualified. In particular, the cgroup peak of an enclosing build lease can
include unrelated work in the same lease. It belongs to that lease's
record alongside any separately measured proof-scope peak.
[Codegen #1067 real-scope receipt](https://linear.app/agent-ix/issue/IR-1436#comment-8f3ee1dc)
[Contract IR shared process controls](https://github.com/agent-ix/filament-contract-ir/pull/1396)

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
