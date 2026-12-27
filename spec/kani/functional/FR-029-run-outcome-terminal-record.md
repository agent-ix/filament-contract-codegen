---
id: FR-029
title: "Map every Kani run outcome, paired with its replay settlement, to FSL's terminal value in one total match"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/ADR-002
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-013
    type: references
  - target: ix://agent-ix/filament-contract-ir/FR-031
    type: references
---
# FR-029: Map every Kani run outcome, paired with its replay settlement, to FSL's terminal value in one total match

## Description

The Kani adapter shall map every `KaniRunOutcome`, with its inconclusive reason or typed
cancellation source, paired with the settlement of that run's replay, to FSL's FR-331 terminal
value (`fsl_replay::TerminalValue`) in
one match with no catch-all arm ([ADR-002](../../decisions/ADR-002-backend-adapter-boundary.md)
Q3). The map is total over the pair (outcome, replay settlement), not over the outcome alone: a
falsified run's value is a function of both, because a counterexample is a refutation only once its
replay reproduces it. Every pair maps to exactly one terminal value, so every run item has exactly
one terminal record, as FSpec FR-331 requires.

This terminal map consumes the public replay result and refusal types. IR-595's
shared evaluation interface does not replace `fsl_replay::replay` or authorize
CG to evaluate the witness through RT's `exact` port, `fsl-eval`, or FSL checker
internals. The FSL reference adapter and any future evaluator implementation
are FSL-owned; the map retains the result's typed settlement and its existing
precedence.

The replay settlement is the result of replaying the falsified run's counterexample through
`fsl_replay::replay` (FSL ADR-013 C-09, ADR-011 T-13), read as one of:

- reproduced: the replay settled `WitnessSettlement::ReproducedWithEvaluatedWitness`;
- disagreement: the replay settled `WitnessSettlement::Inconclusive`, which always carries its
  `DisagreementCause` (`Verdicts`, `Witness`, or `NoValue` for a replay that completed no value);
- refused: `fsl_replay::replay` returned a `ReplayRefusal` that is not a fault, carrying that
  refusal's FSL catalog code (`ReplayRefusal::code()`);
- fault: an `InternalFault` anywhere in the error the replay path returned;
- CG defect: exactly the errors FR-029-AC-11 and FR-029-AC-16 list, including a decoded collection precondition totality falsification awaiting independent native evaluation, which this repository raised
  and which carry no FSL catalog code, including `ReplayPackageError::InvalidFunction`,
  `FrameReplayError::Name` and the `StateClauseReplayError` variants `Name`, `Transcript`,
  `Envelope`, `Document`, `MissingField`, `UndeclaredField`, `DuplicateField`, `OutOfDomain` and
  `UnsupportedOperationShape`, and a replay that settled `ReproducedWithEvaluatedWitness` in a
  category other than `violation`. FSL proves `violation` for every replay, so no FSL result is
  that state; only this repository's public `EvidenceFailureCause::Verdict` can state it, which
  makes it a CG defect (FR-016-AC-13: never a reproduced failure);
- setup refusal on data: a refusal of the replay setup that this repository reaches after the run
  was falsified, that is not a `ReplayRefusal` returned by `fsl_replay::replay`, and that carries
  a FSL catalog code: a `CallSiteRefusal` other than `Fault` (code from `CallSiteRefusal::code()`)
  and `DependencyLockError::Input` (code from `DependencyInputRefusal::code()`), each bare or
  wrapped in `ReplayPackageError`, `FrameReplayError` or `StateClauseReplayError`. A lock that repeats a dependency identity
  is one of these: FSL's `DependencyInput::new` refuses it as `DuplicateIdentity`, code
  `invalid_package` with cause `conflicting-definition`, and it arrives as
  `DependencyLockError::Input`.

The driver runs the Kani obligation and the replay, pairs the two and writes each item's terminal
record (FSL ADR-011 T-13); this repository provides the map and its typed inputs. For the existing
source-predicate map, a replay settlement accompanies a falsified outcome only, because it replays a
counterexample; every other ordinary outcome maps with no settlement. The IR-666 composite parity converter binds same-claim FSL reports for verified and falsified
shadows. IR-806 still owns their production invocation without relabelling verified input as a
counterexample settlement.

The map covers outcomes of runs only. An item that settles `unsupported`, `requires-bound` or
`invalid-request` settles at negotiation ([FR-019](../../routed/functional/FR-019-capability-settlement.md)), with a
warning naming its capability kind from `filament.capability-kind/v1` (FSpec FR-290) for
`unsupported`. It has no run, no artifact and no terminal value.

## Inputs

- One `KaniRunOutcome` ([FR-017](./FR-017-kani-execution-evidence.md),
  [FR-028](./FR-028-bounded-proof-ceilings.md)) and the SUCCESS check count its transcript reports.
- For a falsified outcome, the replay settlement of its counterexample, as the Description states
  it.
- IR-806: for the composite parity route, the proof subject (`production` or
  `bounded_shadow`, FR-028), the verified outcome's proof strength (FR-028-AC-17) and retained
  `refinement_failed` disagreement whatever the backend outcome. `run_terminal_value` takes none of
  these; its inputs are the run's evidence (outcome, SUCCESS-check count, cause) and the optional
  replay settlement.
- IR-848 (implemented in `src/kani/terminal.rs`): the CBMC failure cause. It is not a free input: `run_terminal_value` takes the
  run's evidence, `&KaniExecutionEvidence`, and reads the outcome and the `failureCause` from it, so
  a caller cannot omit the cause of a run that has one. The signature is
  `run_terminal_value(evidence: &KaniExecutionEvidence, settlement)`. It reads the outcome, the
  SUCCESS-check count (`KaniExecutionEvidence.success_checks`) and the cause from the evidence; no
  separate count parameter remains. The cause is
  that FR-017 retains in the evidence of a `FailedWithoutCounterexample` run (absent for every other
  run, and for a `FailedWithoutCounterexample` run whose entry states no exit status). The map reads
  it for the failure-without-counterexample reason only and ignores it for every other outcome. This
  is a breaking change to a public function. This repository has no production caller; its test
  callers change with it. The downstream caller `filament-driver/src/provider.rs:89` stops compiling at
  its next bump of this crate; the driver contract is to pass the `KaniExecutionEvidence` it already
  holds. That change is routed to the driver team (draco), not made here.

- Delivered IR-666 direct converter; planned IR-806 production invocation: the same-claim composite
  parity settlement/record, binding, bounds and refinement evidence defined below and by
  [FR-033](../../replay/functional/FR-033-composite-parity-replay-binding.md).

## Outputs

- One `fsl_replay::TerminalValue` for every pair the Inputs define.
- For the ordinary source-predicate input, a typed refusal, `TerminalPairError`, for an invalid
  pair: a falsified outcome with no replay settlement (`MissingSettlement`), or any other outcome
  with one (`UnexpectedSettlement`).
- `TerminalPairError` has the variants `MissingSettlement`, `UnexpectedSettlement`,
  `MissingProvedCount`, `ProvedCountOutOfRange` and `InvalidCancellation`. It has no variant for a bounded-shadow outcome, and `run_terminal_value`
  has no input that carries one. A bounded-shadow terminal value comes from the composite parity
  route below (FSL FR-358), never from `TerminalPairError`.
- Planned (IR-806): the admitted composite route preserves FSL's terminal record/category/cause
  under AC-17 and AC-19 to AC-27; its typed binding refuses missing or another claim's settlement
  without a value.
