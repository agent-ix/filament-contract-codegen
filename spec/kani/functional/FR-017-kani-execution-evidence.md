---
id: FR-017
title: "Run bounded Kani obligations, singly or in a batch, and retain their evidence"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/ADR-007
    type: references
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-035
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/interface-001
    type: implements
  - target: ix://agent-ix/filament-specification/FR-196
    type: references
---
# FR-017: Run bounded Kani obligations, singly or in a batch, and retain their evidence

The bounded execution contract in FR-014 also governs the native invocation
and its receipt. The request and receipt retain the exact eight `ValueLimits`
and the configured live storage maximum. The native invocation reports the
limits actually read from its `Bounds` and storage owner, together with its
typed outcome. The former cumulative counter and charge-sequence observations
are retired; they have no part in receipt admission. A limit, cancellation or
physical storage stop must retain its cause and the applicable size or byte
amounts and cannot serve as a successful proof verdict.

## Description

When a caller runs an FR-015, FR-022/FR-014 or FR-035 harness, the code generator shall invoke the
installed Kani backend and retain the backend's own reported outcome as typed
execution evidence. A caller may hand the generator several harnesses to run together
(FR-017-AC-21 to FR-017-AC-25); the generator then forms groups, runs each
group in one launcher process, and retains one evidence record per harness. Unless a
statement says "batch" or "group", it describes a run of one harness.

[FR-040](./FR-040-cancellation-producer.md) adds the one launcher-observed cancellation outcome:
the backend did not report a verdict for a run stopped by caller cancellation. Its typed source
comes from the live execution control, and its group refusal produces no member evidence.

Two words are used for two things below. A **batch** is the list of harnesses the caller hands to
the batch entry, one call. A **group** is the harnesses of one batch that share one launcher
process, so G groups are G processes; a group of one is a single run. A rule that says "the
batch" is about the call: a batch refusal (a member not in the crate or a collection-precondition artifact whose bound assertion or unique placement fails) refuses the call and starts
no process. A rule that says "the group" is about one process: a group refusal (an output stream
over its limit or unread, an outer bound that elapsed, a missing report after a clean exit, a
report that lacks, repeats or adds a harness, a playback for a non-member) refuses that group,
classifies none of its members and leaves every other group's result as it is. The generator
does not split or retry a refused group.

A run of one harness is two-phase (IR-1022): a proof phase under the identity's proof option
vector, then, only after a failed non-unwinding check, one witness phase under its witness option
vector (the rules after the verified, cover-unsatisfied and falsified rules in Behavior;
FR-017-AC-63). "The run" below is the two-phase run; a statement about "the proof phase" or "the
witness phase" is about that launch alone.

FR-060 contract-call abstraction uses a complete run-set entry in this existing
Kani execution subsystem (FR-017-AC-77), implemented beside
`execute_kani_obligations` in `kani/run/execute.rs`. The current per-harness
entry and its batch groups select harnesses with `--harness`; Kani 0.68 does not
verify function contracts for that selected-harness invocation, so those paths
cannot authorize a stub. The contract run-set entry invokes the complete
generated crate without `--harness`, `--exact` or another harness filter, using
the subsystem's existing version admission, bounded launch, cancellation,
capture, report parsing and per-member classification. It classifies the exact
producer-declared inventory only after all required contract and caller reports
are admitted. It does not change ordinary single-harness or batch behavior.

FR-015 and FR-035 emit harnesses and typed refusals and assert nothing about
whether one ever ran; this requirement owns the run and everything read back
from it. The FR-035 caller-ingress harness is a distinct executable kind, separate
from both checked-package harness kinds. Its evidence keeps the caller
Text-admission identity rather than claiming a checked node or contract role.

## Inputs

- One harness of any kind this requirement executes: an FR-015 contract
  harness (`KaniObligationHarness`, contract role in
  `ObligationKind`) or an FR-022/FR-014 exact-scalar harness
  (`KaniScalarObligationHarness`, no contract role), or the distinct FR-035
  caller Text-admission harness (no contract role, with a typed caller claim
  identity naming profile, bounds and finite payload class). Each identity
  carries the proof option vector and the witness option vector to invoke, the unwind bound and the solver. This
  requirement reads the same handful of facts from whichever one the caller
  hands it, through one borrowed view, rather than owning separate execution
  paths.
- For a batch, the list of such harnesses, each with the request fields below. The
  caller passes the list to the batch entry `execute_kani_obligations` in `kani/run/execute.rs`;
  that entry, not the caller, forms the groups.
- For FR-060 complete run-set mode, one producer-issued inventory of every
  generated Kani harness in the staged crate and every call-site occurrence
  affected by `stub_verified`, distinguishing contract proofs, caller harnesses
  and unrelated harnesses. It carries exact generated-contract identities,
  typed assumption-manifest entries, the checked source-package lock identity,
  the generated Cargo lock digest, and the resolved Rust target path, kind,
  target triple and instance. The inventory is bound to the staged crate bytes
  and one invocation identity.
- A Kani installation: the `cargo-kani` launcher to invoke. Before a proof starts, its version
  probe must report the Kani and CBMC releases in the shared executable policy
  `tools/kani-toolchain.mk`.
- For a paired routed-scalar proof/native run, the retained scalar harness, its complete routed
  oracle artifact package, the concrete integer operands in call order, and the request's
  `ScalarLimits`. The upstream caller supplies the limits it intends to use; the caller supplies no
  crate directory or native outcome for this operation.
- The harness identity's `ProofCeilings`: `wall_clock` bounds one harness's run and
  `memory_bytes` is its requested memory ceiling. The runner enforces the smaller of that value and
  the product-wide 16 GB maximum and records the applied ceiling (FR-028-AC-21).
  `KaniExecutionRequest` carries the harness, installation and crate/target directories;
  it has no separate timeout field. The launcher's stdout and stderr are each bounded
  to 8 MiB per harness, and a stream over that is refused, never truncated.
- The crate directory whose library source contains that harness's generated
  source byte for byte, and the Cargo target directory the run builds into.
- The home directory of the launcher's environment, `KaniExecutionRequest::home_directory`, an
  optional absolute path the caller supplies. The generator uses it for two things only: to redact
  the NoVerdict diagnostic excerpts, and as a grouping key, so requests that name different home
  directories are never grouped. The generator never reads it from the process environment, and
  when it is absent nothing is redacted as `<HOME>`.
- For concrete playback after a sealed proof, a `KaniExecutionRequest` holding
  a seal-validated V2 clause harness and a `KaniConcretePlayback` naming the
  exact libtest `module::function` path and
  providing the complete source of one appended `#[test]` function. The caller
  prepares its scratch crate; CG does not alter the generated proof source.

## Outputs

- Execution evidence naming the harness path, the exact invocation, and the
  backend-reported outcome. The obligation-kind field is the contract harness's
  role for a contract harness, and `None` for an exact-scalar or caller
  Text-admission harness, neither of which has a contract role. Caller
  Text-admission evidence carries its typed caller-ingress identity so it
  cannot be attributed to a checked-package scalar claim.
- For FR-060 complete run-set mode, one aggregate bound to the staged crate,
  invocation and exact producer-issued inventory. It retains one admitted
  backend outcome per harness in that inventory and associates each affected
  caller harness with every call-site occurrence and exact generated contract.
  It binds the contract proofs and callers to the same source-package lock,
  generated Cargo lock digest, Rust target and invocation. No partial
  per-member evidence from an incomplete or invalid inventory establishes
  caller `Verified`.
- For a `NoVerdict` run only, a diagnostic record in that evidence: a typed failure phase and a
  bounded, redacted tail excerpt of each of the launcher's stdout and stderr (see NoVerdict
  diagnostics below).
- For a `FailedWithoutCounterexample` run whose report states an exit status for the harness, the
  typed cause that exit status names; and, when that cause is a CBMC failure rather than a failed
  property, the same diagnostic record (see CBMC failure cause below).
- A typed refusal, and no run, when the launcher is absent or when the crate
  does not contain the harness.
- When the installation has an optional launch observer, a synchronous borrowed view of each
  actual proof or witness launch before classification: the original separate bounded streams,
  original bounded report read result, phase, arguments, selected members, launcher and execution
  directories, applied ceilings and observed memory. This view is not a backend verdict or a
  second wire format. Observer failure is a typed persistence refusal and yields no classified
  result for that launch.
- For concrete playback only, a `KaniConcretePlaybackOutcome` describing a
  bounded native test process (`Completed` with success flag, optional exit code,
  bounded complete stdout/stderr and the peak memory where the environment provides one;
  `TimedOut { memory }` or `Cancelled { source, memory }`), or a
  typed `KaniExecutionRefusal`. This outcome is not Kani proof evidence and
  confers no `Verified` or `Falsified` classification.
- For a paired routed-scalar run, an opaque receipt containing the captured staged path/byte set, the retained scalar identity, the ordered concrete operands and exact `ScalarLimits`
  supplied to and used by the native invocation,
  verified Kani execution evidence, and the actual typed outcome returned by invoking the
  staged oracle, or a typed failure with no receipt.

## Behavior

- If the launcher is absent, then the generator shall refuse with a typed
  reason naming its path, and shall run nothing.
- When a caller requests a paired routed-scalar proof/native receipt, the runner shall bind the
  retained scalar harness to its complete generated oracle package and validate the selected
  public oracle, its arity and argument order, the concrete operands against their retained
  ranges before starting either child process. It shall pass the request's exact `ScalarLimits` to
  `KaniScalarNativeRequest`, initialize the native meter from those values, and return those same
  values in the receipt.
- The scalar runner shall stage one private snapshot containing the complete routed package, the
  retained scalar harness, the canonical native invocation adapter, a private observer companion
  manifest, and independently generated production and companion dependency locks.
- The scalar runner shall capture and compare the exact paths and bytes of every staged execution
  input: the complete generated package, retained harness, native invocation adapter, observer
  manifest and both independently resolved dependency locks.
- The scalar receipt shall retain the selected scalar identity, oracle symbol, ordered concrete
  operands and the exact request `ScalarLimits` used by the native meter.
- While either child executes, the runner shall prevent that child from modifying the staged source
  tree.
- When the runner constructs a receipt, it shall verify that the staged tree has its expected path
  set and contents and that all execution-relevant staged paths and bytes still match the measured
  staged path and byte set; a changed, replaced or additional staged file shall produce a typed
  failure and no receipt.
- The runner shall execute Kani against the staged harness.
- The runner shall invoke the public oracle from that same staged library source at the retained
  ordered operands with a meter initialized from the exact `ScalarLimits` supplied in
  `KaniScalarNativeRequest`.
- The runner shall take the native outcome from the runtime invocation's typed result, never infer
  it from the Kani verdict or caller-supplied text.
- When Kani reports `Verified`, the staged native call produces one supported typed runtime
  outcome, and the measured snapshot remains unchanged, the runner shall return a receipt.
- If proof execution is failed or inconclusive, native launch or decoding fails, or the snapshot
  changes, then the runner shall return a typed failure with no receipt.
- The public receipt shall expose read-only access to its measured identity, scalar identity,
  ordered operands, exact supplied and meter-used limits, Kani evidence and actual typed native
  outcome, and shall have
  no caller-accessible constructor, deserializer or setters for its identity or native outcome.