- IR-666's public converter preserves the terminal value of a binding-valid FSL `Refused`
  report. A real public `prepare` refusal proves the non-fault path; FSL's public fault mapping
  and CG's result-derived terminal accessor are inspected without inventing a fault report.

## Behavior

- The Kani adapter shall map run outcomes in exactly one function, public so the driver calls it,
  whose `match` over the pair (`KaniRunOutcome` with `KaniInconclusiveReason`, replay settlement)
  has no wildcard arm. When the reason is failure-without-counterexample, the map shall match the
  `KaniFailureCause` (or its absence) exhaustively too, with no wildcard arm, so a new cause is a
  compile error in the map (the type is serialize-only and its FR-017 cause set is closed).
- The Kani adapter shall map each pair as the table states:

  | Outcome | Replay settlement | Result |
  |---|---|---|
  | `verified`, with `n` SUCCESS checks, `n` at least one | none | `Proved { basis: Checks { success_checks: n }, certification: Uncertified }` |
  | `verified`, with zero SUCCESS checks | none | `Inconclusive(KaniVacuousProof)` |
  | `inconclusive` with the vacuous-proof reason (the required proof check absent, even if cover or unrelated SUCCESS checks are reported) | none | `Inconclusive(KaniVacuousProof)` |
  | `cover-unsatisfied` | none | `Inconclusive(KaniVacuousProof)` |
  | `falsified` | reproduced | `Refuted` |
  | `falsified` | disagreement | `Inconclusive(InconclusiveCause::ReplayParity)`, carrying the `DisagreementCause` |
  | `falsified` | refused | `Inconclusive(InconclusiveCause::ReplayRefused)`, carrying the refusal's FSL catalog code |
  | `falsified` | setup refusal on data | `Inconclusive(InconclusiveCause::ReplayRefused)`, carrying the refusal's FSL catalog code |
  | `falsified` | fault | `Failed` |
  | `falsified` | CG defect | `Failed` |
  | `falsified` | reproduced in a category other than `violation` (a CG defect; no FSL result states it) | `Failed` |

  The remaining outcomes take no settlement:

  | Outcome | Result |
  |---|---|
  | `inconclusive` with the timed-out reason | `Incomplete(IncompleteCause::TimedOut)` |
  | `inconclusive` with the exhausted-unwind-bound reason | `Incomplete(IncompleteCause::ResourceExhausted)` |
  | `inconclusive` with the direct memory-exhausted reason | `Incomplete(IncompleteCause::ResourceExhausted)` |
  | `inconclusive` with the no-verdict reason | `Failed` |
  | `inconclusive` with the failure-without-counterexample reason, cause `out_of_memory` | `Incomplete(IncompleteCause::ResourceExhausted)` |
  | `inconclusive` with the failure-without-counterexample reason, cause `timeout` | `Incomplete(IncompleteCause::TimedOut)` |
  | `inconclusive` with the failure-without-counterexample reason, cause `properties_failed`, `exit_code`, `unknown` or no cause | `Failed` |
  | `inconclusive` with the missing-cover-summary reason | `Failed` |
  | `inconclusive` with the witness-disagreed reason (IR-1022) | `Failed` |
  | `cancelled { source }` | `Incomplete(IncompleteCause::Stopped { stop })` with `stop = StopRecord::interruption(cause)` (`Requested` gives cause `Cancelled`; `Deadline` gives cause `Deadline` with `evaluation.deadline_ms`), with IR `KaniCancellationSource` converted exhaustively to `filament_exact::CancelCause` |

  The direct `cancelled` arm keeps this function total for its public input type. In production,
  [FR-040](./FR-040-cancellation-producer.md) constructs the source-bearing IR outcome from
  settled execution evidence and invokes [FR-030](./FR-030-ir-outcome-terminal-map.md); it does
  not also publish this arm's value. Both maps SHALL use the same exhaustive source conversion.

- A zero-check verified outcome, vacuous proof and cover-unsatisfied run produce
  `TerminalValue::Inconclusive(KaniVacuousProof)` directly, with no proof basis or certification.
  Each is vacuous: the run established no property over a satisfiable domain.
- An exhausted unwind bound is a configured resource bound the run exhausted before it completed. A
  run with no verdict is a build, launcher or solver failure, so the tool failed, not the property.
- A witness-disagreed run maps to `Failed`: the proof phase and the witness phase of one harness
  contradicted each other, so neither a proof nor a counterexample exists and the tool, not the
  property, is at fault (FR-017-AC-63, FR-029-AC-37). This row is new with IR-1022 and keeps the map
  total. Like the sibling `Failed` reasons (no-verdict, missing-cover-summary, and
  failure-without-counterexample with `properties_failed`), it has no Contract IR outcome and no
  FR-030 row: Contract IR refuses every inconclusive cause but the vacuity one before FR-030 maps.
- A missing cover summary maps to `Failed`: under the proof option vector every harness identity records (the witness vector adds only the playback options),
  the backend prints a cover summary for every run, so its omission is the tool breaking its output
  contract, not a verdict on the property.
- A direct `memory_exhausted` reason maps to `Incomplete(ResourceExhausted)`. A failure without a
  counterexample is separately read through the CBMC failure cause FR-017 retains (IR-848).
  The cause `out_of_memory` and the cause `timeout` each state that CBMC was stopped by a resource
  limit, so the run is incomplete, not broken: `Incomplete(ResourceExhausted)` and
  `Incomplete(TimedOut)`. A memory exhaustion the report states as `out_of_memory` is
  `Incomplete(ResourceExhausted)`; one that leaves no report (the environment also took the driver
  down) is `NoVerdict` and `Failed`, which ADR-007 accepts (FR-028-AC-25). The direct reason does
  not change the classification of a `FailedWithoutCounterexample` report.
- The cause `properties_failed` is `Failed` because Kani reported a failed property and the backend
  printed no playback: a genuine failed-property verdict that CG cannot replay, the reading
  FR-017's failure-class rule takes (class `CompletionRefusal`).