- The CG runner shall attest which `ScalarLimits` it received and used.
- The codegen crate root SHALL publicly re-export the exact
  `filament_exact::ScalarLimits` type of
  `KaniScalarNativeRequest::scalar_limits`, with no wrapper, constructor or default. This is the
  owning kernel type ([FSL ADR-013](ix://agent-ix/filament-spec-language/ADR-013), O-13/O-21),
  preserving the public CG name and direct type identity. Its adoption and the AC-51 consumer
  check remain Planned with the IR-17 implementation; this specification does not claim current
  main already delivers that migration.
- The CG runner shall make no claim that its supplied limits are the limits retained by the
  upstream scalar-generation context.
- The IR-773 driver shall retain the original scalar-generation `ScalarLimits` and pass that value
  to CG.
- When it evaluates a receipt for acceptance, the IR-773 driver shall compare both its request and
  the returned receipt against its retained original limits. This provenance check belongs to the
  driver, not CG.
- When either value differs from the driver's retained original limits, the IR-773 driver shall
  detect the mismatch locally, refuse receipt acceptance and skip all FSL evaluation stages.
- When IR-773 has no defined typed outcome for this mismatch, its owner shall specify and plan one
  before implementing the consumer check; CG defines no typed outcome for this mismatch.
- If the crate's library source does not contain the harness's generated source
  byte for byte, then the generator shall refuse, because evidence about a
  harness the crate does not contain is evidence about nothing.
- If a concrete-playback request carries a harness other than a seal-validated
  V2 clause harness, then CG shall refuse before backend launch as
  `ConcretePlaybackUnsupportedHarness` naming its path.
- If a V2 clause playback request has invalid generated-harness provenance,
  then CG shall refuse before backend launch as `HarnessProvenanceMismatch`.
- If a V2 clause playback request has an appended test whose exact
  module/function name or source shape is invalid, whose insertion is absent
  or duplicated, or whose removal does not restore the full unique sealed rust artifact
  bytes, then CG shall refuse before backend launch as
  `ConcretePlaybackSourceMismatch`. The test's one exact appended byte span
  sits inside the generated module immediately before its closing brace, but
  outside the proof function; removing it restores the artifact's header,
  oracle source and generated module byte for byte. An absent or unreadable
  `src/lib.rs` has the same typed refusal.
- When the playback source is admitted, CG shall invoke the installed Kani
  launcher's concrete-playback path with an exact test selection under the
  harness identity's wall-clock and memory ceilings, cancellation handle,
  bounded output capture and owned process-tree teardown. CG shall carry the
  proof compilation's `-Z function-contracts` option into playback: the Kani
  [concrete playback guide](https://model-checking.github.io/kani/reference/experimental/concrete-playback.html)
  requires extra verification compilation options during playback, and this
  harness's proof options always contain that flag. The returned native
  process outcome shall not be classified through Kani's proof report.
- If a concrete-playback process exits successfully without stdout reporting
  the requested exact test as its one passing test, then CG shall refuse with
  `ConcretePlaybackTestNotObserved`; a successful exit after zero matching
  tests shall never be evidence that the playback assertion passed.
- The generator shall classify a run as verified only when the process exited
  successfully, the backend's exported report states success, and the report lists at
  least one cover property and every one is satisfied. A run is never defaulted to verified:
  a harness this generator did not observe verifying is not verified.
- If the backend reported success but its covers are not all satisfied, then
  the generator shall classify the run as cover-unsatisfied with the satisfied
  and total counts, because the FR-015 covers are what separate a proof from a
  vacuous run.
- The generator shall run one harness in two phases (IR-1022, decision D1 of IR-1436). The proof
  phase launches the harness identity's proof option vector: the function-contracts option, the
  exact fully qualified harness, `--exact`, the explicit unwind, the explicit solver and
  `--output-format regular`, with neither `-Z concrete-playback` nor `--concrete-playback` and with
  no option enabling stubbing (FR-015-AC-9), so the backend keeps CBMC's `--slice-formula`. The
  witness phase launches the same harness once with the identity's witness option vector, which is
  the proof option vector with `-Z concrete-playback` inserted immediately before `--harness` and
  `--concrete-playback print` appended last; for equal inputs it is byte-equal to the vector
  `adapter_options` emits before IR-1022.
- When the proof phase reported a failed property check that is not an unwinding assertion and no
  failed unwinding assertion, the generator shall launch the witness phase under the identity's
  same `ProofCeilings`, crate directory, target directory and installation, and shall classify the
  run only after the witness phase has concluded.
- If the proof phase reported success (verified, cover-unsatisfied, vacuous or without a cover
  summary), any failed unwinding assertion (alone or beside a failed non-unwinding check), a
  failure listing no failed check, no report after an unsuccessful exit, or a timeout or
  cancellation, then the generator shall classify the run, without launching the witness phase,
  exactly as the proof phase alone classifies it: unwinding failure takes precedence over a
  non-unwinding failure, as it does for a single phase today, giving `UnwindBoundExhausted`; a
  failure listing no failed check gives `FailedWithoutCounterexample`. A report refused under
  FR-017-AC-18 refuses the run with no witness launch.
- The generator shall hold each launched phase to the identity's wall-clock ceiling separately
  (FR-028), recording the ceilings declared for each launch in that phase's evidence and raising
  neither ceiling for the witness phase, so a two-phase run may take up to twice the wall-clock
  ceiling end to end. Each launch enforces `min(identity memory ceiling, 16 GB)` on its process
  group (FR-028-AC-21). The launched cgroup confirms `memory.oom.group=1`, so a memory overrun
  kills the tool and every descendant in that scope; a tool that ends with an exit code did not
  complete after a memory-group OOM. If the tool ends by signal, the runner classifies memory
  exhaustion only when systemd reports `Result=oom-kill` or an observed scope OOM-kill counter is
  positive. Otherwise, where the teardown is confirmed, the run is `Inconclusive` with `NoVerdict`
  (FR-028-AC-25) unless the tool exported a report first, which classifies it; where it is not, the
  run is refused as a memory observation failure.
- If the witness phase's failed non-unwinding checks, taken as (class, source location) pairs,
  equal the proof phase's failed non-unwinding checks and Kani printed a counterexample block
  headed for the harness path, then the generator shall classify the run as falsified and retain
  that block verbatim as the counterexample: the first counterexample block headed for the path,
  which Kani prints for the check it lists first. The report names no check on a playback block, so
  equality of the two phases' failed sets is what binds the playback to the checks the proof phase
  reported. A playback printed for a satisfied cover witnesses reachability and shall never be
  taken as a counterexample, and the proof phase's failure alone is never a falsification.
- If the witness phase reported success (verified, cover-unsatisfied, vacuous or without a cover
  summary), a failed unwinding assertion, or failed non-unwinding checks whose (class, location)
  set is not equal to the proof phase's (fewer, more, the same location in another class, or the
  same class at another location), then the generator shall classify the run as inconclusive with
  the reason `WitnessDisagreed` (serialized `witness_disagreed`, a new variant of
  `KaniInconclusiveReason` distinct from every existing reason), retaining no playback as a
  counterexample.
- If the witness phase's failed non-unwinding checks equal the proof phase's and Kani printed no
  counterexample block headed for the harness path, then the generator shall classify the run as
  inconclusive with the existing `FailedWithoutCounterexample` reason.
- If the witness phase stops on its wall-clock ceiling, then the generator shall classify the run as
  inconclusive with `TimedOut`, raising no ceiling and retrying nothing. If the witness phase's
  report states the `out_of_memory` exit status, then the generator shall classify the run by the
  failure-cause rule (FR-028-AC-25). If the witness phase exits unsuccessfully with no report, then the
  generator shall classify the run as inconclusive with `NoVerdict`. If the witness phase is
  cancelled, then the generator shall classify the run as `Cancelled` under FR-040.
- If the witness launch is refused, or its report is refused under FR-017-AC-18, then the generator shall
  refuse the run with a new `KaniExecutionRefusal::WitnessPhaseRefused`, which carries the
  refusal of the witness launch or report and the proof phase's evidence, and never classify the
  run from the proof phase. The refusal's FR-017-AC-42 class is `EnvironmentFault`, as for every
  nested refusal not listed as `CompletionRefusal` there. Its `code()` is the stable code of the
  refusal it carries (`kani_output_over_limit` or `kani_output_unread`), or none, so wrapping loses
  no code.
- Where a batch member's proof entry lists a failed non-unwinding check and no failed unwinding
  assertion, the generator shall hold that member unclassified, group the held members by equal
  witness option vector and equal identity `ProofCeilings` under FR-017-AC-21 and launch each
  witness group once (a group of one is a single witness run), while every member the proof entry
  classifies keeps that result. A refused witness group classifies none of its held members and
  leaves the proof-classified members unchanged; a witness group is not a retry of a refused proof
  group. A witness group may hold members of several proof groups, so the batch result gains one
  `KaniGroupRun` per witness group (request positions of its held members, and all their evidence
  or one refusal), while each proof group's `KaniGroupRun` lists only the members the proof entry
  classified. A refused witness group's refusal is `KaniExecutionRefusal::WitnessPhaseRefused`
  wrapping the group refusal (for example `BatchTimedOut`) together with each held member's
  proof evidence in member order, so no proof evidence is dropped; the refusal reaches its held
  members' slots only. A proof-phase member is never classified as lacking a counterexample, because the proof
  vector prints no playback.
- Where an exhaustive concrete enumeration stands in for a symbolic proof run over a finite domain (IR-1022,
  FR-015-AC-132), the enumeration control shall record `evidence_kind` `exhaustive_concrete_enumeration`,
  `symbolic_proof` `false`, the domain, `domain_size`, whether the visited sequence is exactly the domain in
  ascending order, `checked`, `passed` and `failing_inputs` (FR-017-AC-64).
- Where an exhaustive concrete enumeration stands in for a symbolic proof run, the enumeration control shall construct no `KaniRunOutcome` and no terminal value.
- Where an exhaustive concrete enumeration stands in for a symbolic proof run, the enumeration control shall print a record containing none of the tokens listed in FR-017-AC-64.
- If the process exited successfully and the backend reported success with zero successful
  checks, then the generator shall classify the run as inconclusive with the vacuous-proof reason;
  for a non-collection precondition harness, which has no assertion, the generator shall
  instead classify the run by its cover summary alone, as verified, cover-unsatisfied or
  inconclusive under the cover rules above. A collection precondition is identified by its
  typed V2 clause identity's precondition kind and admitted collection-quantifier marker,
  even if its generated assertion is missing. Its identity retains the unique
  artifact-relative line of the FR-015-AC-99 Boolean-completion assertion.
  The shared admission used by the single-run, library-target and batch entries validates the
  sealed harness first (`HarnessProvenanceMismatch` on failure), then requires at least one
  byte-identical artifact occurrence (`HarnessNotInCrate` when absent), then checks the bound
  exact assertion at that line and requires exactly one occurrence for a collection precondition
  (`BoundTotalityAssertionMismatch` when the bound assertion is inconsistent or placement is
  ambiguous). In a batch, any of these is a whole-call refusal before a process starts.
  The launcher converts that artifact-relative line to the `src/lib.rs` line by counting the
  preceding crate-source lines. A satisfied cover classifies as verified only when a successful
  report check has class `assertion` and location `{ file: src/lib.rs, line: converted_line }`.
  A report with only an unrelated successful check is inconclusive, not verified.
- The generator shall append `-Z`, `unstable-options`, `--export-json` and a report path, in that
  exact order, after the launched phase's unchanged identity option vector. The path is in the
  request's target directory and unique to the launch (the process id and a per-process sequence),
  so launches sharing a directory never share a file. Evidence records these actual argument bytes.
  All other argument bytes, stdin, environment and cwd remain unchanged.
- When a launch starts, the generator shall remove any file left under that launch's own report
  name, so a run that exports nothing is never read as an earlier one.
- The generator shall never touch another launch's report file.
- The generator shall read the exported report to at most 16 MiB and, if the file is larger, refuse
  it with the typed `TooLarge` report refusal rather than truncate it, because a truncated report is
  not a verdict. A report that was never written is a run that exported none: a successful exit
  refuses as a missing report and an unsuccessful exit is `NoVerdict`.
- When an independently established memory or deadline stop and a partial or malformed report meet,
  the generator shall keep the existing single-run resource outcome and the existing whole-batch
  resource or deadline refusal with no member classified.
- The generator shall run the launcher as the leader of its own process group and, when the run
  does not conclude within the timeout, kill that group, so that the solver and every other
  process the launcher started in it are killed with it. A descendant that leaves the group
  (`setsid`, `setpgid`) is not reached; that is an accepted cost (ADR-007).
- The generator shall read the launcher's stdout and stderr to their end or until the launcher has
  ended, and return within the timeout plus a small fixed constant even when a process that left
  the group still holds a pipe open.
- If either stream carries more than 8 MiB times the number of harnesses the process runs (one for
  a single run), then the generator shall stop the run, kill the launcher's process group and
  refuse with the stable code `kani_output_over_limit`, naming the stream, the limit and the
  harness count. It shall retain no text and classify no outcome, because a silently truncated
  stream is evidence the generator cannot vouch for; a stream of exactly the limit is retained
  whole. The batch limit is the same per-harness bound applied to each member, so it is not a
  raised limit; the group is refused, not split or retried.
- If a thread reading the launcher's stdout or stderr panics, or a poll or read on the stream
  fails, then the generator shall refuse with the stable code `kani_output_unread` and classify no
  outcome, because an unread stream is not an empty one.
- The generator shall leave no process the launcher started in its process group running when a
  run concludes, whether it timed out or the launcher exited on its own. Processes outside the group
  are out of this statement.
- The generator shall start the launcher in a process group of its own, never in the caller's group,
  using only process-group and wall-clock facilities that Linux and macOS both provide
  (FR-017-AC-65; IR-1510, ADR-007). This refines the leader statement above.
- When the wall-clock timeout elapses, the generator shall return within the timeout plus the
  return allowance of FR-017-AC-66 (1 second) with the launcher's whole process group killed,
  descendants included (FR-017-AC-66; IR-1510, ADR-007).
- When the generator kills the launcher's process group, it shall do so before it reaps the
  launcher, so that the group id is still reserved by the unreaped launcher and cannot belong to an
  unrelated group (FR-017-AC-68; IR-1510, ADR-007).
- The generator shall use no namespace, bubblewrap, procfs or pidfd facility in the launch,
  timeout, report or cleanup path (FR-017-AC-67; IR-1510, ADR-007). A host cgroup used to enforce
  FR-028-AC-21 is not a namespace or source-tree sandbox.
- Where harnesses are run as a batch, the generator shall group them by equal proof option vector (the
  harness selection removed) and equal identity `ProofCeilings` (both `wall_clock` T and
  `memory_bytes`), and start one launcher process per group.
  One process has one launcher, one working directory and one target directory, so requests that
  name different ones are never grouped. The group's `memory_bytes` is the smallest member identity
  ceiling, capped at 16 GB; the applied value is recorded for every member and is not multiplied by
  member count.
- Where harnesses are run as a batch, the generator shall also never group requests whose
  `home_directory` differs (absent being one value), so that one group has one home directory for
  its NoVerdict diagnostics (FR-017-AC-36).
- Where a group holds more than one harness, the generator shall pass its process one
  `--harness <module::harness> --exact` pair per member, in request order, then `--harness-timeout
  <T>` (whole seconds, rounded up; Kani 0.68 takes it under `-Z unstable-options`, which the launch
  already passes for the report) and the shared options. A group of one is a single run with the
  argument vector the single-run rule below states.
- If the identity's T rounded up to whole seconds exceeds 4294967295, then the generator shall omit
  `--harness-timeout` from that group's launch, because Kani 0.68 refuses a larger value (exit 2,
  no report); the group then has no per-member bound.
- Where a group holds more than one harness, the generator shall bound the process to N times
  the shared identity's `wall_clock` T (N the member count, checked multiplication, never
  elapsing if the product does not fit, as
  FR-017-AC-15) and, if it is not done by then, kill its process group. Kani writes its report
  only at the end, so a killed group leaves none and the generator shall refuse it as timed out and
  classify no member. Kani's own per-harness timeout makes that wedge the only way a group is
  killed.
- The generator shall match a batch member to its report entry by the `module::harness` path the
  launch passed to `--harness`, which Kani echoes as the entry's `harness_id`, and never by the
  bare harness symbol, which every frame harness shares (`check`).
- The generator shall take each member's outcome, checks and SUCCESS-check count from its own
  report entry, so a falsified member never changes another member's outcome.
- The generator shall take a witness-group member's falsifying playback from the console block Kani heads
  for that member's `module::harness` path ("Concrete playback unit test for `<harness>`:"), never
  from the first failing block in the console. `counterexample_playback` is given the member's
  path.
- If a witness-group member's entry lists the failed checks of its proof entry and no console block
  is headed for its path, then the generator shall classify that member inconclusive for carrying
  no counterexample, as a single run does (FR-017-AC-5).
- If a console block is headed for a path that is not a member of the group, then the generator
  shall refuse the group as an unattributable playback and classify no member. A member that
  fails several property checks at different input valuations has several counterexample blocks
  under its own path, because Kani prints one block per distinct input valuation (the playback
  test's name is a hash of the concrete values), listing first the check that comes first in its
  report, and a cover block beside them at a valuation of its own; that is not unattributable.
  The member takes the first counterexample block headed for its path, as the same harness run
  alone does, so that a member's own failures never change another member's outcome (measured on
  Kani 0.68: one harness with two independently failing assertions at different valuations
  printed two counterexample blocks, both headed for it). Checks that fail at the same valuation
  print one block, the first-listed check's: a member whose failing assertions share a valuation
  has one counterexample block and is falsified with it, and a failed check whose valuation a
  satisfied cover also took prints only the cover's block, which is no counterexample, so the
  member classifies as a failure with no counterexample. The generator therefore never places a
  cover where a failing check can share its valuation (FR-015-AC-7).
- If a member's entry states success, the batch process exited non-zero and no member's entry
  states failure, then the generator shall classify that member inconclusive as a success reported
  by an unsuccessfully exited process. A member's success is verified when the process exited 0, or
  exited non-zero and at least one member's entry states failure; Kani exits 1 for any failed
  harness and for its own errors alike, so that predicate is all the exit code can show.
- If a member's entry states failure with no checks and its `error_details` give the exit status
  `timeout`, then the generator shall classify that member inconclusive with the timed-out reason
  naming T (the member's evidence carries T in whole seconds, rounded up, in its batch statement),
  and the other members keep their results. If it states failure with no checks and no
  timeout, the generator shall classify it inconclusive for carrying no counterexample.
- Where a group holds more than one harness, the generator shall retain in each member's evidence
  the obligation kind when the harness carries one, its harness path, the launcher path, the
  unwind bound, the solver, the outcome and the checks, as a single run does, and in place of the
  single-run argument vector the group's complete argument vector, the member list, a statement
  that the invocation was a batch and the process exit code. This does not weaken the single-run rule below, whose purpose
  is that evidence cannot claim an invocation the harness did not specify: the group's vector is
  the invocation that happened, and the member list and batch statement say it was shared.
- If a group's process exits with status zero and exported no report, then the generator shall
  refuse the group with the refusal a single run gets for that, and classify no member.
- If a group's process exits unsuccessfully on its own without exporting a report, as on an argument
  error or a failed build, then the generator shall classify every member inconclusive with the
  `NoVerdict` outcome a single run gets, because no member's entry exists to tell them apart.
- If the report of a group lacks a requested harness, holds one twice or holds one that was not
  requested, then the generator shall refuse the group with a typed cause and classify no
  member.
- If a batch member's source is not in its crate, then the generator shall refuse the whole batch,
  the call, with `HarnessNotInCrate` before any process starts, not even for the members of
  another group.
- If a single run does not conclude within its harness identity's `wall_clock` ceiling, then the
  generator shall kill it and classify it as inconclusive with the timed-out reason.
- If the backend reported a failed unwinding assertion, then the
  generator shall classify the run as inconclusive with the
  exhausted-loop-bound reason instead of falsified.
- Where a run establishes nothing, the generator shall classify it as
  inconclusive with the reason that applies: the process failed before exporting a report,
  a failure carried no counterexample, or the report listed no cover property
  so non-vacuity was not observed.
- The generator shall run the FR-035 caller harness through the same execution path as the other kinds:
  the byte-for-byte crate check, the launch and the outcome classification
  read the identity, the source artifact, the unwind bound, the solver
  and the proof and witness option vectors from whichever kind's identity the caller supplied,
  and none of those steps branches on which kind it is, except that the
  classification applies the zero-checks and bound-assertion rules of FR-017-AC-61,
  including the collection-precondition check even when other checks succeed.
- When executing an FR-035 caller Text-admission harness, the generator shall
  retain its typed caller-ingress identity from the selected harness in the
  execution evidence, bind the outcome and any playback to that identity and
  harness path, and carry `None` for contract obligation kind. It shall apply
  the same report-based verified, cover-unsatisfied, falsified-playback and
  inconclusive classifications and the same source-mismatch and infrastructure
  refusals as for the other harness kinds. A refused launch or report shall
  produce no verified caller-admission claim.
- The generator shall retain, in the evidence of a single run, the obligation kind when the
  harness carries one, the harness path, the invoked
  launcher path, the complete argument vector of each launched phase, the unwind bound, the solver,
  the process exit code, the outcome and the count of checks the report lists as holding. The generator shall make each launched phase's argument vector
  hold the `kani` subcommand, that phase's identity option vector (proof or witness) unchanged and the
  report-export flags, in that order and nothing else, so the evidence cannot claim an
  invocation the harness did not specify. A run that launched both phases retains both phases'
  evidence bound to the one harness identity (FR-028-AC-23). The evidence retains the invoked
  solver kind and unwind; it has no Kani, Rust or solver version fields.
- The generator shall read Kani's output in exactly one place, `src/kani/output/` (`report.rs` for the exported report, which it returns as a
  typed report, and `playback.rs` for the console's playback block, a payload), and shall classify every run from that report's fields and never from
  console text. The verdict, the check and cover counts and the unwinding failures come from
  Kani's exported report, whose members and status vocabulary `report.rs` reads exactly.
  A report that is absent after a successful exit, unreadable, not the one
  schema version the module reads, malformed or of an unknown check status, that (for a single run)
  does not hold exactly one harness result, or whose harness states success while it lists a failed, errored, undetermined or
  unknown check, is a typed refusal with a stable cause and never an outcome: it is not classified
  inconclusive. Live report-limit overflow instead uses the explicit resource-stop rule above.
  A run that exited unsuccessfully and exported no report is `NoVerdict`.
- The generator shall retain, in the evidence and in the classified run, every check the report
  lists, each with its position in the report, its class, its source file and line and its status,
  so a consumer attributes each successful check to source. A line Kani states as unknown is absent;
  a line that is neither a number nor unknown makes the report malformed. The per-check view has
  one wire shape, `id`, `class`, `location { file, line }` and `status`, and is serialize-only: it
  is never read back from Kani's own spelling (`category`, a line string).
- The generator shall carry on the evidence and the classified run the SUCCESS-check count: the
  report's checks that are not covers and hold, plus satisfied covers for precondition harnesses.
  For a collection precondition, cover successes in this evidence count do not replace the
  successful class-`assertion` Boolean-completion check at the bound `src/lib.rs` file and
  converted line required for verification.
- The report carries no concrete playback. The generator shall take a falsifying playback from the
  witness phase's console as a payload only, after the witness report names a failed property check, and pass it
  through verbatim as the counterexample, which FR-016 decodes. A playback printed for a cover is
  never the counterexample.

### NoVerdict diagnostics

A `NoVerdict` run carries no report-derived fields that say why the backend gave no verdict, so
its evidence carries a bounded diagnostic record taken from the launcher's two streams. The record
is diagnostic only: it never changes an outcome, a check, a count or a playback, and it makes no
verdict claim.

- When the classified outcome of a run or of a batch member is `KaniRunOutcome::Inconclusive` with
  `KaniInconclusiveReason::NoVerdict`, the generator shall retain in that evidence a diagnostic
  record holding a typed failure phase, a stdout excerpt and a stderr excerpt.
- When the classified outcome is any other outcome, the generator shall retain no diagnostic
  record, and the evidence's wire form shall have no `diagnostics` member, except for the
  `FailedWithoutCounterexample` evidence that CBMC failure cause below gives a record. When the run is
  refused, the generator shall return no evidence and so no diagnostic record.
- The generator shall compute the outcome, the checks, the SUCCESS-check count and the playback
  exactly as the rules above state, before and independently of the diagnostic record. The
  generator shall use neither the phase nor an excerpt as an input to classification, playback
  attribution, group refusal or the FR-029 terminal map; `NoVerdict` stays `NoVerdict`.
- The generator shall read the phase markers and build the excerpts in `src/kani/output/`, the one
  place Kani's output is read, and shall derive the phase from the whole captured streams, never
  from an excerpt.
- The generator shall keep stdout and stderr as separate streams for the diagnostic record and
  shall leave unchanged the combined console text that classification reads.

#### Failure phase

- The generator shall split stdout into harness segments: a segment starts at a line that is
  exactly `Checking harness <path>...`, `<path>` being a `module::harness` path the launch passed
  to `--harness`, and runs to the line before the next such line or to the end of stdout. A member
  has a segment when stdout holds a segment headed by its own path.
- The generator shall derive the failure phase `KaniFailurePhase` of each member whose evidence
  carries a diagnostic record (a `NoVerdict` member, or a `FailedWithoutCounterexample` member whose
  cause CBMC failure cause below names as a CBMC failure) from the
  run's exported report, that member's own segment and the group's streams, by these rules in
  order, the first that applies deciding:
  1. `unknown` when the run exported a report. For a report of success beside an unsuccessful exit,
     the report shows the backend finished, so no stage is named as the one that failed. For a
     report whose entry states a CBMC failure, the evidence's `failureCause` already names the
     stage that failed (CBMC), so the phase names none.
  2. `solver` when the member's segment holds a line beginning `Solving with ` (the line CBMC
     prints when it hands the problem to its SAT solver).
  3. `backend` when the member has a segment: Kani printed `Checking harness <path>...` for it,
     after the crate compiled and before it links and instruments the harness's goto program and
     starts CBMC, so the member reached Kani's per-harness verification pipeline.
  4. `unknown` when the member has no segment and stdout holds a segment of another member: the
     crate compiled, and the output shows no stage this member started.
  5. `compile` when stdout holds a line beginning `error: Failed to execute cargo (exit status: `
     or stderr holds a line beginning `error: could not compile ` (Kani's and Cargo's report of a
     crate that did not build).
  6. `launcher` when stdout holds no line beginning `Kani Rust Verifier ` (the launcher ended
     before Kani printed its banner, as on an argument error, which Kani reports on stderr with
     nothing on stdout).
  7. `unknown` otherwise.
- The generator shall derive a single run's phase by the same rules, the run being its group's one
  member.
- The generator shall name, by the phase, the last stage the output shows the member itself
  started, and shall name a stage that failed only by `compile` and `launcher`. The generator shall
  never give a member a phase taken from another member's segment: a member that never started is
  `unknown` even when a neighbour reached `solver`.
- When a marker the generator does not read appears (another solver's wording, a later Kani
  wording), the generator shall leave the phase at an earlier stage or at `unknown`, never at a
  later one: the phase under-claims and never over-claims. The generator shall classify a missing,
  unparsable or contradictory marker set as `unknown`, never as a refusal.
- Where the launch's option vector holds `-j`, `--jobs`, an argument beginning `--jobs=`, `-j<digits>` or `-j=<digits>` (at least one digit, nothing after them), the
  generator shall give `unknown` to every member that rules 2 to 4 would decide, because harnesses
  checked in parallel interleave their lines and a segment is no longer one member's output.

Rationale, not a requirement: Kani exports a report when CBMC itself fails (an unknown CBMC option,
CBMC out of memory, CBMC killed by a signal), with the harness entry `Failure`, no checks and an
`error_details` exit status. Such a run is classified from that report and is not `NoVerdict`;
CBMC failure cause below retains its cause. A `backend` or
`solver` phase therefore describes a Kani driver that ended without exporting its report after the
member's verification pipeline started.

#### Excerpts

- The generator shall form each excerpt from the stream's captured bytes by these steps, in order:
  1. decode the bytes as UTF-8, replacing each invalid sequence with U+FFFD;
  2. remove ANSI escape sequences, and replace every other control character except line feed and
     tab with U+FFFD;
  3. redact paths (below), then RFC 3339 date-times, then durations, then process identities, in
     one left-to-right pass per rule over the text outside placeholders already written, never
     rescanning a placeholder;
  4. keep the tail (below).
- The generator shall treat as a path token a maximal run of characters that starts with `/`, whose
  preceding character is the start of the text, a line feed, a space, a tab or one of `(` `[` `{`
  `'` `"` `` ` `` `=`, and that ends before the first space, tab, line feed or one of `)` `]` `}`
  `'` `"` `` ` `` `,` `;` `:`. A `/` preceded by any other character (as in `https://host/x` or
  `and/or`) starts no token, so a URL is left as written, and a closing `)` or a `:line:column`
  suffix after a path is never part of the token.
- The generator shall redact a path token against the known directories, the request's crate
  directory as `<CRATE_DIR>`, its target directory as `<TARGET_DIR>` and its home directory as
  `<HOME>`:
  1. the generator shall try the known directories longest first by byte length, and on equal
     length in the order crate, target, home, so a crate directory under the home directory is
     `<CRATE_DIR>`, not `<HOME>/…`;
  2. a known directory shall match only at a path-component boundary: the token equals it or
     continues with `/` directly after it, so `/x/crate2` is not `<CRATE_DIR>2` for crate directory
     `/x/crate`;
  3. on a match the generator shall replace only the matched prefix and keep the remainder, so
     `/x/crate/src/lib.rs` becomes `<CRATE_DIR>/src/lib.rs`;
  4. the generator shall never use as a known directory one that is `/`, empty or not absolute,
     and shall compare a known directory without a trailing `/`;
  5. a token that matches no known directory and holds a second `/` shall become `<PATH>`; a token
     with one `/` only (such as `/`) shall be left as written.
- The generator shall replace an RFC 3339 date-time with `<TIMESTAMP>`. The accepted form is
  `YYYY-MM-DD`, then `T`, `t` or one space, then `hh:mm:ss`, then an optional `.` with one or more
  digits, then `Z`, `z` or `+hh:mm` or `-hh:mm`, every `hh`, `mm`, `ss`, `MM` and `DD` being exactly
  two digits and every numeric field in range (month 01 to 12, day 01 to 31, hour 00 to 23, minute 00
  to 59, second 00 to 60, offset hour 00 to 23, offset minute 00 to 59). The date-time shall not be
  preceded by a letter, digit, `_` or `.`; a text that does not match the whole form is left as
  written.
- The generator shall replace a duration with `<DURATION>`: a decimal number not preceded by a
  letter, digit, `_` or `.`, with an optional fraction and an optional exponent (`e` or `E`, an
  optional `+` or `-`, digits), followed directly by `s` or `ms` and then by a character that is
  not a letter, digit or `_`, or by the end of the text. `1.385e-05s` and `0.02s` are durations;
  `check_ttl_30s` and `u32s` are not.
- The generator shall replace with `<PID>` the decimal number after the word `pid`, `PID` or
  `process` and one space, the word not preceded by a letter, digit or `_`, and the parenthesized
  decimal thread id after a quoted thread name in a `thread '<name>' (<id>) panicked` line.
- The generator shall keep the tail of the redacted text. A line is a run of characters ending in a
  line feed, or the characters after the last line feed. The final line is the last line holding a
  character other than line feed, together with every line feed after it. When the final line is
  at most 8192 bytes, the excerpt shall be the longest suffix of the redacted text that is at most
  8192 bytes and starts at the start of the text or directly after a line feed. When the final line
  exceeds 8192 bytes, the excerpt shall be the longest suffix of the redacted text that is at most
  8192 bytes and starts at a character boundary, so the closing line is kept to its last byte and
  is never lost to an empty excerpt. When the redacted text holds only line feeds, or is empty, the
  excerpt shall be the longest suffix that is at most 8192 bytes and starts at a line start.
- The generator shall give each excerpt its text and `omittedBytes`, the byte length of the
  redacted text before the kept tail, so a reader knows whether the excerpt is the whole redacted
  stream (`omittedBytes` 0); an empty stream shall yield an empty excerpt with `omittedBytes` 0.
- The generator shall make the excerpt a function of the captured stream bytes and the request's
  crate, target and home directories alone, reading no process environment, clock or process
  table for it: two runs whose streams differ only in redacted content shall yield byte-identical
  diagnostic records.
- The generator shall take an excerpt only from a stream it read whole within its
  8 MiB-per-harness limit: the excerpt is a copy cut for reading, not a truncated stream. A stream
  over that limit shall stay refused with `kani_output_over_limit`, and an unread stream with
  `kani_output_unread`, with no evidence and so no diagnostic record.

Rationale, not a requirement: the tail is kept because Kani and Cargo print the error that ended
the run last. 8192 bytes per stream holds the whole stdout and stderr of a measured failed build of
one harness (each under 1 KiB), and bounds the record at 16 KiB per harness, so a batch of N members
carries at most N times 16 KiB of diagnostic text however much its streams carried.

#### Batch members and wire shape

- Where a group's process exits unsuccessfully with no report, every member being `NoVerdict`, the
  generator shall give each member its own phase by the rules above and the excerpts of the
  group's streams, redacted with the group's one crate, target and home directory, so every
  member's redaction of the shared output is identical.
- Where a group's process exits unsuccessfully and its report states success for every member and
  failure for none, every member being `NoVerdict`, the generator shall give each member the phase
  `unknown` and the excerpts of the group's streams.
- Where a group's process exits unsuccessfully and its report states failure for at least one
  member, no member being `NoVerdict` under FR-017-AC-22, the generator shall give a diagnostic
  record only to a `FailedWithoutCounterexample` member that CBMC failure cause below gives one.
- The generator shall serialize the record as `diagnostics { phase, stdout { text, omittedBytes },
  stderr { text, omittedBytes } }`, with `phase` one of `launcher`, `compile`, `backend`, `solver`
  and `unknown`, and shall implement no deserialization for the record, its phase or its excerpts.

### CBMC failure cause