- No cause at all has two shapes, both `Failed`, for different reasons, and both with FR-017 class
  `CompletionRefusal`. (a) A failed check is listed and the entry states no exit status
  (FR-017-AC-38's no-cause shapes): a genuine failed-property verdict that CG cannot replay.
  (b) No checks and no exit status (FR-029-AC-32's case): no evidence of a verdict or of a resource
  stop, so the tool broke its output contract.
- The cause `exit_code` or `unknown` states a CBMC failure that is neither a resource stop nor a
  failed property: FR-017's class is `EnvironmentFault`, and the terminal value is `Failed`, the
  tool breaking its output contract. That `Failed` is stated, not defaulted: it keeps a CBMC crash
  loud.
- Rationale, not a requirement: Kani reports any `SIGKILL` of CBMC as `out_of_memory`, whether the
  kernel OOM killer, a cgroup limit or an operator sent it. This requirement accepts that signal as
  `ResourceExhausted` without corroboration, as a known limit: an operator kill is read as
  exhaustion. No verdict is claimed, nothing becomes `Proved` or `Refuted`, and the raw cause stays
  in the evidence.
- The two timeout paths agree on the terminal value and differ in classification. A batch member
  with no checks and exit status `timeout` is classified `TimedOut` (FR-017-AC-22) and maps to
  `Incomplete(TimedOut)` through the timed-out row. A single run, which reads no exit status for
  classification, is `FailedWithoutCounterexample` with cause `timeout` and reaches
  `Incomplete(TimedOut)` through the cause. A batch member whose `timeout` entry lists a failed
  check with no playback (FR-017-AC-39's `d::check`) stays `FailedWithoutCounterexample` with cause
  `timeout`, and its terminal value is `Incomplete(TimedOut)` by the same cause rule.
- The Kani adapter shall map a falsified outcome to `Refuted` only with a reproduced replay. A
  falsified outcome whose replay did not reproduce it is never `Refuted`.

### Composite shadow publication (IR-666 converter delivered; IR-635 Eq-only verified constructor partial; IR-806 PR-3 production route built, remainder IR-1567)

The production and source-predicate rows above retain their meaning. For a bound, node-selected
composite parity claim, the adapter shall consume FSL's same-claim settlement/record from
[FR-033](../../replay/functional/FR-033-composite-parity-replay-binding.md), rather than apply the
source-predicate `reproduced` row. `run_terminal_value` receives no bounded-shadow evidence: it has no
proof-subject or proof-strength input and `TerminalPairError` has no variant for it. The production
path shall never pass a `bounded_shadow` outcome to `run_terminal_value` (FR-029-AC-30); the
admitted route takes the rows below through the production entry `settle_composite_shadow`
(IR-806 PR-3); its remaining bindings and the measured native observation are IR-1567. The parity route's disagreement-first `Failed`/CG-owned `CgDefect` rule invents no available
FSL cause.

FR-028 AC-17 retains every source proof strength. The adapter shall project the closed strength set
into the proposed FSL evidence as follows, without a wildcard or deleting a source strength:

| Source strength | FSL parity evidence |
|---|---|
| `production_proved` | ordinary production map above; never composite shadow evidence |
| `shadow_proved_refinement_exhaustive` | `Refinement::Exhausted` |
| `shadow_proved_refinement_sampled` | `Refinement::NotExhausted` |
| `shadow_proved_refinement_not_run` | `Refinement::NotExhausted` |
| `shadow_proved_refinement_inconclusive` | `Refinement::CeilingReached`, retaining the actual ceiling evidence |
| `refinement_failed` | `Refinement::Disagreed`, retaining the native disagreement |

FSL FR-358 and its public composite parity facade were merged in FSL #645. IR-666 delivers CG's
direct public report converter; IR-806 retains production invocation from the original artifact.
FSL derives declared operand bounds and coverage
from the same recompiled node claim under FR-033; CG does not assert its own declared-bound
completeness. Common admission checks claim/source/node/occurrence/bounds/O-09 identity.
When common admission succeeds, the adapter shall apply refinement disagreement to that valid claim
before any backend outcome or replay agreement. A retained `refinement_failed` strength produces
`Failed`/CG-owned `CgDefect` whatever the shadow backend settled, including a falsified replay that
agrees on its replayed case. The
disagreement record is never lost to an early operand admission or missing/fault native-observation
path; those checks follow the same-valid-claim Disagreed row under FR-033.

For the remaining completed proof-path cases, the adapter shall preserve this first-applicable order
while keeping the original backend classification:

| Priority | Backend outcome and same-claim evidence | FSL terminal payload / record reading |
|---|---|---|
| 1 | any outcome with `refinement_failed` / `Refinement::Disagreed` | `Failed`, with CG-owned `CgDefect` cause |
| 2 | verified shadow with `CeilingReached` refinement | `Incomplete(ResourceExhausted)`, category incomplete |
| 3 | vacuous-proof `inconclusive` or `cover-unsatisfied`, regardless of the evidence SUCCESS count | ordinary `Inconclusive(KaniVacuousProof)`, with no proof basis or certification |
| 4 | verified shadow, nonzero count n, `Exhausted` and every FSL-declared bound key covered | `Proved { success_checks: n }` |
| 5 | remaining completed verified shadow with nonzero count | `Tested` |

Row 3 consumes the ordinary vacuous backend classification; it does not coerce that run into a
verified outcome or send invented `Verified` evidence to FSL. A verified backend outcome has at
least one SUCCESS check. FSL's own vacuous payload/category policy remains authoritative when
reading any returned record. The zero-count facade safeguard is not claimed as a reachable CG
verified-run row.

In the absence of a retained refinement disagreement, every `bounded_shadow` inconclusive backend
outcome takes the ordinary inconclusive rows, without a proof strength or a completed parity
settlement: vacuous proof and cover-unsatisfied give the vacuous record; timed-out gives
`Incomplete(TimedOut)`; unwind-bound-exhausted gives
`Incomplete(ResourceExhausted)`; a failure without a counterexample takes the cause rows
(`out_of_memory` gives `Incomplete(ResourceExhausted)`, `timeout` gives `Incomplete(TimedOut)`, any
other cause or none gives `Failed`); no-verdict and missing-cover-summary give `Failed`. These source classes are not deleted by the parity route.

A backend run stopped at a wall-clock or memory ceiling is `inconclusive` under FR-028 AC-2/3 and
takes those ordinary rows. A verified shadow whose refinement run hits either ceiling retains
strength `shadow_proved_refinement_inconclusive` under FR-028 AC-24 and takes priority 2, retaining
which ceiling stopped it. A completed sampled comparison differs from an interrupted refinement run;
no ceiling result becomes `NotExhausted` or `Tested`. FSL settlement's own resource/admission
refusal retains its typed refusal reading rather than entering priority 5. The backend
classification, refinement evidence and FSL terminal record are separate stages.

For an identity-valid falsified composite claim, both paths share the same `Refinement` enum. The
adapter shall preserve FSL FR-358's first-match F-1 to F-7 rows through FR-033: Disagreed gives
Failed/CgDefect; native Incomplete/ExecutionFault gives GeneratedFault/Failed retaining native and
NativeCause before operand admission; RefusedInput gives Inconclusive(ReplayRefused) with its actual
FSL code and operand index; an admission accounting limit gives Incomplete(ResourceExhausted) with
Admission stage (FSL owns skipped exact evaluation); an exact limit gives Incomplete(ResourceExhausted) with
ExactEvaluation stage; refinement ceiling gives Incomplete(ResourceExhausted) with
RefinementCeiling stage; otherwise exact-versus-shadow
verdict divergence gives Failed/CgDefect and agreement gives Inconclusive(ScalarAgrees)
with the CompositeEquality claim/outcome. Completed/Refused native remains evidence, not the
settlement oracle. No row gives Refuted. CG's own source/package, harness, playback and content
prechecks, an absent report, or a failed full `CompositeIdentity` binding under FR-033 return a
typed refusal with no terminal value. A binding-valid FSL
`CompositeParityResult::Refused` report does carry a terminal value:
non-fault `ReplayRefusal` yields Inconclusive(ReplayRefused) with FSL's code, while
`ReplayRefusal::Fault` and `ReplayRefusal::Admission(AdmissionFailure::Fault)` yield Failed.
FSL `prepare` refusals precede Disagreed; operand-admission and exact-comparison refusals follow
F-1, so Disagreed wins over those later faults. CG consumes only reports actually returned by FSL's
public facade and never constructs an invariant-fault report.
IR-666's public converter consumes these FSL result and terminal types. IR-806 still owns
original-artifact construction and production invocation; no predicate cause is fabricated.

The adapter shall read the actual FSL record category and cause, including inconclusive `Proved {
success_checks: 0 }`, without promoting a payload into a success record. AC-17 and AC-19 to AC-28
own this map; FR-028 AC-17/24 retain refinement and ceiling ownership. The ordinary
`ReplaySettlement` input and its MissingSettlement/UnexpectedSettlement rules remain scoped to
source-predicate replay. The composite route requires a distinct typed same-claim settlement input;
AC-15 cannot reject that input as an ordinary unexpected replay settlement.
The routed scalar route (FR-032-AC-20 to FR-032-AC-24, implemented under IR-631) likewise uses a
distinct scalar settlement (FSL's `TerminalValue`) and its own pair entry points, which return the same
`TerminalPairError`; `ReplaySettlement` and its six readings are unchanged.

- For IR-460, the Kani adapter shall read a post-state value outside its
  field's declared range as the subject's output and so as the witness, not as a refused input: FSL
  admits inputs within their declared domain and treats outputs as evidence, so an
  out-of-range pre state or argument stays refused (`invalid_runtime_input`), and FSL admits an
  out-of-range post state as an exact observation, never clamped, and settles the replay as
  reproduced or violated naming the field, the range and the observed value. The map reads it
  as any settled replay: a reproduced `violation` is `Refuted`, not `Inconclusive(ReplayRefused)`
  (FR-029-AC-18).
- The Kani adapter shall classify a fault by walking the whole error the replay path returned, not
  by its top variant. A fault is `ReplayRefusal::Fault`, `ReplayRefusal::Admission` carrying
  `AdmissionFailure::Fault`, and `CallSiteRefusal::Fault`, which reaches the map directly and
  wrapped in `ReplayPackageError::CallSite`, in `FrameReplayError::CallSite` and in
  `StateClauseReplayError::CallSite`. Each maps to `Failed`, and so does a `ReplayRefusal` fault
  wrapped in `SpineReplayError::Refused`, `FrameReplayError::Refused` or
  `StateClauseReplayError::Refused` (FR-029-AC-10).
- The Kani adapter shall put only a code from FSL's closed catalog inside
  `Inconclusive(InconclusiveCause::ReplayRefused)`, and shall define no code of its own for it.
- The Kani adapter shall map a failed replay setup to `Inconclusive(ReplayRefused)` carrying the FSL
  catalog code only when a FSL refusal value supplies that code: a `CallSiteRefusal` other than
  `Fault`, bare or wrapped, and `DependencyLockError::Input`. Such a refusal reached after a refuted
  run is `ReplayRefused`, never `Declined`, which FSL reserves for a refusal before any backend run,
  when nothing was refuted.
- The Kani adapter shall map to `Failed` exactly these failures, which this repository raises and
  which carry no FSL catalog code: `SpineReplayError::{UnboundArgument, FieldDelimiter, Transcript,
  WrongArm, Identity}`, `FrameReplayError::{Transcript, Envelope, Name, NotAFrame, FieldSetMismatch,
  Decode, OutOfDomain, PreState, ScopeMismatch, Identity}`, `ReplayPackageError::InvalidFunction`, a
  Kani playback outside the harness proof bound, a decode failure (`DecodeFailure`), which is a
  playback that does not type against the bindings this repository persisted, a decoded collection
  precondition totality falsification awaiting independent native evaluation, and a replay
  reproduced in a category other than `violation`. `ReplayPackageError::InvalidFunction` wraps a
  discarded `InvalidIdentifier` from `Identifier::new`, which has no code. `FrameReplayError::Name`
  wraps FSL's `EmptyQualifiedName`, which has no code; as built, no call reaches it, because every
  `QualifiedName::new` call passes a non-empty list.
- The Kani adapter shall read the result and errors of the state-clause replay path (FR-024) as
  FR-029-AC-16 states, by the same rules as the frame path's `FrameReplayError`, and shall map
  `StateClauseReplayError::{Name, Transcript, Envelope, Document, MissingField, UndeclaredField,
  DuplicateField, OutOfDomain, UnsupportedOperationShape}` to `Failed`.
- The Kani adapter shall read a `ReplayRefusal` wrapped in `SpineReplayError::Refused` or
  `FrameReplayError::Refused` as the refused or fault reading by its walked content, not as a CG
  defect. [AD-001](../../assurance/AD-001-codegen-architecture.md)'s failure view keeps each a
  distinct typed state before the map.
- The Kani adapter shall expose no `proof_category` function. A value's category is
  `TerminalValue::category()` of it and nothing else
  ([AD-003](../../assurance/AD-003-evidence-chain.md) E-9).
- The Kani adapter shall refuse a falsified outcome given no replay settlement, and any other
  outcome given one, with a `TerminalPairError`, and shall return no terminal value for it. This is
  a design choice: the map takes the outcome and an optional settlement, so the driver calls one
  function with one shape, and the pairing the Inputs state is checked at that call. The refusal is
  typed rather than a value, and FR-029-AC-15 asserts it. Other designs make every pair total
  without a refusal, for example a replay callback the map calls only for a falsified outcome; they
  were not chosen.
- The ordinary production/source-predicate map shall map no outcome to `Tested`; only an admitted
  FSL composite settlement may return `Tested` under AC-19.
- The generator shall use FSL's terminal-value type, defining none of its own and importing none
  from Contract IR.

IR-635's first Eq-only verified constructor slice preserves supplied verified evidence, original
limits and content binding through a genuine FSL report and the IR-666 converter. It does not
produce FR-028 proof strength/refinement or extend `run_terminal_value`. AC-17 and AC-19 to AC-27
retain the partial/planned statuses below; falsified native/generated-family work remains planned (IR-806).

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-029-AC-1 | `verified` with three SUCCESS checks maps to `Proved { basis: Checks { success_checks: 3 }, certification: Uncertified }`, and `falsified` with a reproduced replay maps to `Refuted`. | Test (TC-040) |
| FR-029-AC-2 | `verified` with zero SUCCESS checks, `inconclusive` with the vacuous-proof reason and `cover-unsatisfied` each map directly to `Inconclusive(KaniVacuousProof)`, with no proof basis or certification. | Test (TC-040) |
| FR-029-AC-3 | The timed-out reason maps to `Incomplete(TimedOut)`, and the exhausted-unwind-bound and direct `MemoryExhausted` reasons map to `Incomplete(ResourceExhausted)`. A memory exhaustion the report states as the `out_of_memory` failure cause remains a separate FR-029-AC-34 case. | Test (TC-040) |
| FR-029-AC-4 | The no-verdict reason maps to `Failed`. | Test (TC-040) |
| FR-029-AC-5 | The missing-cover-summary reason maps to `Failed`. The failure-without-counterexample reason maps by its cause (FR-029-AC-32 to FR-029-AC-35). | Test (TC-040) |
| FR-029-AC-6 | The ordinary production/source-predicate map returns no `Tested`. | Test |
| FR-029-AC-8 | `falsified` with a replay disagreement of each `DisagreementCause` (`Verdicts`, `Witness` and `NoValue`) maps to `Inconclusive(ReplayParity)` carrying that `DisagreementCause`. | Test (TC-040) |
| FR-029-AC-9 | `falsified` with a non-fault `ReplayRefusal` maps to `Inconclusive(ReplayRefused)` carrying `ReplayRefusal::code()` of that refusal. | Test (TC-040) |
| FR-029-AC-10 | `falsified` with a fault maps to `Failed` for each of: the call-site fault's own reading (`ReplaySettlement::Fault`, which FSL's replay result does not carry: FSL reports a fault as an error); `ReplayRefusal::Fault` and `ReplayRefusal::Admission(AdmissionFailure::Fault)`, each bare and as the cause of `SpineReplayError::Refused`, `FrameReplayError::Refused` and `StateClauseReplayError::Refused`; and `CallSiteRefusal::Fault` bare and wrapped in `ReplayPackageError::CallSite`, `FrameReplayError::CallSite` and `StateClauseReplayError::CallSite`. | Test (TC-040) |
| FR-029-AC-11 | `falsified` with each CG-raised failure that carries no FSL code maps to `Failed`: `SpineReplayError::UnboundArgument`, `FieldDelimiter`, `Transcript`, `WrongArm` and `Identity`; `FrameReplayError::Transcript`, `Envelope`, `Name`, `NotAFrame`, `FieldSetMismatch`, `Decode`, `OutOfDomain`, `PreState` (a pre state the generator cannot read from the driver's documents, or one that differs from the playback; a document whose bytes do not match its digest is FSL's `Refused`, read by its code), `ScopeMismatch` and `Identity`; `ReplayPackageError::InvalidFunction`; a playback outside the harness proof bound; a decode failure; a decoded collection precondition totality falsification awaiting independent native evaluation; and a replay reproduced in a category other than `violation`. No `Inconclusive(ReplayRefused)` value carries a code that no FSL refusal value supplied. | Test (TC-040) |
| FR-029-AC-12 | Across every replay settlement other than reproduced, `falsified` maps to a value other than `Refuted`. | Test (TC-040) |
| FR-029-AC-13 | `falsified` with a non-fault `CallSiteRefusal` or a `DependencyLockError::Input`, each bare and wrapped in `ReplayPackageError` and `FrameReplayError`, maps to `Inconclusive(ReplayRefused)` carrying `CallSiteRefusal::code()` or `DependencyInputRefusal::code()` of that refusal, and never to `Declined`. | Test (TC-040) |
| FR-029-AC-14 | `falsified` with a `DependencyLockError::Input` that carries FSL's `DuplicateIdentity` refusal (code `invalid_package`), as a lock whose only defect is a repeated library identity produces it (FR-016-AC-24), maps to `Inconclusive(ReplayRefused)` carrying `invalid_package`. | Test (TC-040) |
| FR-029-AC-15 | For the ordinary source-predicate `ReplaySettlement` input, a falsified outcome given no replay settlement is refused with `TerminalPairError::MissingSettlement`, and each other outcome (`verified`, `cover-unsatisfied`, `cancelled` and every inconclusive reason) given a settlement is refused with `TerminalPairError::UnexpectedSettlement`; neither returns a terminal value. The distinct typed composite-parity settlement input is governed by AC-17 and AC-19 to AC-28, not this criterion. | Test |
| FR-029-AC-16 | The state-clause replay path (FR-024) settles as the other replay paths do: a `StateClauseReplayResult` that settles `ReproducedWithEvaluatedWitness` in category `violation` is a reproduction and an `inconclusive` one is a disagreement carrying its `DisagreementCause`, so `falsified` maps to `Refuted` and `Inconclusive(ReplayParity)`; `StateClauseReplayError::Refused` and `CallSite` read as `ReplayRefusal` and `CallSiteRefusal` do for a non-fault refusal (`Inconclusive(ReplayRefused)` with its catalog code; their fault reading is FR-029-AC-10's), a derivation `Replay` refusal (FR-024-AC-77) as `Refused` does, `DerivationFault` as a fault, and `Dependencies` as `DependencyLockError` does; `Name`, `Transcript`, `Envelope`, `Document`, `MissingField`, `UndeclaredField`, `DuplicateField`, `OutOfDomain`, `UnsupportedOperationShape`, `UnreadValueForReadField` and `UnreadFieldNotRanged` (FR-024-AC-70, IR-1512) carry no FSL code and each maps to `Failed`. A missing state field in CG's own harness playback, an unread declared field the caller omitted or supplied wrongly (FR-024-AC-70) and a value outside the proof bound are defects of the replay input, mapped to `Failed`, and an operation shape CG does not support is a CG limit, not a FSL data refusal; none maps to `Incomplete` or to `Inconclusive(ReplayRefused)`. | Test (TC-040) |
| FR-029-AC-17 | The closed FR-028-AC-17 strength producer (`proof_strength`, IR-264 PR2) exists, and `ProofStrength::parity_refinement` projects each strength onto FSL's `Refinement` in one match with no wildcard arm: `production_proved` has none and keeps its ordinary map; `shadow_proved_refinement_exhaustive` is `Exhausted`; `shadow_proved_refinement_sampled` and `shadow_proved_refinement_not_run` are `NotExhausted`; `shadow_proved_refinement_inconclusive` is `CeilingReached`; `refinement_failed` is `Disagreed`. The projection is the label only: the actual ceiling evidence stays in the refinement run's own evidence (FR-028-AC-24). `proof_strength` gives a backend-inconclusive, falsified or cover-unsatisfied outcome no strength unless the refinement disagreed, so none acquires an invented verified proof strength. Each projected value, settled through FSL's delivered `settle_verified_shadow`, gives the terminal value FSL's report carries. | Test (TC-048) |
| FR-029-AC-18 | For the `falsified` state-clause run of the wrapping debit subject `deposit_debiting`, whose post-state value (-1) lies outside `balance`'s declared range, this repository builds the post snapshot with that exact unclamped value and does not refuse it itself (not as `StateClauseReplayError::OutOfDomain` or any other CG defect), and the run maps to `Refuted`, the ordinary violated terminal, and not to `Inconclusive(ReplayRefused)` or `Failed`. FSL settles the exact post-state observation as a reproduced violation (QSL-634). | Test (TC-040) |
| FR-029-AC-19 | After the cross-outcome disagreement rule, verified shadow CeilingReached yields Incomplete(ResourceExhausted); nonzero Exhausted with FSL-derived complete coverage yields `Proved n` at FSL and Codegen exposes it as `Proved/Checks(n)/Uncertified`; remaining completed nonzero verification yields Tested. Tested is excluded for disagreement, ceilings and zero checks; tightening or missing coverage cannot promote it to Proved. Implemented (IR-806 PR-3, shadow-aware entry `settle_composite_shadow`): the verified settlement goes through FSL's `settle_verified_shadow` over a CG-built request whose harness bounds are the harness identity's drawn integer ranges keyed by FSL's position paths; evidence `tc_048_a_verified_shadow_settles_through_fsl_by_refinement_and_coverage` and `tc_048_a_tightened_drawn_range_does_not_cover_the_declared_one` of `tests/it/composite_shadow_route.rs` (exhaustive covered nonzero retains FSL's raw `Proved/Checks(n)/Certified` report while Codegen exposes `Proved/Checks(n)/Uncertified`; sampled or not run is `Tested`, a ceiling is `Incomplete(ResourceExhausted)` even at zero checks; for zero checks raw FSL is Proved0 while Codegen records Inconclusive(KaniVacuousProof); a tightened drawn range is `Tested`). | Test |
| FR-029-AC-20 | PARTIAL (IR-666 direct F-1 to F-7 report consumption; IR-806 PR-3 reaches F-1, F-2, F-4/F-5, F-6 and F-7 from a CG-built request). An identity-valid falsified composite shadow consumes the shared Refinement and ordered F-1 to F-7 result: Disagreed/Failed/CgDefect; native Incomplete or ExecutionFault as GeneratedFault/Failed with NativeCause, winning over an invalid operand and every later limit; RefusedInput/ReplayRefused with FSL code and operand index, winning over CeilingReached; admission accounting exhaustion as Incomplete(ResourceExhausted)/Admission with counter; exact-evaluation exhaustion as Incomplete(ResourceExhausted)/ExactEvaluation before CeilingReached; CeilingReached as Incomplete(ResourceExhausted)/RefinementCeiling; finally exact-versus-shadow divergence Failed/CgDefect or Inconclusive(ScalarAgrees) with CompositeEquality claim/outcome. CG asserts typed report/terminal evidence; FSL FR-358 owns skipped internal work on F-2 and F-4. No row returns Refuted; Completed/Refused native is evidence only. Reached from the entry: F-1 (disagreement), F-2 (native `Incomplete` and `ExecutionFault` as `GeneratedFault`/`Failed`), F-4 or F-5 (the original accounting limit, `Incomplete(ResourceExhausted)` at an Admission or ExactEvaluation stage, even with a refinement ceiling), F-6 (`RefinementCeiling`) and F-7 (divergence `Failed`, agreement `Inconclusive(ScalarAgrees)`, any observed pair count retained as diagnostic evidence); no row is `Refuted` (`tc_048_a_falsified_shadow_replays_through_fsl_from_a_cg_built_request`, `tc_048_the_original_accounting_limit_stops_the_settlement_at_its_stage`). PLANNED (IR-1567): F-3 `RefusedInput` and a native `Refused` code are not reachable from the entry, because the playback decode refuses an out-of-domain operand first as a CG defect (`Failed`), and the entry builds no native `Refused` observation. | Test |
| FR-029-AC-21 | `run_terminal_value` has no proof-subject or proof-strength input and `TerminalPairError` has no variant for a bounded-shadow outcome; adding either to the map is a deliberate, tested change rather than a wildcard arm. A test pins the function's exact signature and matches `TerminalPairError` exhaustively with no wildcard arm, so a new input or variant stops compiling until the test, and this criterion, are changed on purpose. | Test (TC-040, TC-048) |
| FR-029-AC-22 | The strength set enumerated by the map equals FR-028-AC-17's closed set; adding a strength without its projection and outcome row fails the build or test rather than entering a wildcard mapping. A test enumerates the strengths with an exhaustive match, requires the set to equal the six strength names FR-028-AC-17 states, and requires each strength's projection and settled terminal value. | Test (TC-048) |
| FR-029-AC-23 | A stopped backend run retains its ordinary timeout/memory inconclusive classification; a stopped refinement retains FR-028-AC-24's CeilingReached projection and recorded ceiling. Neither stop, nor FSL settlement resource refusal, becomes completed NotExhausted evidence or Tested. Implemented (IR-806 PR-3): a backend timeout keeps `Incomplete(TimedOut)` under every refinement state, a stopped refinement is `CeilingReached` and `Incomplete(ResourceExhausted)`, and a FSL accounting or exact limit is `Incomplete(ResourceExhausted)`, never `Tested` (`tc_048_a_shadow_inconclusive_outcome_maps_through_the_ordinary_rows`, `tc_048_a_verified_shadow_settles_through_fsl_by_refinement_and_coverage`, `tc_048_the_original_accounting_limit_stops_the_settlement_at_its_stage`). | Test |
| FR-029-AC-24 | After common claim/source/node/bounds/O-09 validation, retained refinement_failed/Disagreed evidence for the same valid claim yields Failed/CgDefect for verified, falsified, inconclusive and cover-unsatisfied backend outcomes, including zero checks, an operand field x declared Int[0, 9] but supplied as x: 12, missing/fault native observation and a falsified replay agreeing on its retained case; no early operand/native setup refusal loses this disagreement, which precedes resource, vacuity and agreement rows. Missing observations are never fabricated. Implemented (IR-806 PR-3): a retained `Disagreed` for the same valid claim is settled through FSL's verified-shadow entry, which takes no operand and no native observation, so nothing in their setup precedes it; it is `Failed` for verified (zero checks included), falsified (an unreadable playback, and `b: 12` declared `Int[0, 2]`), inconclusive and cover-unsatisfied outcomes, with no driver evidence at all (`tc_048_a_retained_disagreement_fails_every_backend_outcome`, `tc_048_the_native_observation_is_tied_to_the_authenticated_artifact`). Without a disagreement the same unreadable playback is a decode defect (`Failed`). A cancelled run is not shadow evidence: with or without a retained disagreement it takes the ordinary row `Incomplete(Cancelled)` with its exact source, through no FSL facade (`tc_048_a_cancelled_run_takes_the_ordinary_row_even_with_a_retained_disagreement`). | Test |
| FR-029-AC-25 | With no retained refinement disagreement, every bounded_shadow inconclusive reason maps through the ordinary rows: vacuous proof and cover-unsatisfied are `Inconclusive(KaniVacuousProof)`; timeout is `Incomplete(TimedOut)`; unwind exhaustion and direct `MemoryExhausted` are `Incomplete(ResourceExhausted)`; no-verdict, missing-summary and witness-disagreed (IR-1022) are Failed. Failure-without-counterexample separately takes the cause rows (FR-029-AC-32 to FR-029-AC-35), including `out_of_memory` (FR-029-AC-34). No vacuous outcome is coerced into verified evidence. Implemented (IR-806 PR-3, shadow-aware entry `settle_composite_shadow`): the entry maps every `bounded_shadow` inconclusive and cover-unsatisfied outcome through `run_terminal_value`, reached only for those outcomes; a verified or falsified shadow outcome never reaches it (`tc_048_a_shadow_inconclusive_outcome_maps_through_the_ordinary_rows`, over every refinement state, covering both direct `MemoryExhausted` and the separate `out_of_memory` cause row). | Test |
| FR-029-AC-26 | The Codegen terminal record preserves the actual FSL category and cause: an FSL `Proved0` result becomes direct `Inconclusive(KaniVacuousProof)` with no proof fields, and the original FSL report remains available unchanged. Ordinary vacuous and cover-unsatisfied cases also use AC-25's direct mapping. Implemented (IR-806 PR-3): FSL produces `Proved0` for zero-check verified-shadow results, which Codegen records as inconclusive (`tc_048_a_verified_shadow_settles_through_fsl_by_refinement_and_coverage`); ordinary vacuous and cover cases are covered by `tc_048_a_shadow_inconclusive_outcome_maps_through_the_ordinary_rows`. | Test |
| FR-029-AC-27 | The distinct typed composite settlement input refuses a missing settlement or another claim's node/run/operation/operand/domain/limits/content binding with no value; ordinary source-predicate AC-15 does not consume or reject a valid verified-parity settlement as UnexpectedSettlement. PARTIAL (IR-806 PR-3; owner IR-1567 for the remainder). Implemented and tested: the typed entry refuses, each with no value, a harness of another node, operation or operand sources, a production-subject harness (`tc_048_a_harness_of_another_claim_refuses_with_no_value`); evidence that is not the harness's own run, by generated harness file, size record, unwind bound and symbolic arguments (`tc_048_the_evidence_of_another_harness_refuses_with_no_value`); a falsified run with no driver observation, an artifact of other operands, and a native observation that contradicts the artifact's run (`tc_048_the_native_observation_is_tied_to_the_authenticated_artifact`, `tc_048_each_native_observation_pairs_only_with_its_own_artifact_outcome`); an artifact authenticated for other bounds, other accounting limits, another stage limit or other replay limits (`tc_048_an_artifact_of_other_bounds_limits_or_context_refuses_with_no_value`). The entry passes no settlement to `run_terminal_value`, so AC-15 neither consumes nor rejects a verified-parity settlement. PLANNED (IR-1567): the operand projection's work limit is not part of the claim identity and no artifact tie covers it, the run's wall-clock and memory ceilings are not compared with the harness identity's, the declared-domain and generated-source content of the run are not bound to the harness beyond the path and size record, and a retained-bytes change is refused by `AuthenticatedCompositeArtifact::complete` (IR-1184), not by the route. | Test |
| FR-029-AC-28 | IR-666 public converter delivered. For any full-identity-bound FSL `CompositeParityResult::Refused` report, CG preserves `report.terminal_value()`: non-fault refusal is Inconclusive(ReplayRefused) with FSL's code, while `Fault` and `Admission(Fault)` are Failed. FSL `prepare` refusal precedes F-1; operand-admission and exact-comparison refusals follow F-1, so Disagreed wins over those later faults. CG verifies a reachable non-fault report by invoking FSL's public facade with a valid wire request and a replay input-byte limit below that request's size, then passing the actual report through its public converter. It inspects the public FSL terminal mapping and CG pass-through for invariant fault cases; it neither fabricates a report nor claims a public input that induces an invariant fault. | Test |
| FR-029-AC-29 | A direct `KaniRunOutcome::Cancelled { source }` maps both IR source variants to FSL `IncompleteCause::Stopped` carrying `StopRecord::interruption` of the matching exact cause, using the same exhaustive conversion as FR-030; supplying a replay settlement returns `UnexpectedSettlement`. The production cancellation path publishes only FR-030's result. | Test |
| FR-029-AC-30 | `run_terminal_value` cannot carry a shadow subject (AC-21), so no shadow outcome reaches it through a typed input. The production path is one shadow-aware entry, `settle_composite_shadow`: it builds the parity request over the original proving context, and a verified or falsified `bounded_shadow` outcome reaches only FSL's `settle_verified_shadow` or `replay_composite_parity` through it, never `run_terminal_value`, because `KaniRunOutcome` cannot tell a shadow from a production proof and a verified shadow outcome there would read as `Proved`, which FR-028-AC-17 forbids. An inconclusive, cover-unsatisfied or cancelled outcome carries no shadow evidence and takes the ordinary rows through the entry (AC-25), which passes no settlement. Implemented (IR-806 PR-3; refs `tc_048_a_shadow_inconclusive_outcome_maps_through_the_ordinary_rows`, `tc_048_a_verified_shadow_settles_through_fsl_by_refinement_and_coverage` and, under the installed backend, `tc_048_installed_kani_runs_settle_through_the_production_route`). | Test |
| FR-029-AC-31 | The parity route fabricates no predicate replay and retains FSL's typed report unchanged, while the Codegen terminal may normalize proof certification: positive-count verified shadow exposes `Proved/Checks(n)/Uncertified`, and zero-check verified shadow exposes `Inconclusive(KaniVacuousProof)`, while the corresponding FSL report terminal stays unchanged. The test asserts the outward value and retained report separately. Public report converters preserve FSL's terminal value for each projected strength, and the production entry reaches the falsified parity entry from a CG-built request (AC-20, `tc_048_a_falsified_shadow_replays_through_fsl_from_a_cg_built_request`). | Test (TC-048) |
| FR-029-AC-32 | IR-848, implemented in `src/kani/terminal.rs`. A `FailedWithoutCounterexample` run with cause `out_of_memory` maps to `Incomplete(ResourceExhausted)`, and the same reason with cause `properties_failed`, `exit_code` (any code), `unknown` or no cause maps to `Failed`. Over a single-run stand-in that exits 1 and exports a `Failure` report for `proofs::check` with no checks and one `error_details` entry with exit status `out_of_memory`, the evidence passed to `run_terminal_value` gives `Incomplete(ResourceExhausted)`; the same report with exit status `exit_code_64`, `cbmc_exploded`, `properties_failed`, a null status or no `error_details` gives `Failed`. | Test (TC-040) |
| FR-029-AC-33 | IR-848, implemented in `src/kani/terminal.rs`. A `FailedWithoutCounterexample` run with cause `timeout` maps to `Incomplete(TimedOut)`: the single-run stand-in of FR-029-AC-32 with exit status `timeout` gives `Incomplete(TimedOut)`. The batch member `c::check` of FR-017-AC-39 (a `Failure` with no checks and exit status `timeout`, classified `TimedOut`) keeps `Incomplete(TimedOut)` through the timed-out row, and the member `d::check` (a `Failure` listing a failed check with no playback, exit status `timeout`, classified `FailedWithoutCounterexample` with cause `timeout`) gives `Incomplete(TimedOut)` through the cause. | Test (TC-040, TC-043) |
| FR-029-AC-34 | IR-848, implemented in `src/kani/terminal.rs`; amended by ADR-007. A `FailedWithoutCounterexample` run with cause `out_of_memory` gives `Incomplete(ResourceExhausted)`; an environment memory kill that leaves no report is `NoVerdict` and gives `Failed` (FR-028-AC-25), so the same physical exhaustion reads `Failed` when the environment also took the driver down. The cause is read for the failure-without-counterexample reason only: every other outcome and reason maps identically whatever cause is passed, including a cause passed with `NoVerdict`, `MissingCoverSummary` or `WitnessDisagreed`. | Test (TC-040) |
| FR-029-AC-35 | IR-848, implemented in `src/kani/terminal.rs`. The cause never creates a verdict. Over every combination of outcome, reason and cause (absent, `properties_failed`, `timeout`, `out_of_memory`, `exit_code`, `unknown`), and with the replay settlement each outcome takes: a `falsified` outcome with a reproduced replay is `Refuted` whatever the cause; the cause never turns a non-`Refuted` result into `Refuted`, and never turns any result into `Proved` (`Proved` appears only for the rows FR-029-AC-1 and FR-029-AC-2 give). The `NoVerdict`, `MissingCoverSummary` and `WitnessDisagreed` reasons map to `Failed` whatever the cause. Classification is unchanged: the same stand-ins classify exactly as FR-017-AC-40 states. | Test (TC-040) |
| FR-029-AC-36 | IR-848, stated in the rationale of this requirement. The rationale of this requirement states that Kani reports any `SIGKILL` of CBMC as `out_of_memory`, that an `out_of_memory` cause is accepted as `Incomplete(ResourceExhausted)` without corroboration, and that the raw cause stays in the evidence. | Inspection |
| FR-029-AC-37 | The witness-disagreed reason (FR-017-AC-63) maps to `Failed` whatever the cause passed, and never to `Refuted`, `Proved` or an `Incomplete` value. | Test (TC-040) |

### Mutation FR-029-AC-17 detects

| ID | Mutation that breaks it |
|----|-------------------------|
| FR-029-AC-17 | Add a proof strength to FR-028-AC-17 without a row here, or map it through a wildcard arm to `Proved` or `Failed`, so a verified shadow harness whose refinement hit a ceiling has no defined output or reads as proved. |

## Design decision (IR-806 PR-3)

AC-25 and AC-30 read as conflicting: AC-25 maps a `bounded_shadow` inconclusive or cover-unsatisfied
outcome (no retained disagreement) through the ordinary rows, AC-30 keeps shadow outcomes away from
`run_terminal_value`. A falsified shadow outcome has FSL's `replay_composite_parity` and a verified
one `settle_verified_shadow`; no FSL function maps the other outcomes. Decision (the code lead's,
recorded here): one shadow-aware entry in this repository builds the FSL request from the same
original proving context the ordinary route reads, and maps by outcome: any retained disagreement of a run that was not cancelled
and verified runs through `settle_verified_shadow`, falsified runs through `replay_composite_parity`,
and inconclusive, cover-unsatisfied and cancelled runs through the ordinary rows (a cancelled run is not shadow evidence, so a retained disagreement beside it is `Incomplete(Cancelled)`, as AC-24 states). It adds no second
FSL route and no FSL producer, and `run_terminal_value`'s signature is unchanged (AC-21). The
retained-disagreement shortcut carries the run's real SUCCESS count and no operand or native
observation; the verified-shadow entry is used for it because it is the one FSL entry that settles
refinement evidence before any operand or native setup.

## Implementation Gate

None remains upstream. QSL-640 delivered the node-selected parity facade in FSL #645, including F-1 to F-7 and
`IncompleteStage::Admission`. IR-666's public report converter is delivered; IR-806 still owns
the production original-artifact route. [FR-033](../../replay/functional/FR-033-composite-parity-replay-binding.md) owns the
same-claim binding and the CG-owned CgDefect attachment.

## Dependencies

- **Upstream**: [FR-017](./FR-017-kani-execution-evidence.md) and
  [FR-028](./FR-028-bounded-proof-ceilings.md), which classify the outcome; FSL's `fsl-replay`, which
  defines `TerminalValue` and the replay result and refusal types; FSL ADR-013 O-16 and C-09, ADR-011
  T-13 and FR-121; FSpec FR-331. The `Inconclusive` terminal value and its `ReplayParity` and
  `ReplayRefused` causes are merged in FSL `main`.
- **Downstream**: [TC-040](../matrix/TC-040-run-outcome-terminal-record.md).

## Status

The `Cancelled` run variant, its direct total-map arm and FR-029-AC-29 are planned under IR-701;
the existing implementation does not yet accept that variant. Its production terminal route is
[FR-040](./FR-040-cancellation-producer.md) through FR-030, with no second terminal publication.

IR-848 (implemented): the evidence input and FR-029-AC-32 to FR-029-AC-36. FR-030 needs no row: Contract IR
`KaniOutcomeKind::ResourceExhausted` and `TimedOut` already map to `Incomplete`, and the IR outcome has no
failure-without-counterexample kind.

Built (Linear IR-465) in `kani/terminal.rs` as `run_terminal_value`, with the typed
`ReplaySettlement` it reads and, in `replay/`, the `From` conversions from every error the replay
path returns, and for the state-clause path (FR-029-AC-16, IR-460). Every built criterion is backed
by a tagged test except one. FR-029-AC-3 is backed for the timed-out and exhausted-unwind-bound
reasons by `tc_040_a_timeout_and_an_exhausted_unwind_bound_are_incomplete`; the direct
`MemoryExhausted` reason is also asserted in `tc_040_time_memory_and_unwind_limits_are_incomplete`.
FR-029-AC-10 is backed:
`tc_040_a_fault_in_any_replay_wrapper_is_failed` builds each fault wrapper the criterion names from
FSL's constructible `InternalFault` (re-exported by `fsl-replay`, `InternalFault::new`, FSL `main`
bcca433, FSL #635) and asserts `Failed` through the whole error. The fault readings of
`StateClauseReplayError::Refused` and `CallSite` are listed under FR-029-AC-10, so FR-029-AC-16
holds only clauses a test asserts. IR-806 owns the proof-subject/strength inputs and the parity
route; `TerminalPairError` has no bounded-shadow variant. FR-029-AC-17, AC-21, AC-22 and
AC-31 are built and tested (IR-806 PR-1: `ProofStrength::parity_refinement`, `tests/it/composite_parity_converter.rs`); AC-19, AC-23 to AC-26 and AC-30 are built and tested by the IR-806 PR-3 production entry `settle_composite_shadow` (`src/replay/composite_shadow_route.rs`, `tests/it/composite_shadow_route.rs`); AC-20 and AC-27 are partial (owner IR-1567). FR-029-AC-18 is covered by the exact
negative post-state replay tests (IR-460); AC-20 has direct report controls, and AC-28's public
report-binding and refusal pass-through is built and tested under IR-666.

Post state outside its range (QSL-634, IR-460). FSL treats inputs as admitted values and outputs
as evidence. An out-of-range pre state or argument
stays refused (`invalid_runtime_input`). An out-of-range post-state value is the subject's output
and so the witness: FSL admits it as an exact out-of-range observation, never clamped, and
replay settles a reproduced violation naming the field, the range and the observed value. CG
maps it to its ordinary violated terminal. FR-029-AC-18 is covered by a normal control and a
real Kani playback of `deposit_debiting` that reaches 0 -> -1.

Two points the map decides, now stated in the Description, Outputs, Behavior and criteria above
(FR-029-AC-11 and FR-029-AC-15). A pair the driver mis-builds is a typed `TerminalPairError`, not a
value. That is a design choice, not a necessity: the map takes the outcome and an optional
settlement so the driver calls one function with one shape, and the typed refusal is asserted by
FR-029-AC-15. A replay that settled `ReproducedWithEvaluatedWitness` in
a category other than `violation` carries no `DisagreementCause` and is not a refutation
(FR-016-AC-13); the conversion reads it as a CG defect, `Failed`, rather than inventing a cause.

Merged in FSL `main`, read at this revision: `TerminalValue::Inconclusive`,
`InconclusiveCause::{ReplayParity, ReplayRefused(Code)}`, `Proved { success_checks: u32 }` read as
vacuous at zero through `ReportedInconclusiveCause`, `Declined { cause, code: DeclineCode }`, and
`TerminalValue::from_replay_refusal`, which the map uses for a refusal `fsl_replay::replay`
returned. `DeclineCode` has a FSL catalog arm, `Qsl(Code)`, and a STD-001 arm, `Std001(Std001Code)`
(FSL #634); this map produces no `Declined`, which only [FR-030](./FR-030-ir-outcome-terminal-map.md)'s
map does.

Vacuous and cover-unsatisfied rows. The Codegen terminal mapping records these as
`Inconclusive(KaniVacuousProof)` with no proof fields, following the IR-1663 ruling. FSL reports
from the separate composite-shadow route retain their own terminal values as described in
FR-029-AC-26.

Setup refusal on data. FSL ruled, relayed on IR-465 (a FSL ruling recorded by the planner), that the
settlement of a non-fault `CallSiteRefusal` depends on when it happens: after a backend refutation,
as in this repository, it is `Inconclusive(ReplayRefused(Code))` with the FSL catalog code;
`Declined` is for a refusal before any backend run, when nothing was refuted. FSL's FR-121 text,
which today says `declined` unconditionally, is being amended to say so under QSL-351. This FR
follows the ruling. `DependencyLockError::Input` is this repository applying the same timing rule:
the relayed answer names the call-site refusal only, and the extension is sound because the same
`DependencyInputRefusal` reaches the map as `CallSiteRefusal::DependencyInput` when FSL builds the
input. `ReplayPackageError::InvalidFunction` and `FrameReplayError::Name` carry no FSL code and are
CG defects, so `Failed`: `InvalidFunction` wraps a discarded `InvalidIdentifier` that has no code,
and `Name` is unreachable as built.

Repeated dependency identity. FSL ruled, relayed on IR-465 (a FSL ruling recorded by the planner),
that this repository deletes its own duplicate pre-check and builds FSL's dependency input, so that
`DependencyInput::new` refuses `DuplicateIdentity` as `invalid_package` with cause
`conflicting-definition`; it arrives as `DependencyLockError::Input` and settles by timing: FSL
settles `Declined` for a refusal before a backend run and `ReplayRefused` after a refutation. This
repository builds the lock only after Kani refuted, so for it the settlement is always
`ReplayRefused`. FSL rejected a second copy of FSL's check here and rejected `Failed`, which would
report an input defect as a fault. FR-016-AC-24 states the builder's behaviour, and FR-029-AC-14
the mapping.

The pre-check in the lock admission and the `Duplicate` variant are deleted, and FSL's
`DependencyInput::new` refuses the repeated identity (FR-016-AC-24, asserted by
`tc_026_a_lock_repeating_a_dependency_is_refused`); the resulting `Input` maps to `ReplayRefused`
(FR-029-AC-14).