When CBMC itself fails, Kani still exports a report: the harness entry states failure, lists no
checks, and the report's `error_details` entry for the harness carries an `exit_status` naming why.
The run is classified from that report, as `FailedWithoutCounterexample`, so its evidence keeps the
cause the report states. The cause is diagnostic only: it never changes an outcome, a check, a
count, a playback or a refusal.

- The generator shall read, in `src/kani/output/report.rs`, the reported exit status of each
  harness result: the `exit_status` of the one `error_details` entry whose `harness_id` equals the
  result's `harness_id`. The harness has no reported exit status when no entry or more than one
  entry names it, when the result names no `harness_id`, or when that entry's `exit_status` is
  absent or null.
- The generator shall map a reported exit status to the closed vocabulary `KaniFailureCause`, the
  first rule that applies deciding:
  1. `properties_failed` is `properties_failed`: a property check failed.
  2. `timeout` is `timeout`: Kani's own per-harness timeout stopped the harness.
  3. `out_of_memory` is `out_of_memory`: Kani's statement that CBMC was killed by `SIGKILL`, which
     Kani reports as out of memory whatever sent the signal.
  4. `exit_code_` followed by a canonical decimal integer that fits a signed 32-bit integer (`0`,
     or an optional `-` then a digit 1 to 9 then any digits) is `exit_code` with that integer as
     `code`. The generator keeps the number Kani states and does not read it as an exit code or a
     signal number.
  5. Any other value is `unknown` with the value as `exitStatus`: the generator shall first apply
     excerpt steps 2 and 3 of Excerpts above to it (removal of ANSI escape sequences and
     replacement of every other control character except line feed and tab with U+FFFD; then
     redaction of paths against the request's crate, target and home directories, of RFC 3339
     date-times as `<TIMESTAMP>`, of durations as `<DURATION>` and of process identities as
     `<PID>`), and keep the result whole when it is at most 64
     bytes and otherwise cut to its longest prefix of at most 64 bytes that ends on a character
     boundary.
- When the classified outcome of a run or of a batch member is `KaniRunOutcome::Inconclusive` with
  `KaniInconclusiveReason::FailedWithoutCounterexample` and the harness has a reported exit status,
  the generator shall retain in that evidence the cause as `failureCause`. For every other
  outcome, and for a harness with no reported exit status, the evidence's wire form shall have no
  `failureCause` member.
- FR-017-AC-37 to FR-017-AC-39 extend FR-017-AC-36 for a report entry that states an exit status:
  FR-017-AC-36's group whose report has a Failure entry and exits 1 has no member record when that
  entry states no exit status; when the entry states a CBMC failure (FR-017-AC-39's `b::check` and
  `d::check`) the member carries the record below, and when it states `properties_failed` (the
  entry Kani writes for a failed assertion, FR-017-AC-39's `e::check`) it carries none.
- When that cause is `timeout`, `out_of_memory`, `exit_code` or `unknown`, the generator shall also
  retain in that evidence the run-diagnostics record that NoVerdict diagnostics defines (the same
  `diagnostics` member and record type, unrenamed), with its excerpts built by the same rules from
  the same streams and its phase `unknown`, because the run exported a report and `failureCause`
  already names CBMC as the stage that failed. When the cause is
  `properties_failed`, or the evidence has no cause, the generator shall retain no diagnostic
  record.
- The generator shall compute the outcome, the checks, the SUCCESS-check count, the playback and
  every refusal exactly as the rules above state, before and independently of the cause and the
  diagnostic record. A `FailedWithoutCounterexample` run stays
  `FailedWithoutCounterexample` whatever its cause. Its FR-029 terminal value is read from the cause
  by the terminal map alone (IR-848): `out_of_memory` gives `Incomplete(ResourceExhausted)`,
  `timeout` gives `Incomplete(TimedOut)`, and any other cause or none gives `Failed`. The cause
  never feeds classification, refusal or the batch timeout rule.
- The generator shall apply the batch timeout rule of FR-017-AC-22 to the `error_details` entries
  as that rule reads them, independently of the one-entry rule above: a member whose entry states
  failure with no checks and is named by an entry with exit status `timeout` is inconclusive timed
  out, and so carries no `failureCause`. A member whose `timeout` entry lists checks keeps the
  classification the rules above give it, and when that is `FailedWithoutCounterexample` carries
  the cause `timeout`. A single run's classification reads no exit status; a single run whose entry
  gives `timeout` stays `FailedWithoutCounterexample` with the cause `timeout`.
- The generator shall keep refusing as malformed a report whose `exit_status` is neither null nor a
  JSON string that decodes to Unicode text, as the report reader does today: a number, and a string
  holding a lone surrogate escape such as `"\ud800"`, refuse the report. The generator shall never
  refuse a report or a run for an exit status that is such a string and that the vocabulary above
  does not name; that value is `unknown`.
- The generator shall serialize the cause as `failureCause { kind }` with `kind` one of
  `properties_failed`, `timeout` and `out_of_memory`, as `failureCause { kind: "exit_code", code }`
  with `code` a JSON number, and as `failureCause { kind: "unknown", exitStatus }`, and shall
  implement no deserialization for the cause.

Rationale, not a requirement: Kani's report names a CBMC failure only by this exit status. Measured,
an unknown CBMC option gives `exit_code_64`, `SIGTERM` sent to CBMC gives `exit_code_15` (the signal
number), `SIGKILL` sent to CBMC gives `out_of_memory`, Kani's own per-harness timeout gives
`timeout` and a failed assertion gives `properties_failed`; a successful harness's entry has no
exit status. CBMC's own message (such as `Unknown option: --no-such-option`) is on the launcher's
stderr, which the diagnostic record's excerpt keeps.

Rationale, not a requirement: two splits follow from keeping classification unchanged, and IR-848
closes both in the FR-029 terminal map, which reads the cause. First, when the caller's environment
(a cgroup memory limit) kills only CBMC with `SIGKILL`, Kani reports `out_of_memory` and the run is
`FailedWithoutCounterexample` with cause `out_of_memory`, whose FR-029 terminal value is
`Incomplete(ResourceExhausted)`; under ADR-007 this is the only memory classification, because the
runner's own memory stop and its `MemoryExhausted` reason were removed by IR-1510. If the environment
also takes `kani-driver` down, no report is written, the run is `NoVerdict` and its terminal value is
`Failed` (FR-028-AC-25). Kani reports any `SIGKILL` of CBMC as `out_of_memory`, and FR-029 accepts it
without corroboration.
Second, a harness stopped by Kani's own per-harness timeout is `TimedOut` as a batch member with no
checks, but `FailedWithoutCounterexample` with cause `timeout` in a single run, which reads no exit
status for classification; both now have the terminal value `Incomplete(TimedOut)`. A single run
meets this only through a caller option, because the generator passes `--harness-timeout` only to a
batch, so a single run has no Kani-side time bound. This requirement does not change either classification; the classification difference
remains and only the terminal value agrees.

### Scalar native error discriminant

`KaniScalarNativeError` (the failure type of `execute_kani_scalar_native`) is the only typed
failure a paired proof/native run returns. Runtime `Incomplete` and `Undefined` outcomes are
receipt content, never errors. This section gives the error a stable machine discriminant and a
normative split into completion refusals and environment or decode faults, so a consumer such as
the IR-773 driver (filament-driver FR-009-AC-7, "preserves an upstream typed completion refusal
unchanged") can pass a refusal through without remapping it. It extends FR-017-AC-27 to AC-31 and
changes none of their text.

- The scalar runner shall give `KaniScalarNativeError` a total method `code()` returning
  `&'static str`, never an `Option`, from the closed set below, and a total method `class()`
  returning `KaniScalarNativeErrorClass`, a closed two-value enum (`CompletionRefusal`,
  `EnvironmentFault`) that is not `non_exhaustive`. Each code is a snake_case string constant
  exported beside the type. `KaniScalarNativeErrorClass`, `KaniScalarNativeError`'s `code()` constants
  and `class()` are public at the crate root, re-exported beside `KaniScalarNativeError` in
  `src/lib.rs` (the constants as `SCALAR_NATIVE_CODE_INVALID_REQUEST` and so on, one per code).
  `Display` and `Debug` remain human text that no consumer shall parse.
- The scalar runner shall mark `KaniScalarNativeError` `#[non_exhaustive]`. A downstream `match`
  on its variants must then carry a wildcard arm; a consumer shall select on `class()` and
  `code()`, not on variants. Adding a variant is an additive Rust change but is a spec change
  (FR-017-AC-44).
- The scalar runner shall return `NativeResult` only for a malformed, missing or unsupported
  structured result from the native helper.
- The scalar runner shall return `DependencyLock`, code `dependency_lock`, when either freshly
  resolved staged lock is unreadable, omits the owning runtime or exact package, names an
  unexpected repository for either, lacks a valid Cargo package version, or resolves a different
  package version between the production and observer roots. The runner shall compare each
  package by its literal name, authoritative repository name and version, without comparing
  source URL suffixes or consulting codegen's build lock. A request with a noncanonical
  manifest is `InvalidRequest` before resolution; a failure of canonical staged resolution or
  its cross-package consistency is an `EnvironmentFault`, tested through an in-crate seam.
- A completion refusal is a failure fixed by the request and staged content, or a typed result of
  the proof itself, that the consumer shall preserve unchanged. An environment or decode fault is
  a failure of the host, toolchain, helper or runner that the consumer shall not present as a
  refusal of the request.

| Variant | `code()` | `class()` | Rationale |
| --- | --- | --- | --- |
| `InvalidRequest` | `invalid_request` | `CompletionRefusal` | Fixed by the request: identity, package, operand or limit mismatch, found before either child starts. |
| `ArtifactPackage` | `artifact_package` | `CompletionRefusal` | Fixed by the supplied package bytes and paths against the standard bounds. |
| `Snapshot` | `snapshot_io` | `EnvironmentFault` | Host I/O failure creating, writing or measuring the private snapshot. |
| `Kani` | `kani_execution` | by the nested refusal, below | The nested `KaniExecutionRefusal` mixes request-fixed refusals and host faults, so the outer variant is neither always. |
| `ProofNotVerified` | `proof_not_verified` | by the carried evidence outcome, below | On a single run, cancellation, timeout, memory exhaustion and no-verdict all arrive as `ProofNotVerified`, while their batch twins are `Kani` faults; the class follows the outcome so the two paths agree. |
| `OracleStop` | `oracle_stop` | `CompletionRefusal` | The runtime oracle rejected a generated operand, constant or width: a typed, deterministic stop. |
| `NativeLaunch` | `native_launch` | `EnvironmentFault` | The bounded native build or invocation did not complete: toolchain or host. |
| `DependencyLock` | `dependency_lock` | `EnvironmentFault` | A canonical staged lock is unreadable, has a missing owning package, unexpected repository or invalid version, or disagrees with the other independently resolved staged lock about an owning package's repository or version. |
| `NativeResult` | `native_result` | `EnvironmentFault` | The helper returned malformed, missing or unsupported structured output: a decode fault. |
| `SnapshotChanged` | `snapshot_changed` | `EnvironmentFault` | Staged bytes changed during a child run. The change is not determined by the request, so a retry can succeed; it is an integrity fault, not a refusal of the request. (IR-847's description listed it as a refusal; this spec decides otherwise.) |

For `ProofNotVerified`, `class()` is `CompletionRefusal` when the evidence outcome is a genuine
property or proof verdict, or a no-cause failure with no checks (no verdict evidence, classed as refusal by rule): `Falsified`, `CoverUnsatisfied`, or `Inconclusive` with reason
`MissingCoverSummary`, `VacuousProof`, `UnwindBoundExhausted`, or `FailedWithoutCounterexample`
with `failureCause` `properties_failed` (a failed property, which real Kani writes for a failed assertion without playback), or with no `failureCause` in either of two shapes: a failed check listed with no exit status stated (a failed property), or no checks and no exit status (no verdict evidence, classed as refusal by rule; FR-029 maps it to `Failed` as a tool-contract break). It is `EnvironmentFault` when the run did not reach a
verdict: `Cancelled`, `Inconclusive` with reason `TimedOut`, `NoVerdict` or `WitnessDisagreed` (IR-1022), and
`FailedWithoutCounterexample` with a `failureCause` other than `properties_failed` (a CBMC timeout,
out-of-memory, exit code or unknown failure, as `is_cbmc_failure()` tells). `ProofNotVerified` carrying outcome `Verified` is an internal inconsistency: it is an `EnvironmentFault`, returned without a panic (NFR-005), and is part of the frozen mapping. This is consistent with the FR-029 mapping of a
timeout or memory exhaustion to an incomplete terminal (IR-848): such a run is not a verdict.
The evidence is carried unchanged for either class. `class()` matches `KaniRunOutcome`,
`KaniInconclusiveReason` and `KaniFailureCause` exhaustively, with no wildcard arm, as it does the
nested refusals, so a new outcome, reason or cause forces a spec decision.

For `Kani`, `class()` is `CompletionRefusal` when the nested refusal is `HarnessNotInCrate`,
`HarnessProvenanceMismatch`, `BoundTotalityAssertionMismatch`, `OutputOverLimit` or `PlaybackForNonMember` (fixed by the harness,
crate or captured output), and `EnvironmentFault` for `Tool`, `BatchTimedOut`, `BatchCancelled`,
`OutputUnread` and `Report` (host, backend, cancellation or report-decode faults). The
nested match is exhaustive over `KaniExecutionRefusal`, so a new nested variant forces this
spec's decision. The outer `code()` of `Kani` is always `kani_execution`; the nested
`KaniExecutionRefusal::code()` is unchanged and remains `Some` only for `OutputOverLimit` and
`OutputUnread`. Giving every nested refusal a stable code is not required here.

Stability contract: the ten codes above are the whole set. A code is never renamed, reused for
another variant, or removed while its variant exists. A variant's class, or for `ProofNotVerified` and `Kani` its mapping to class, never changes. Adding a
variant, code or nested classification is a spec change to this section, made with its tests.

### Sealed scalar snapshot and private observer

The paired runner retains the complete staged path and byte set across Kani and native execution. The snapshot contains the original emitted artifacts, retained harness and obligation record, production manifest and independently resolved lock, private observer manifest and independently resolved lock, and the canonical native adapter. The runner compares the full path and byte set before proof, after proof and after native execution. An unexpected, replaced or modified entry refuses the run without a receipt. The receipt retains read-only entries captured at measurement time; no accessor rereads the filesystem. The driver compares the original emitted artifacts, harness and record byte for byte with its own retained originals before accepting an observation. This comparison needs no receipt digest.

The private observer is an isolated, unpublished resolver-2 package. Its explicit `ir791_native` example loads the retained harness at `../lib.rs`. Neither the observer nor the production package enables the exact kernel's `test-support` feature. Each staged lock is freshly resolved offline, independently of the other, and both name the owning runtime and exact packages at their authoritative repositories with matching within-run package versions. The bounded native command executes from the sealed root with its target directory outside the snapshot. The adapter reports the limits read from its `Bounds` and storage owner. The runner removes the private snapshot before returning the receipt; a cleanup failure is exposed read-only through `cleanup_diagnostic()` without changing the verdict or retained entries. The receipt retains exact supplied and meter-used `ScalarLimits`, and a mismatch is `NativeResult` / `EnvironmentFault` with no receipt.

### Historical source changes (IR-1510, ADR-007)

At that historical point, FR-028-AC-25 was the only memory classification. IR-1510 removed the
obsolete `MemoryExhausted`, `BatchMemoryExhausted`, `MemoryObservationFailed` and
`MemoryMechanismUnavailable` variants; the portable backend planned under IR-917 had not landed
and never had a `MemoryExhausted` outcome. It also deleted `namespace.rs`, the bubblewrap recipe,
the pidfd confirmation, the procfs sampler and their old-mechanism tests, while the structural
scan of FR-017-AC-67 became part of `make ci`. The runner no longer makes a prepared source tree
read-only for the backend: `source_directory` on the read-only entry selects `--lib`, while a
caller-owned environment supplies any read-only mount. The staged scalar snapshot comparison
(`scalar.rs`) remains the guard that a run left the tree unchanged.

Current memory policy is specified separately in FR-028-AC-21: Codegen applies a launch-time
systemd memory scope and whole-scope teardown, subject to the host capability preflight.

### Proof package for a user's Rust library

The shared snapshot builder takes the user's `Cargo.toml` and stages its standalone package in
a private directory outside the original package. A package must have one usable Rust library
target. Its explicit `[lib].path` or Cargo's implicit `src/lib.rs` selects that target. The builder
preserves the manifest bytes, the manifest's edition (Cargo's 2015 default when omitted), and
`Cargo.lock` byte for byte if present. The snapshot step reads the original and performs every
write in private staging. It copies regular files and directories without following symbolic links,
excluding the package root's `.git` and `target`. The output owns the lifetime of the sealed copy.
The snapshot reports a SHA-256 digest over the ordered relative paths and contents of the copy.

Inputs that cannot be staged produce typed refusals. This includes malformed manifests, a missing
or unusable library, workspace inheritance, local dependency paths outside the copy, symbolic
links, other special files and inputs beyond the staging bounds. A local dependency that resolves
inside the copy is staged with the package. Staging errors produce no usable snapshot.

The user-library Kani entry stages generator-owned Rust in a separate proof package and declares
the copied user library under the explicit dependency name `filament_user_crate`. Generated
references to the library use `::filament_user_crate` and qualified item paths. The user library
compiles in its own edition and scope. Cargo's build directory and any updates to the proof
package's lock stay outside the user snapshot and the original package. If a user lock exists,
the proof package starts with those lock bytes. The bounded Kani runner executes the generated
artifact in the proof package and returns its usual evidence together with the snapshot digest
only when the user snapshot still matches the staged inputs.

## Constraints

| ID | Constraint | Type | Validation |
|----|------------|------|------------|
| FR-017-CON-1 | The generator SHALL NOT convert a non-verified outcome into a proof claim. | Integrity | Test (TC-027) |
| FR-017-CON-2 | The generator SHALL NOT report a generation-time classification as an execution outcome. | Integrity | Test (TC-027) |

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-017-AC-2 | An absent launcher is refused with a typed reason naming its path before anything runs. | Test (TC-027) |
| FR-017-AC-4 | A run is verified only when the process exited successfully, the report states success, and every cover property is reported satisfied; a generated V2 postcondition must show the exact goal assertion and reachability cover at their sealed source locations on the same named harness report member; a successful run with an unsatisfied cover is cover-unsatisfied with its satisfied and total counts; a report of success from an unsuccessfully exited process, a report with no cover property and a report with no successful check are each inconclusive with their own reason; console banners never decide the verdict. | Test (TC-027) |
| FR-017-AC-5 | Covered over launcher stand-ins (IR-1022, #776), not against installed Kani, for the two-phase clauses, which supersede the single-run Falsified clause. A proof-phase run that reports a failed non-unwinding check and no failed unwinding assertion is not classified until its witness phase (FR-017-AC-63) has run. A witness-phase run whose failed non-unwinding checks equal the proof phase's (class and location) and that printed a concrete playback is falsified carrying that playback verbatim and never the playback of a satisfied cover; with no playback it is inconclusive (`FailedWithoutCounterexample`). A failed unwinding assertion, alone or beside a failed non-unwinding check, is inconclusive as an exhausted bound rather than falsified, with no witness launch, and a succeeded unwinding check in a results listing is not a failure. | Test (TC-027) |
| FR-017-AC-6 | The execution evidence of a single run carries the obligation kind, the harness path, the launcher path, the complete argument vector of each launched phase, the unwind bound, the solver, the exit code and the outcome. | Test (TC-027) |
| FR-017-AC-7 | A crate whose library source does not contain the harness source byte for byte is refused, and no backend runs. | Test (TC-027) |
| FR-017-AC-11 | A routed FR-022/FR-014 exact-scalar harness (`KaniScalarObligationHarness`) runs through `execute_kani_obligation` and `kani_launch_command` the same way an FR-015 contract harness does: a crate whose library source lacks its generated source byte for byte is `HarnessNotInCrate`, its covers classify a run identically (all satisfied is verified, an unsatisfied one is cover-unsatisfied, none printed is inconclusive), and its evidence carries `None` for obligation kind, since an exact-scalar claim carries no contract role. | Test (TC-027) |
| FR-017-AC-12 | Real Kani captures of a verified run, a falsified run with a playback, an exhausted unwind bound, a run whose only check is unreachable, a partly satisfied cover and a run with no cover each parse into the expected typed report of harness status, successful checks, cover counts and failed checks, and classify to the expected outcome; the falsifying playback block passes through verbatim. | Test (TC-027) |
| FR-017-AC-14 | A launcher whose stdout or stderr carries more than 8 MiB times its harness count is stopped, its process group is killed, and the run is refused with `kani_output_over_limit` naming the stream, the limit and the count, with no outcome and no retained text; a launcher whose stream is exactly the limit completes with its real exit status and the whole stream retained. No stream is ever truncated and then classified. | Test (TC-043) |
| FR-017-AC-15 | A timeout too large to add to the current instant never elapses and does not panic. | Test (TC-027) |
| FR-017-AC-16 | The launcher's capture threads are stopped and joined on every outcome: they return what the launcher wrote before it ended, stop while a write end is still held open, and stop within their drain limit while a straggler keeps writing, so a process holding a pipe open does not delay the return. | Test (TC-027) |
| FR-017-AC-17 | A run that times out has the whole group the launcher leads killed, a real grandchild included. | Test (TC-027) |
| FR-017-AC-18 | A report that is malformed, of an unknown check or harness status, of another schema version, that holds other than one harness result in a single run, or whose harness states success while it lists a failed, errored, undetermined or unknown check (of any class, including an unwinding assertion) is refused with its own typed cause and never classified, for every obligation kind; a run that exited successfully and exported no report is refused, and one that exited unsuccessfully and exported none is `NoVerdict`. | Test (TC-027) |
| FR-017-AC-19 | The generator appends `-Z unstable-options --export-json <path>` after each launched phase's unchanged identity option vector (proof or witness), where `<path>` is a launch-unique file in the request's target directory, and records the actual argv bytes. It removes a stale file under that exact name before the launch, never touches another launch's file, reads the report to at most 16 MiB and refuses a larger one as `TooLarge` rather than truncating it. A report never written is a missing report on a successful exit and `NoVerdict` on an unsuccessful one; nonempty partial or malformed content is refused under AC-18 unless an independently established resource or deadline stop takes precedence with the existing single-run or whole-batch classification. This is the current code; the unnamed `/proc/self/fd/N` storage once planned for it (the guardian design) is withdrawn under ADR-007. | Test (TC-027) |
| FR-017-AC-20 | The evidence and the classified run list every check of a real run with its id, class, source file and line and status, a line stated as unknown is absent, and a non-numeric line or a check with no location is a refused report; the view serializes as `id`, `class`, `location { file, line }` and `status` and is not deserializable. | Test (TC-027) |
| FR-017-AC-21 | Proof-phase and witness-phase grouping are covered over launcher stand-ins (IR-1022, #776). Requests with equal option vectors for the phase launched and equal identity `ProofCeilings` (`wall_clock` T and `memory_bytes` M) start one launcher group; the group holds one `--harness <module::harness> --exact` pair per member in request order, `--harness-timeout` T, then the shared options. N harnesses in G groups start G processes, and one harness uses the single-run argument vector. Requests with different ceilings, launcher, crate directory or target directory are not grouped. The group applies `min(M, 16 GB)` to its process tree and records that applied ceiling for each member; each member is classified from its report entry unless a group memory stop makes every held member `Inconclusive(MemoryExhausted)` (FR-028-AC-3, AC-21, AC-25). The group's outer wall-clock bound is N times T; a group killed at it leaves no report and is refused as timed out with no member classified. A T that rounds above 4294967295 seconds launches without `--harness-timeout`. A successful group exit with no report is refused; an unsuccessful exit with no report makes every member inconclusive `NoVerdict`. | Test (TC-043) |
| FR-017-AC-22 | Over a real or captured batch report, members are matched by `module::harness` path (two members with the bare symbol `check` stay distinct), and each member's outcome, checks and SUCCESS count come from its own entry: a member held for its witness phase beside a verified member leaves the verified member verified, and a witness-group falsified member beside a verified one leaves it verified (witness grouping, IR-1022); a Success member in a non-zero exit with no Failure entry is inconclusive, and with one Failure entry is verified; a Failure entry with no checks and exit status `timeout` is inconclusive timed-out naming T while the others keep their results; a Failure entry with no checks and no timeout is inconclusive with no counterexample (a proof-phase Failure entry that lists a failed property check is held for its witness phase instead, IR-1022); each member's evidence carries its kind, harness path, launcher path, unwind bound, solver, outcome and checks plus the group's argument vector, the member list, a statement that it was a batch, and the exit code. | Test (TC-043) |
| FR-017-AC-23 | A group's report that lacks a requested harness, holds one twice or holds an unrequested one refuses the group with a typed cause and classifies no member; a member whose source is not in the crate refuses the whole batch with `HarnessNotInCrate` and launches nothing; a falsified member's playback (a witness-group member's under IR-1022) is the first counterexample block headed for its own path and never another member's block, a member that fails two property checks (two counterexample blocks under its path, as real Kani prints) takes the first, as the same harness alone does, and neither it nor its neighbours lose their evidence, a witness-group member whose failed checks equal its proof entry's and has no block headed for its path is that member inconclusive with no counterexample, as in a single run (IR-1022; a proof-phase member never lacks a counterexample); a block headed for a path that is not a member refuses the group. | Test (TC-043) |
| FR-017-AC-24 | A launcher that exits on its own after leaving a real grandchild in its process group has that grandchild killed by the time the run returns, the same as on a timeout. | Test (TC-043) |
| FR-017-AC-25 | A capture thread that panics, or whose poll or read of the stream errs, refuses the run with `kani_output_unread`; the run is never classified from empty text. | Test (TC-043) |
| FR-017-AC-26 | A generated FR-035 caller Text-admission harness enters the same production execution path in single and compatible batch runs; its evidence carries the exact typed caller identity (profile, bounds and finite payload class) supplied with that harness and `None` for contract obligation kind. A matching successful report with a satisfied cover and successful agreement assertion classifies `Verified`; an unsatisfied cover classifies `CoverUnsatisfied` with counts; a failed agreement assertion with its own concrete playback classifies `Falsified` with that playback. A source-mismatched harness, missing launcher or malformed report retains the existing typed refusal and yields no verified caller claim; a report with no cover or a failed assertion with no playback is inconclusive under the existing rules. The outcome and playback remain bound to the caller identity and selected harness path, never to a checked node or another batch member. PLANNED (IR-494). | Test (TC-027, TC-050) |
| FR-017-AC-27 | A genuine routed `x + 1` scalar harness from `generate_routed_native` (the general `generate_routed` integer scalar route is a measured not-tractable row, recorded in `docs/qualification/ir1530-general-route-scalar-not-tractable.md`; see FR-056-AC-15 for its refusal), its complete emitted oracle package and one in-range concrete operand are passed to the paired runner. One real Kani run reports `Verified`, and the runner invokes the public oracle from the same staged library source at that operand with the request's exact `ScalarLimits`; the receipt contains the Kani evidence and the actual typed runtime result of that invocation. A Kani verdict alone or a result reconstructed by the caller is insufficient. | Test (TC-027) |
| FR-017-AC-28 | Before either child starts, a package or harness whose path or bytes differ from the retained routed output, a selected oracle symbol or argument order that differs from the retained scalar identity, or an operand count/value outside the retained ordered ranges is refused with a typed cause and no receipt. For an accepted request, the exact supplied `ScalarLimits` are passed unchanged to `KaniScalarNativeRequest`, used to initialize the native meter, and returned in the receipt; no hidden or substituted limit value is permitted. CG attests these supplied, used and returned values are equal, but does not attest their provenance. The IR-773 driver must compare its retained original limits against both the request and receipt before accepting the receipt; on mismatch it detects locally, refuses receipt acceptance and skips FSL evaluation. If IR-773 has no defined typed outcome for this mismatch, its owner must specify and plan one before implementing the consumer check; CG defines no typed outcome for this mismatch. A caller cannot make an inconsistent request acceptable. | Test (TC-027) |
| FR-017-AC-29 | The runner captures and compares the exact path and byte set of every staged execution input: the complete generated package, retained harness, canonical native adapter, observer manifest and both independently generated dependency locks. Neither Kani nor the native invocation can write the staged source tree. A changed, replaced or additional staged file before or after either invocation yields a typed failure and no receipt. The receipt separately binds the scalar identity, oracle symbol, ordered concrete operands and exact supplied `ScalarLimits`; none may be substituted after measurement. | Test |
| FR-017-AC-30 | The public receipt exposes read-only captured staged entries, scalar identity, ordered operands, exact supplied and meter-used `ScalarLimits`, verified Kani evidence and actual typed native outcome. Callers cannot construct, deserialize or mutate a receipt, set its outcome, or turn any non-verified, refused, inconclusive, faulted or malformed run into a receipt. | Test |
| FR-017-AC-31 | The paired runner executes an order-sensitive routed scalar operation with two symbolic operands in two concrete operand orders. Each real Kani run is verified; the native invocation returns the result for that order; and each receipt binds its exact ordered operand vector and typed native result. Swapping the operands changes the observed result and receipt context while leaving the staged generated package unchanged. | Test |
| FR-017-AC-32 | In the `make kani` lane, a crate whose library source holds the generated harness byte for byte and, beside it, an item that does not compile (a reference to an undefined name) is run through `execute_kani_obligation`: the run exits unsuccessfully, exports no report and is `Inconclusive` `NoVerdict` with its exit code, and its evidence carries a diagnostic record whose phase is `compile`, whose stdout excerpt holds the rustc error code and Kani's `error: Failed to execute cargo` line and whose stderr excerpt holds Cargo's `error: could not compile` line with the crate path as `<CRATE_DIR>`. A launcher stand-in that exits 1 with no report and prints nothing is `NoVerdict` with phase `launcher` and two empty excerpts with `omittedBytes` 0. Evidence of a verified, cover-unsatisfied, falsified, timed-out, memory-exhausted or other inconclusive run has no `diagnostics` member on the wire, apart from the `FailedWithoutCounterexample` evidence FR-017-AC-37 gives one, and every refusal returns no evidence and no record. | Test (TC-027) |
| FR-017-AC-33 | Over single-run launcher stand-ins that exit 1: a report of success beside the unsuccessful exit is `unknown` even when its stdout holds `Solving with CaDiCaL 3.0.0`; with no report, stdout holding the Kani banner, `Checking harness proofs::check...` and `Solving with CaDiCaL 3.0.0` is `solver`; the banner and the `Checking harness` line alone is `backend`; the banner and `error: Failed to execute cargo (exit status: 101). Found 1 compilation errors.` is `compile`, as is stderr `error: could not compile` alone with the banner; a usage error on stderr and nothing on stdout is `launcher`; the banner alone is `unknown`; a solver line in a wording other than `Solving with ` after the `Checking harness` line is `backend`, never `solver`; a `Checking harness` line for a path the launch did not pass starts no segment, so the run is `unknown`; `-j 2` in the option vector with the `solver` stdout above is `unknown`. The phase is the same when the marker lies before the 8192-byte excerpt window. | Test (TC-027) |
| FR-017-AC-34 | A redacted stream of exactly 8192 bytes is kept whole with `omittedBytes` 0; one of 8193 bytes whose final line starts within the window keeps the longest line-aligned suffix of at most 8192 bytes with `omittedBytes` the byte count before it; a stream whose final line alone exceeds 8192 bytes keeps at most 8192 bytes ending at its last byte, starting on a character boundary; a stream that is one 10000-byte line followed by `\n` keeps the last 8192 bytes of it, ending in `\n`, never an empty excerpt; a stream of a 10000-byte line, `\n`, `error: last\n` keeps exactly `error: last\n`; a 4-byte character straddling the cut is never split; invalid UTF-8 is decoded with U+FFFD; ANSI escapes are removed; a stream of only line feeds is kept whole up to 8192 bytes. No excerpt exceeds 8192 bytes, and a stream at its 8 MiB limit still yields an excerpt of at most 8192 bytes. | Test (TC-027) |
| FR-017-AC-35 | With crate directory `/h/u/ws/crate`, target directory `/h/u/ws/crate/target` and home directory `/h/u` supplied in the request, a stand-in whose streams print `(/h/u/ws/crate)`, `/h/u/ws/crate/src/lib.rs:6:21`, `/h/u/ws/crate/target/debug/x.out`, `/h/u/.kani/bin`, `/h/u/ws/crate2/src/lib.rs`, `/opt/tool/bin`, `https://host/x/y`, `and/or`, `/`, `2026-10-16T22:27:04.275975036Z`, `Runtime Symex: 0.00331318s`, `Runtime Solver: 1.385e-05s`, `in 0.02s`, `check_ttl_30s`, `u32s`, `pid 4242` and `thread 'main' (4242) panicked` yields, in order, `(<CRATE_DIR>)`, `<CRATE_DIR>/src/lib.rs:6:21`, `<TARGET_DIR>/debug/x.out`, `<HOME>/.kani/bin`, `<HOME>/ws/crate2/src/lib.rs`, `<PATH>`, `https://host/x/y`, `and/or`, `/`, `<TIMESTAMP>`, `Runtime Symex: <DURATION>`, `Runtime Solver: <DURATION>`, `in <DURATION>`, `check_ttl_30s`, `u32s`, `pid <PID>` and `thread 'main' (<PID>) panicked`. A home directory of `/` redacts nothing as `<HOME>`, and an absent one leaves `/h/u/.kani/bin` as `<PATH>`. The generator reads no `HOME` from its environment: the same run under two different process `HOME` values gives the same record. Two runs whose streams differ only in those redacted values serialize byte-identical records. The record serializes as `diagnostics { phase, stdout { text, omittedBytes }, stderr { text, omittedBytes } }`; a rustdoc `compile_fail` example on the record type that calls `serde_json::from_str` for it fails to compile, beside a compiling control that calls `serde_json::to_string` on the same value. | Test (TC-027) |
| FR-017-AC-36 | The diagnostic record never feeds classification: two runs with the same report and exit and different stream text classify to the same outcome, checks, SUCCESS count and playback, and two `NoVerdict` runs with equal exit and no report whose streams differ have equal evidence in every field but `diagnostics`, `memory` (the observed peak resident bytes vary run to run) and the run's report-path argument (the last argument, unique to each run); the FR-029 terminal value of a `NoVerdict` evidence carrying a record is `Failed`, the value FR-029-AC-4 gives the no-verdict reason, equal to the terminal value of the same evidence with `diagnostics` absent. A group of members A, B and C whose process exits 1 with no report, whose stdout holds `Checking harness a::check...`, `Solving with CaDiCaL 3.0.0` and then `Checking harness b::check...`, gives A `solver`, B `backend` and C `unknown`, all `NoVerdict` with the group's excerpts; the same group whose stdout holds a compile failure and no segment gives every member `compile`. A group whose report has every member Success and whose process exits 1 gives every member `NoVerdict` with phase `unknown`; one whose report has a Failure entry and exits 1 has no member `NoVerdict` and no member record. A stream over 8 MiB times the harness count stays refused with `kani_output_over_limit`, and an unread stream with `kani_output_unread`, with no evidence and no record. Two otherwise compatible requests whose `home_directory` differs (one `/h/u`, one `/h/v`, or one absent) start two processes; two with the same `home_directory` start one, and their members' excerpts of the shared output are byte-identical. | Test (TC-043) |
| FR-017-AC-37 | Over single-run launcher stand-ins that exit 1, print `Checking harness proofs::check...` and `CBMC failed with status 64` on stdout and `Unknown option: --no-such-option` on stderr, and export a report whose one result `proofs::check` is `Failure` with no checks and whose one `error_details` entry for `proofs::check` has the exit status shown: `exit_code_64` is `Inconclusive` `FailedWithoutCounterexample` with `failureCause` `{ "kind": "exit_code", "code": 64 }` and a `diagnostics` record of phase `unknown` whose stderr excerpt holds `Unknown option: --no-such-option`; `exit_code_15` has `code` 15; `exit_code_0` has `code` 0; `exit_code_-1` has `code` -1; `exit_code_2147483647` has `code` 2147483647; `exit_code_-2147483648` has `code` -2147483648; `out_of_memory` is `{ "kind": "out_of_memory" }`; `timeout` is `{ "kind": "timeout" }` and stays `FailedWithoutCounterexample`; `cbmc_exploded` is `{ "kind": "unknown", "exitStatus": "cbmc_exploded" }`; `exit_code_`, `exit_code_064`, `exit_code_+64`, `exit_code_-0`, `exit_code_2147483648`, `exit_code_64x` and `EXIT_CODE_64` are each `unknown` with that value as `exitStatus`; a 64-byte ASCII value is `unknown` with all 64 bytes, a 65-byte and a 100-byte ASCII value are `unknown` with their first 64 bytes, and a value whose 64th byte falls inside a 4-byte character is cut before that character; with crate directory `/h/u/ws/crate` in the request, the value `/h/u/ws/crate/x` is `unknown` with `exitStatus` `<CRATE_DIR>/x`, a value holding an ANSI escape is `unknown` with the escape removed, and the value `killed pid 4242 after 3.5s` is `unknown` with `exitStatus` `killed pid <PID> after <DURATION>`. Every one of these evidences carries a `diagnostics` record. | Test (TC-027) |
| FR-017-AC-38 | A single-run stand-in that exits 1 and exports a `Failure` report listing a failed assertion check with no playback on the console, whose entry for the harness has exit status `properties_failed`, is `FailedWithoutCounterexample` with `failureCause` `{ "kind": "properties_failed" }` and no `diagnostics` member. The same report with no `error_details` member, with an entry that names another harness only, with two entries naming the harness, with an entry whose `exit_status` is null, or whose one result names no `harness_id`, is `FailedWithoutCounterexample` with neither a `failureCause` nor a `diagnostics` member. An entry with exit status `exit_code_64` beside a verified or cover-unsatisfied report with exit 0, or beside a falsified (its playback printed) or unwind-bound-exhausted report with exit 1, leaves that outcome unchanged with no `failureCause` member; a `NoVerdict` run (a success report beside exit 1 with that entry, or no report), a timed-out run and a memory-exhausted run have none either. A report whose `exit_status` is the number `64`, and one whose `exit_status` is the string `"\ud800"` (a lone surrogate escape), each stay refused as malformed with no evidence. A rustdoc `compile_fail` example on `KaniFailureCause` that calls `serde_json::from_str` for it fails to compile, beside a compiling control that calls `serde_json::to_string` on the same value. | Test (TC-027) |
| FR-017-AC-39 | A batch stand-in of members `a::check`, `b::check`, `c::check`, `d::check` and `e::check` whose process exits 1 and whose report has `a::check` `Success` with a passing assertion, every cover satisfied and no exit status, `b::check` `Failure` with no checks and exit status `exit_code_64`, `c::check` `Failure` with no checks and exit status `timeout`, `d::check` `Failure` listing a failed assertion with no playback block headed for its path and exit status `timeout`, and `e::check` `Failure` listing a failed assertion with no playback block headed for its path and exit status `properties_failed` (the entry real Kani writes for a failed assertion), gives `a::check` `Verified` with no `failureCause`; `b::check` `FailedWithoutCounterexample` with `{ "kind": "exit_code", "code": 64 }` and a `diagnostics` record of phase `unknown` holding the group's excerpts; `c::check` inconclusive timed out naming T, with no `failureCause` and no `diagnostics`; `d::check` `FailedWithoutCounterexample` with `{ "kind": "timeout" }` and a `diagnostics` record; and `e::check` `FailedWithoutCounterexample` with `{ "kind": "properties_failed" }` and no `diagnostics` member. The same group whose report holds two entries for `b::check`, one `timeout` and one `exit_code_64`, gives `b::check` inconclusive timed out with no `failureCause`, the timeout rule reading the entries as before. | Test (TC-043) |
| FR-017-AC-40 | The cause never feeds classification: three single-run stand-ins with the same `Failure` report, no checks and the same exit, whose entries give `exit_code_64`, `out_of_memory` and `cbmc_exploded` and whose streams differ, classify to the same outcome, checks, SUCCESS count and playback, and their evidence is equal in every field but `failureCause`, `diagnostics`, `memory` and the report-path argument; the cause is the only input of the FR-029 terminal value that differs: `exit_code_64` and `cbmc_exploded` give `Failed`, equal to the terminal value of the same evidence with `failureCause` and `diagnostics` absent, and `out_of_memory` gives `Incomplete(ResourceExhausted)` (IR-848, FR-029-AC-32). In the `make kani` lane, a generated harness in a crate whose manifest carries `[package.metadata.kani]` with `unstable = { unstable-options = true }` and `flags = { cbmc-args = ["--no-such-option"] }`, its option vector unchanged, is run through `execute_kani_obligation`: the run exits unsuccessfully, exports a report and is `Inconclusive` `FailedWithoutCounterexample` with `failureCause` `{ "kind": "exit_code", "code": 64 }` and a `diagnostics` record whose stderr excerpt holds `Unknown option: --no-such-option`. | Test (TC-027, TC-040) |
| FR-017-AC-41 | Every `KaniScalarNativeError` variant has a `code()` that is a total `&'static str` from exactly this set: `invalid_request`, `artifact_package`, `snapshot_io`, `kani_execution`, `proof_not_verified`, `oracle_stop`, `native_launch`, `dependency_lock`, `native_result`, `snapshot_changed`. The set is closed and the codes are pairwise distinct. The type is `#[non_exhaustive]` (a rustdoc `compile_fail` exhaustive match without a wildcard arm, beside a compiling control with one), and `class()` returns a closed `KaniScalarNativeErrorClass` (a compiling exhaustive two-arm control with no wildcard, and no `#[non_exhaustive]` on it). For a `Kani` error the code is `kani_execution` for every nested refusal. | Test (TC-027) |
| FR-017-AC-42 | `class()` is `CompletionRefusal` for `invalid_request`, `artifact_package` and `oracle_stop`, and `EnvironmentFault` for `snapshot_io`, `native_launch`, `dependency_lock`, `native_result` and `snapshot_changed`. For `proof_not_verified` it is `CompletionRefusal` for evidence outcome `Falsified`, `CoverUnsatisfied`, and `Inconclusive` `MissingCoverSummary`, `VacuousProof`, `UnwindBoundExhausted` or `FailedWithoutCounterexample` with no `failureCause` or `properties_failed`, and `EnvironmentFault` for `Cancelled`, `Inconclusive` `TimedOut`, `MemoryExhausted`, `NoVerdict` or `WitnessDisagreed` (IR-1022: the two phases of one harness contradicted each other, so the tool, not the property, is at fault), and `FailedWithoutCounterexample` with a `failureCause` other than `properties_failed`, and for the internal inconsistency of outcome `Verified`. For `kani_execution` it is `CompletionRefusal` for nested `HarnessNotInCrate`, `HarnessProvenanceMismatch`, `BoundTotalityAssertionMismatch`, `OutputOverLimit` and `PlaybackForNonMember`, and `EnvironmentFault` for every other nested refusal. Real errors produced by the runner for the request-mismatch, oracle-stop and falsified-proof causes are refusals; a real single run cancelled by its source and one stopped by its wall-clock timeout are faults, as are the injected staged-lock mismatch, snapshot-change, native-launch and malformed-helper-output causes. | Test (TC-027) |
| FR-017-AC-43 | `NativeResult` is produced only for the helper's malformed, missing or unsupported structured result; a malformed helper result is an `EnvironmentFault`, and no identity encoder runs in the paired runner. | Test |
| FR-017-AC-44 | The code table and the mapping to class are frozen: a test lists every variant with its expected code and its mapping to class (one class for a fixed variant; for `proof_not_verified` the class of each `KaniRunOutcome`, `KaniInconclusiveReason` and `KaniFailureCause` value; for `kani_execution` the class of each nested refusal), fails if a variant, outcome, reason, cause or nested refusal exists that the list lacks or if a code value or a mapped class differs, and fails if two variants share a code. Adding a variant, code, class or mapping entry is a spec change to the "Scalar native error discriminant" section made together with that table. The nested `KaniExecutionRefusal::code()` of `OutputOverLimit` and `OutputUnread` is unchanged. | Test (TC-027) |
| FR-017-AC-45 | For a genuine routed scalar package, the receipt carries no `DigestRecord`, `ScalarProofContentIdentity` or generated-content digest. The staged path and byte set, exact supplied limits and native observation remain available through their owning read-only receipt fields. | Test |
| FR-017-AC-46 | For a genuine routed `x + 1` package the captured staged set contains exactly these ten paths in UTF-8 byte order: `Cargo.lock`, `Cargo.toml`, `claim-map.json`, the admitted `kani-obligations/<module>.json` record, `observer/Cargo.lock`, `observer/Cargo.toml`, `source-maps/lib.json`, `src/bin/ir791_native.rs`, `src/lib.rs` (harness), and `src/oracle-artifacts-lib.rs` (emitted library). All four original emitted artifacts, harness and record compare byte-identically under the rename map. Removing, renaming, duplicating or changing one byte of any entry yields a typed failure and no receipt. Non-UTF-8 runner-read bytes in either lock, observer manifest or adapter yield `Snapshot` / `snapshot_io` / `EnvironmentFault` and no receipt. | Test |
| FR-017-AC-47 | Two receipts for the same package and harness with different operands, different `ScalarLimits` and different native outcomes retain the same staged path and byte set; each receipt retains its own operands, limits and outcome. This holds for the swapped-operand runs of FR-017-AC-31. | Test |
| FR-017-AC-48 | The receipt exposes read-only the ordered staged `(path, bytes)` entries captured before execution, including both manifests, both independently generated locks, the source map and canonical adapter. All ten entries remain sealed and compared across both execution boundaries. They remain readable after the runner removes the private snapshot; no accessor reads the filesystem. `Drop` is a best-effort backstop only. A failure to remove the snapshot directory changes neither verdict nor entries and appears only in read-only `cleanup_diagnostic()`; successful cleanup leaves that diagnostic empty. The receipt has no constructor, deserializer or setter for the entries. | Test |
| FR-017-AC-49 | For consumer-owned byte comparison, the CG receipt exposes the original emitted `Cargo.toml`, `claim-map.json` and `source-maps/lib.json` at their own paths, emitted `src/lib.rs` as `src/oracle-artifacts-lib.rs`, retained harness as `src/lib.rs`, and retained record as `kani-obligations/<module>.json`. A CG test compares these entries byte for byte with the original routed artifacts, harness and record; a changed byte or path is detectable without a digest. The driver-owned refusal and no-claim behavior is verified under FR-032-AC-4, not credited by this CG test. | Test |
| FR-017-AC-50 | The `NativeMeterObservation` of a receipt exposes read-only the `ScalarLimits` the native meter was constructed with. They are read back from the native invocation's own output, not copied from the request: a test seam that makes the adapter report a well-formed but different limit value makes the helper's structured result unsupported in FR-017-AC-43's sense and yields `NativeResult` / `native_result` / `EnvironmentFault` and no receipt. For an accepted request the request limits, the meter-observed limits and `scalar_limits()` are equal, and the meter-observed limits are unchanged after the snapshot directory is gone. The receipt has no setter or constructor for them (IR-857). | Test (TC-027) |
| FR-017-AC-51 | A consumer compile test names and constructs `filament_contract_codegen::ScalarLimits` using only codegen crate paths, a typed accessor to `KaniScalarNativeRequest::scalar_limits` compiles with that same return type, and assignment to the owning `filament_exact::ScalarLimits` compiles without conversion, wrapper or compatibility shim. The CG public name and field shape remain unchanged. Planned with IR-17 kernel adoption. | Test |
| FR-017-AC-52 | Production emitted bytes and feature-free exact dependency remain unchanged. The isolated private observer uses resolver 2 and its sole example compiles the single canonical adapter in place through `../src/bin/ir791_native.rs`, with runtime `exact` exposed only by a dev-dependency and kernel `test-support` enabled nowhere; no wrapper, copied source, symlink, normal/build logging edge or CLI feature override is allowed. Native invocation explicitly names `observer/Cargo.toml` and the example; the real production proof retains its harness, ordered options, claims, covers, bounds and backend gates. Production library/proof target validation succeeds, and the observer's output supplies the limits read from its `Bounds` and storage owner. | Test |
| FR-017-AC-53 | RETIRED WITH REPLACEMENT FR-017-AC-62. The source-identity comparison is withdrawn; the independently resolved package, repository and version checks, typed refusal and complete staged-byte custody are specified by AC-62. This identifier remains in trace history without active coverage credit. | Inspection |
| FR-017-AC-54 | RETIRED, no replacement (ADR-007). It specified diagnostics of the namespace owner's init-pidfd confirmation poll; the namespace owner was removed by IR-1510, so there is nothing left to observe. The code and the two tests tagged FR-017-AC-55 (in `namespace.rs` and `execute.rs`) were deleted with it by IR-1510. | Not applicable |
| FR-017-AC-55 | RETIRED, no replacement (ADR-007). It specified diagnostics of the namespace owner's init-pidfd confirmation poll; the namespace owner was removed by IR-1510, so there is nothing left to observe. The code and the two tests tagged FR-017-AC-55 (in `namespace.rs` and `execute.rs`) were deleted with it by IR-1510. | Not applicable |
| FR-017-AC-56 | RETIRED, no replacement (ADR-007). It specified diagnostics of the namespace owner's init-pidfd confirmation poll; the namespace owner was removed by IR-1510, so there is nothing left to observe. The code and the two tests tagged FR-017-AC-55 (in `namespace.rs` and `execute.rs`) were deleted with it by IR-1510. | Not applicable |
| FR-017-AC-57 | Implemented (IR-917; the non-V2 refusal is exercised with a StateFrame harness, the check being one variant test shared by every non-V2 kind; tests in `src/kani/run/execute.rs` (`concrete_playback_refuses_unsealed_sources_and_bounds_the_launch`, `concrete_playback_parser_pairs_the_exact_test_and_summary`) and `tests/it/kani_obligations_v2_clause_controls.rs` (`the_playback_entry_launches_only_for_the_sealed_artifact_with_one_appended_test`)). The public `execute_kani_concrete_playback(&KaniExecutionRequest, &KaniConcretePlayback) -> Result<KaniConcretePlaybackOutcome, KaniExecutionRefusal>` accepts only a seal-validated V2 clause harness; a Contract, Scalar, StateFrame or Collection harness refuses before launch as `ConcretePlaybackUnsupportedHarness { harness_path }`. For an accepted harness, `test_name` is the exact libtest `module::function` path and `appended_test` is one complete parseable `#[test]` function. Invalid retained V2 harness provenance refuses as `HarnessProvenanceMismatch`; a missing, duplicated, malformed, wrong-module or wrong-function appended test, an absent or unreadable `src/lib.rs`, or source from which removing the one exact appended byte span does not restore the unique full sealed rust artifact (header, oracle source and module) byte for byte refuses as `ConcretePlaybackSourceMismatch`. That span sits immediately before the generated module's closing brace, outside the proof function, and includes the complete test attributes, signature, body and separators; altering oracle bytes outside the module also refuses. Each refusal precedes backend launch and confers no proof credit. | Test (TC-027) |
| FR-017-AC-58 | For admitted concrete playback CG runs `kani playback --lib -Z function-contracts -Z concrete-playback -- <test_name> --exact --nocapture` through the owned bounded launcher with the request installation, target directory, cancellation handle and identity wall-clock ceiling. The launcher also enforces `min(identity memory ceiling, 16 GB)` on the process group (FR-028-AC-21): an over-limit playback is `MemoryExhausted` with its sampled process-group peak, not a proof verdict. `--lib` selects one library test target, and `-Z function-contracts` repeats the proof compilation option as Kani requires. Stdout and stderr retain the existing one-harness limits and over-limit/unread typed refusals. A concluded process returns `Completed { succeeded, exit_code, stdout, stderr, memory }`; timeout, memory exhaustion and cancellation return distinct outcomes with owned teardown. No result is a Kani proof verdict or changes the prior sealed proof identity. | Test (TC-027) |
| FR-017-AC-59 | Implemented (IR-917; the same tests). A successfully exited concrete-playback process yields `Completed { succeeded: true, .. }` only if its bounded stdout has one intact exact libtest pass line for the selected test (plain `test <name> ... ok` or expected-panic `test <name> - should panic ... ok`) and exactly one compatible summary `test result: ok. 1 passed; 0 failed;` from the selected library target. A zero-match success, a pass line with no summary, another or duplicate summary, another test name, or `--nocapture` text interleaved through the selected pass line refuses as `ConcretePlaybackTestNotObserved { test_name }`; the parser fails closed rather than inferring a pass from partial text. An unsuccessfully exited process remains `Completed { succeeded: false, .. }` with its actual exit code and bounded streams, but that outcome alone never attributes a generated assertion failure: build/dependency failure, another failing test and pre-test crash are possible, and a caller must independently identify the selected generated check before claiming its failure. Neither outcome is a proof `Falsified` verdict. | Test (TC-027) |
| FR-017-AC-60 | Implemented (IR-917; refs FR-015-AC-41 and FR-015-AC-151; the tests are `tc_027_kani_playback_at_999_*` of `tests/it/kani_obligations_v2_clause_controls.rs`). Through the public `execute_kani_concrete_playback` entry and an installed Kani backend, a healthy V2 clause playback test reports its selected test as passed, and the `amount + 2` subject mutant's `amount_current = 999` playback executes the same sealed generated result assertion, observes its message `the produced V2 Boolean result agrees with the independent checked condition` and reports the selected expected-panic test as passed. Both installed runs use the same `-Z function-contracts` compilation option as the sealed proof, retain their bounded stdout/stderr and memory observations, and confirm owned teardown (after each run no live process has the run's target directory or the exact playback test name on its command line, asserted by `assert_no_process_of_playback`; `the_teardown_check_sees_a_live_process` proves the check fails while such a process lives; both are recorded in the qualification file). The mutant also retains FR-015-AC-41's separate unconstrained two-phase run, whose witness phase gives the Falsified verdict and in-domain counterexample. Stand-ins alone, a raw process exit or a hand-restated check do not satisfy this control. IR-1022 evidence ruling: the installed concrete playbacks above stay required; the mutant's separate unconstrained two-phase run (proof phase, then witness phase giving `Falsified` and an in-domain counterexample) is the symbolic-proof part, and the exhaustive concrete enumeration of FR-015-AC-132 failing at input 999 (and at no other value) is accompanying enumeration evidence, not a Kani proof (FR-017-AC-64); that run is FR-015-AC-151 (IR-1509). | Test (TC-027) |
| FR-017-AC-61 | A run whose process exited successfully and whose backend reported success with zero successful checks is inconclusive with the vacuous-proof reason, never verified, except that a non-collection precondition harness with no assertion is decided by its cover summary. A collection precondition is identified by the typed V2 clause identity's precondition kind and admitted collection-quantifier marker even if its generated assertion is missing. Its sealed identity retains the unique artifact-relative line of the FR-015-AC-99 Boolean-completion assertion and carries no generated-source digest or equivalent fingerprint. Before any launch, the single-run, library-target and batch entries reject an invalid seal as `HarnessProvenanceMismatch`, a crate without a byte-identical occurrence of the sealed generated source as `HarnessNotInCrate`, and an absent or different assertion at the bound source line or multiple byte-identical occurrences as `BoundTotalityAssertionMismatch`; any such batch member refuses the whole call. A valid-seal source change retaining the bound line but absent from the original crate is `HarnessNotInCrate`, while a wrong bound line with the original source present is `BoundTotalityAssertionMismatch`. With intact source, the unique occurrence's preceding `src/lib.rs` lines convert the artifact-relative assertion line to its actual crate line. A satisfied cover verifies only when the report has a successful class-`assertion` check at that exact `src/lib.rs` file and converted line. Zero such checks, including a report with successful unrelated checks or only satisfied covers, is inconclusive with the vacuous-proof reason, never verified. The replacement controls remain Planned until final reviewed-head Kani evidence and native FSL clause equivalence are recorded. | Test (TC-027) |
| FR-017-AC-62 | Both package locks are independently freshly resolved by the bounded offline workflow, without copying a parent/other lock or substituting a cached resolution. In each staged lock, exactly one entry for each owning `filament-contract-runtime` and `filament-exact` package names its authoritative `agent-ix/filament-contract-runtime` or `agent-ix/filament-exact` repository and supplies a valid Cargo package version. For each package, the production and observer locks agree on the literal package name, repository name and version; source URL query and fragment values are not comparison keys. The independent observer regression checks both literal package names, repositories and versions without deriving its expectations from the renderer's list or codegen's build lock. An unreadable lock, missing or duplicate owning package, unexpected or missing repository, missing or invalid version, or cross-lock repository/version disagreement yields `DependencyLock` / `EnvironmentFault` and no receipt. Both manifests, locks and every other AC-46 entry remain sealed and compared as a complete path/byte set before proof, after proof and after native execution; mutation/replacement or an extra file anywhere in either package yields a typed failure and no receipt. Snapshot cleanup retains all ten measured entries for byte-for-byte comparison, including when cleanup reports a diagnostic. | Test (TC-027) |
| FR-017-AC-63 | Decision D1 of IR-1436. The current K0 measurement series shares one absolute 30-minute deadline, including both proof and witness phases. Clauses (a) to (f) are covered over launcher stand-ins (IR-1022, #776); the installed-Kani controls of FR-015-AC-41, AC-119 and AC-126 for the `Int[0, 1000]` clause are FR-015-AC-151 (IR-1509), which runs this two-phase protocol through CG's runner in a 24 GiB cgroup (an earlier run of the clause at the 600 second ceiling in a 16 GiB scope ended `TimedOut` in the proof phase for the healthy clause, peak 13.2 GB, and for the exact-999 mutant, peak 13.4 GB, before the IR-1022 tractability work; no fit in 16 GiB is claimed), and the exhaustive concrete enumeration of FR-015-AC-132 stays enumeration evidence, not a proof (FR-017-AC-64). Over launcher stand-ins that return real-shaped reports, the run of one harness is two-phase, and each launch's evidence records its argument vector and the ceilings the launcher was given (the identity's memory ceiling and wall clock, per harness). (a) A proof report with a failed assertion check, then a witness report that fails the same check class and location and prints a playback: `Falsified` carrying that playback verbatim, with two launches whose argument vectors are the identity's literal proof vector and literal witness vector and whose recorded ceilings are equal (the evidence records no crate or target directory, so their equality across the launches is not asserted and stays planned). (b) The proof run fails an assertion and the witness run: verifies; fails the same class at another location; fails the same location in another class; fails the matching check and one more; or fails a set differing from a two-check proof set: each is `Inconclusive` with `WitnessDisagreed`, never `Verified`, and never `Falsified` from the proof run alone. A witness run that reports cover-unsatisfied, or a failed unwinding assertion, is `WitnessDisagreed` too. (c) A witness stand-in that overruns the wall-clock ceiling, one whose report states the exit status `out_of_memory`, and one that would finish with a verifying report only at 1.5 times T: correct code kills the wall-clock overrun at the unchanged ceiling, so it is `Inconclusive` with `TimedOut`, the `out_of_memory` report is `FailedWithoutCounterexample` with cause `out_of_memory` (FR-028-AC-25), with no third launch and with recorded ceilings equal to the proof launch's; a runner memory stop in either phase is `Inconclusive(MemoryExhausted)` and preserves the proof phase evidence; the `out_of_memory` witness is held by `a_witness_report_stating_out_of_memory_is_failed_without_counterexample` (which also asserts the equal ceilings and a control with no such status that stays `WitnessDisagreed`) and the SIGKILL no-report witness by `a_witness_phase_killed_by_the_environment_is_no_verdict`; a mutant that raises a ceiling for the witness lets the 1.5 times stand-in finish and yields `WitnessDisagreed` (or another verifying outcome) with a recorded ceiling larger than the proof launch's, which fails the case. A witness launch cancelled by its source is `Cancelled`; one that exits unsuccessfully with no report is `NoVerdict`; one whose report is refused, or whose launch is refused, refuses the run with `KaniExecutionRefusal::WitnessPhaseRefused` (below) retaining the proof evidence. (d) The proof run fails only an unwinding assertion, and a second proof report that fails an unwinding assertion beside an assertion: each is `UnwindBoundExhausted` with exactly one launch. A proof Failure entry listing no failed check is `FailedWithoutCounterexample` with exactly one launch. (e) A batch of three members whose proof report fails only the middle member: the outer members are classified from the proof report and the middle member alone gets a witness launch, which is a group of one and so a single witness run (a single witness run that exceeds its wall-clock ceiling is `Inconclusive` with `TimedOut`, as in (c), never `WitnessPhaseRefused`). A batch of four members whose proof report fails the two middle members, with equal witness vectors and ceilings: they form one real witness group, and when that group exceeds its outer wall-clock bound the group is refused with `BatchTimedOut`, so the result is `WitnessPhaseRefused` wrapping that group refusal and both held members' proof evidence in member order, with the outer members' results unchanged; a mutant that returns the raw group refusal, or drops either member's proof evidence, fails this case. (f) A verified proof run, a cover-unsatisfied one and a no-report failed one each make exactly one launch (`Verified`, `CoverUnsatisfied`, `NoVerdict`), and no argument vector of any run holds `concrete-playback` except the witness launch. Mutants that these cases can fail: classify at the proof phase (caught by (b), whose witness does not reproduce); compare only class (caught by the same-class-other-location witness of (b)) or only location (caught by the same-location-other-class witness) or neither (caught by every (b) case); accept a superset witness (caught by the matching-plus-one case); launch the witness after (d) or (f) (caught by the launch counts); raise a ceiling for the witness run (caught by the 1.5 times wall-clock stand-in and by the recorded ceilings of (a) and (c)); swap the vectors (caught by (a)'s literal vectors); classify a proof-phase batch member as lacking a counterexample (caught by (e)). The installed-Kani controls of FR-015-AC-41, AC-119 and AC-126 run the same two-phase protocol and need IR-844 (filament-exact) for the memory fit of the traced meter harnesses; this stand-in criterion does not. | Test (TC-027) |
| FR-017-AC-64 | Implemented (IR-1022 specified, IR-1509 delivered; refs FR-015-AC-132, FR-029, FR-029-AC-6 and FR-030; `enumeration_record`, `render_record` and `assert_record_wording` of `tests/it/kani_obligations_v2_clause_controls.rs` print and check the record). The exhaustive concrete enumeration of FR-015-AC-132 is not a Kani run: it makes no launch, adds no field to `KaniExecutionEvidence`, has no `KaniRunOutcome` and no `KaniOutcomeKind`, and reaches neither the FR-029 map nor the FR-030 map, so it yields no terminal value and in particular never `Proved`, `Refuted` or `Tested`: every FR-029 `Proved` row needs a Kani run outcome (`Verified`, the vacuous-proof reason or `cover-unsatisfied`), and the ordinary map returns no `Tested` (FR-029-AC-6). Its test asserts and prints one enumeration record with the fields `evidence_kind` equal to `exhaustive_concrete_enumeration`, `symbolic_proof` equal to `false`, `domain` equal to `Int[0, 1000]`, `domain_size` equal to 1001, `sequence_exact` (true only when the values visited are exactly 0, 1, ..., 1000, each once, in ascending order), `checked` (values evaluated), `passed` (values that passed), `failing_inputs` (every failing value in ascending order, empty when none) and the clause identity. The enumeration is accepted only when `sequence_exact` is true, `checked` and `passed` both equal 1001 and `failing_inputs` is empty; a mutant is told apart by its exact `failing_inputs` set. Wording is checked on two surfaces, the printed record and the status column of the FR-015-AC-132 and FR-017-AC-64 rows of the matrix (`spec/kani/matrix/tests.md`): each says `enumeration evidence` and contains none of the tokens `Proved`, `proved`, `Verified`, `verified` or `Kani proof`, including inside a negation; criterion text elsewhere is not checked. A record renderer that prints any listed token, or sets `symbolic_proof` to `true`, fails the record assertions. The earlier measured symbolic runs (16 GiB, 600 s, before the IR-1022 tractability work) keep their own classification: the healthy clause and the exact-999 mutant were each `Inconclusive` with `TimedOut`, which maps to `Incomplete(IncompleteCause::TimedOut)` (FR-029); the enumeration neither upgrades nor replaces that value. The later installed runs of the same clause through CG's runner (FR-015-AC-151, IR-1509) are Kani run outcomes with their own classification, and the enumeration record does not stand in for them. | Test (TC-025) |
| FR-017-AC-65 | Met (IR-1510; ADR-007). The launcher is started as the leader of a new process group, so the group id a launcher stand-in reports for itself equals its own process id and differs from the group id of the calling test process, by a call that exists on Linux and macOS. A stand-in left in the caller's group reports the caller's group id and fails. | Test (TC-043) |
| FR-017-AC-66 | Met (IR-1510; ADR-007). When the wall-clock timeout elapses, a launcher stand-in that has started a descendant in its group (and a grandchild of that descendant) and does not exit is killed together with every one of them, and the run returns `TimedOut` within the timeout plus the return allowance `RETURN_ALLOWANCE` of 1 second (the capture drain limit `STOP_DRAIN_LIMIT` of 100 ms, the poll interval `LAUNCHER_POLL_INTERVAL` of 20 ms and scheduling slack). A descendant that wrote a heartbeat file stops writing it. Signalling only the launcher's own process id leaves the descendant running and fails the control; a wait on the descendants before returning, with a descendant that holds the output pipe for 5 seconds, exceeds the allowance and fails it. The group kill refines FR-017-AC-17 (which has the whole group killed on a timeout) with the return bound; FR-017-AC-14 and FR-017-AC-24 state the same kill for the output limit and for a launcher that exits on its own. | Test (TC-043) |
| FR-017-AC-67 | Met (IR-1510; ADR-007). A structural scan of the non-test, non-comment source files of `src/kani/run/` (`#[cfg(test)]` modules, comments and `#[doc]` attributes excluded) finds none of the tokens `bwrap`, `bubblewrap`, `unshare`, `CLONE_NEW`, `pidfd`, `procfs`, `/proc` and `namespace`, including inside a string such as `Path::new("/proc")`. Kani memory containment is owned by the shared process runner and its host cgroup; it does not construct a namespace or source-tree sandbox. Before IR-1510, `namespace.rs`, the pidfd confirmation in `owners.rs` and the `memory.rs` procfs sampler failed the scan; they are deleted. The scan is `tests/it/kani_run_scan.rs`, run by `cargo test` and so by `make ci`. | Analysis (TC-043) |
| FR-017-AC-68 | Met (IR-1510; ADR-007). When the run kills the launcher's process group, it signals the group before it reaps the launcher, so the unreaped launcher still reserves the group id while the signal is sent (`launch.rs` reads the wait status with `waitid` and `NOWAIT` first, and the `LaunchTeardown` seam in `owners.rs` records the order). A seam in the launch test records the group signal and the reap in order; a mutant that reaps the launcher first and signals the group after records the reap first and fails the control. | Test (TC-043) |
| FR-017-AC-69 | An opt-in installation observer receives exactly one synchronous borrowed view per actually started proof or witness launcher process returning a bounded outcome, after bounded stream capture and bounded report read and before classification. The runner retains the original launcher PID; pre-spawn deadline/cancellation stops and errors without a bounded result emit zero events. A group supplies one view with its original ordered selections; proof and witness launches supply separate phase-labelled views. Completed launches expose original separate stdout/stderr bytes, including non-UTF-8, original bounded report bytes or typed report-read refusal, exit outcome, arguments, execution paths, applied ceilings and observed memory. Refused streams expose no truncated prefixes. An observer error on otherwise admissible completed output yields typed `Capture` with no classification, dependent witness, retry or successful receipt. A simultaneous original stream/report or stopped-group refusal yields `CaptureRefused` retaining that typed refusal, its stable code and the separate persistence error. A simultaneous single-run stop yields `CaptureStopped` retaining the original typed cancellation source or timeout outcome, memory, applied ceilings and separate persistence error, without successful evidence. Witness capture failure retains prior proof evidence in the existing witness-phase wrapper. Report-file cleanup precedes observation even on report-read refusal. Observer absence preserves the existing path and result. Distinct observer owners do not share a launcher group; cloned owners can share. Stand-ins check original bytes, actual-start zero/one events, both phase plans, group counts, all collision outcomes, cleanup and no retry. Existing process ownership, cancellation, stream/report admission and classification remain authoritative. | Test (TC-027, TC-043) |
| FR-017-AC-70 | The original native Twin frame capture recipe has one source compiled both inside the default integration frame module and behind the root library's default-off test-support facade. Default TC-035 and sibling module paths remain compiled without requiring a feature on the linked library. Downstream callers see only narrow functions returning existing native harness/producer types; Twin stays private and the feature-only parser dependency uses the same selected FSL pin. The recipe generates the original native-emitted frame harness with caller ceilings and unchanged subject/unwind, supplies original subject/compiled-source bytes, and parses genuine playback with the actual harness and module as refusal source/context under explicit decoder bounds. Forbidden and permitted native invocations use the original admitted draw values, preserve actual pre/post values and unchanged full transcript, and call the existing typed Twin producer. No recipe function starts a backend, copies a model, fabricates an index or supplies a wire codec. Default integration, feature-enabled library without dev dependencies and Driver's dev-only feature consumer compile separately; ordinary production dependencies leave the feature off. Component controls distinguish exact/one-short decode bounds, malformed draw shape, original producer refusal and independent native invocations; they confer no authentic backend evidence. | Test (TC-035) |
| FR-017-AC-71 | Before any Kani or CBMC proof, witness, batch or playback launcher launch, Codegen validates the complete Kani and CBMC release pair against the tested list in `tools/kani-toolchain.mk`. It makes a fresh observation while selecting the launcher for this invocation and an independent fresh observation immediately before launch; both complete pairs must be equal and listed. No cached observation authorizes a launch. An absent, malformed, unlisted or unequal pair is a typed refusal naming expected and observed releases, and a stand-in launch marker remains absent. A caller deadline or cancellation that stops either probe remains that caller stop and emits no proof-launch observation; a probe-owned limit, launch error or unusable output before both observations pass is typed unsupported/unavailable with the probe phase and cause. Loss of the proof launcher after both observations pass is a failed proof launch, not a version-preflight refusal. `make tools`, run validation and evidence use the same policy; evidence retains the exact pair validated for that launch. Native refinement uses its caller-supplied executable/version context (FR-028-AC-24) and does not claim Kani/CBMC launcher validation. | Test (TC-027, TC-039) |
| FR-017-AC-72 | Staging a standalone Cargo package with one usable Rust library preserves its manifest, declared edition and present lockfile. Identical copies have the same SHA-256 digest regardless of root, creation order, or timestamps. Changing a copied path or its bytes changes the digest. The private copy is read-only and independent of subsequent changes to the original. Staging leaves the original files and directories intact. | Test (TC-027) |
| FR-017-AC-73 | Snapshot staging exposes typed refusals distinguishing invalid or unavailable manifests, a missing or unsupported library target, unsupported workspace or external local inputs, unsafe entries, size limits and host I/O. Refusals expose no usable snapshot. | Test (TC-027) |
| FR-017-AC-74 | The user-library Kani entry executes the generated harness from a separate package. Cargo resolves `::filament_user_crate` exclusively to the copied dependency, independently of the original package name, library target name and any colliding declarations in the user's source. A present lock seeds the separate proof package, and its copy in the snapshot remains unchanged. Snapshot failure prevents launch, and a changed snapshot yields a typed run refusal without evidence. | Test (TC-027) |
| FR-017-AC-75 | A generated proof of a user's library runs only inside a Linux filesystem and network boundary: writes are permitted in the staged proof package and its target directory, all other visible filesystem paths are read-only, and network access is unavailable. The existing bounded process-group memory, timeout and cancellation controls remain in force around that launch. If the boundary cannot be established, the run is refused with a typed cause before Kani starts. User-library proofs are supported on Linux; other platforms refuse them before launch. | Test (TC-027) |
| FR-017-AC-76 | A concrete function-run report states the named trust assumption `user_code_runs_as_written`: the linked user's code is the subject and runs as written; runtime controls protect the machine and against mistakes, not deliberate deception. The runner accepts an observation only after normal function return and a single complete bounded JSON record tied to the parent-chosen run value; it never treats stdout or stderr as result data. Missing, malformed, partial, repeated, stale, or mismatched records and every abnormal process outcome yield no observation. Timeout, memory, output-limit and cancellation outcomes identify `prepare`, `build` or `run`; only `run` communicates that the user's function did not complete, while the earlier phases make no such assertion. Panic and exit without a record have distinct typed outcomes. The runner returns concrete observed values and makes no rule verdict; only the later Driver join may classify them. | Test (TC-027) |
| FR-017-AC-77 | The FR-060 contract-call entry in the existing `kani/run/execute.rs` execution subsystem runs one complete generated crate with no `--harness`, `--exact` or other harness filter, using that subsystem's pinned-version admission, bounded launcher, cancellation, capture and report-classification path. The existing selected-harness `execute_kani_obligations` path cannot authorize a stub: the pinned Kani 0.68 selected-harness behavior skips contract verification, and TC-074 confirms the selected-caller control is rejected. Before launch, the sealed inventory names every generated Kani harness in the staged crate, distinguishing contract proofs, caller harnesses and unrelated harnesses, and every call-site occurrence affected by `stub_verified`; it binds exact generated-contract identities, typed assumption entries, staged crate bytes, checked source-package lock identity, generated `Cargo.lock` digest, resolved Rust target path/kind/triple/instance and invocation identity. After launch, every inventoried harness has exactly one attributable report entry from that invocation and target; missing, duplicate, ambiguous, extra or unaccounted reports invalidate the aggregate. Every affected call occurrence is joined to its checked caller and exact generated contract, including repeated same-target occurrences, with one retained callee receipt per occurrence that also binds its checked alias/frame identity. One run set uses one unwind bound for every member; a mismatched bound refuses before launch and an exhausted bound cannot count as a verified receipt. The aggregate grants caller `Verified` only when every prerequisite contract proof and affected caller entry succeeds, all identity and typed assumption joins match, and each contract proof's non-vacuous premises cover the complete joint set of receiver, argument and relevant pre-call-state valuations reachable at each associated call site; marginal value coverage alone is insufficient. A failed prerequisite, wrong generated contract or alias/frame binding, stale or cross-invocation result, filtered run, target/lock/identity mismatch or incomplete occurrence inventory grants no caller `Verified`; ordinary per-harness and batch behavior remains unchanged. | Test (TC-074) |

## Dependencies

- **Upstream**: [FR-015](./FR-015-bounded-kani-obligations.md),
  [FR-022](../../routed/functional/FR-022-routed-generation.md), whose `generate_routed` is the source
  of the exact-scalar harness this requirement also runs,
  [FR-035](../../oracle/functional/FR-035-caller-text-admission.md), which supplies the distinct
  caller Text-admission harness and identity,
  [interface-001](../../core/functional/interface-001-codegen-api.md).
- **Downstream**: [TC-027](../matrix/TC-027-kani-execution-evidence.md),
  [TC-043](../matrix/TC-043-kani-batching-and-output-bounds.md),
  [FR-029](./FR-029-run-outcome-terminal-record.md), which maps the outcome to FSL's terminal value,
  [FR-016](../../replay/functional/FR-016-witness-native-replay.md), which decodes the counterexample
  this requirement retains.
