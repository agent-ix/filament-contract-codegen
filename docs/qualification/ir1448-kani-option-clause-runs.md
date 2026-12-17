# IR-1448 option clause runs through CG's runner

Each Kani row is a CG-generated harness compiled from FSL source (`amount` typed by an option over
`Int[0, 1000]`) and executed through the two-phase runner (FR-017-AC-63) with the installed backend.
One job at a time, 24 GiB cgroup, no swap, each verdict in its own scope. The memory column is the
scope's cgroup `memory.peak`, which covers the test binary and the backend. Probe context:
`ir1448-kani-option-probe.md`, which is not CG evidence.

This is a historical run snapshot from before the funded tuple-position accessor was integrated in
Codegen. The tuple refusal below records the then-current implementation; the replacement tuple
controls are in code but await validation with the coordinated Contract IR/FSL model cohort.

| Criterion | Fixture | Verdict | Wall | cgroup memory.peak | Witness (presence, payload) |
| --- | --- | --- | --- | --- | --- |
| FR-054-AC-3 | `result = present(amount)`, subject `present` | Verified, cover satisfied | 3.1 s | 392,069,120 B | none |
| FR-054-AC-3 | equivalent package `result = (not present(amount))`, same subject | Falsified | 18.4 s | 1,925,926,912 B | presence 0, payload 0 |
| FR-054-AC-4 | `result = (present(amount) implies value(amount) <= 1000)`, subject `!present \|\| value <= 1000` | Verified, cover satisfied | 15.0 s | 1,122,131,968 B | none |
| FR-054-AC-4 | same claim, subject `!present \|\| value < 1000` | Falsified | 45.1 s | 4,631,707,648 B | presence 1, payload 1000 |
| FR-054-AC-7 | same claim, subject `present && value <= 1000` | Falsified | 45.5 s | 4,851,875,840 B | presence 0, payload 0 |

Falsified runs fail at the step "the produced V2 Boolean result agrees with the independent checked
condition". Wall is the runner's own time; the lock queue is not counted.

## Oracle-side mutants

The runner refuses a crate whose library does not contain the harness source byte for byte, so a
hand-edited generated oracle cannot go through it. The oracle mutant of FR-054-AC-3 (the presence
read returns its negation) is therefore run as the equivalent package above. The oracle mutants of
FR-054-AC-5 and FR-054-AC-6 have no equivalent package, because the FSL checker refuses an unguarded
`value(...)` (`unproved-presence`); they are host stop probes of the generated oracle compiled in a
scratch crate, not Kani verdicts. Only the guarded oracle's `value` step is called; the unguarded
claim's produced result and an assume-presence mutant are not run, so AC-5 and AC-22 are PARTIAL:

- absent read: `Err(Undefined)`; present read of 7: `Ok(7)`; a default payload 0 in place of the
  stop completes with `Ok(0)`.
- guarded claim at presence 0, payload 0: `Ok(true)`; the same oracle with the consequent
  evaluated before the presence test: `Err(Undefined)`.

## Host enumeration

The unchanged harness body runs on the host over presence x payload `-2..=1003`:
1002 draws are admitted (the absent draw at payload 0 and the present draws `0..=1000`) and the
healthy subject passes each. The `not present` oracle against the subject `present` fails all 1002
admitted draws, presence 1 / payload 0 included (a host enumeration, FR-054-AC-3). With the canonical-absent assumption removed the absent draw is
admitted at payload 1 as well; with the present bound widened payload 1001 is admitted.

## Not reachable or not run (PARTIAL, unowned, planner to assign)

- The source fixture checks and strictly admits both guarded reads `value(amount)[0]` and
  `value(amount)[1]` over an option of a tuple of `Int[0, 1000]` and `Boolean`. The Option type
  references the admitted `model/tuple_value_type` node, which carries an empty aggregate body.
  Codegen returns `OptionNotLowered` with reason `TuplePayloadNotLowered`, detail
  `tuple_value_type`, and the exact node of `present(amount)`. No harness is emitted. Tuple
  lowering and playback await a funded read of the complete layout from Contract IR.
- The direct option of an option (FR-054-AC-11) is refused by the pinned model intake with
  `Option<Option<T>> has no spelling`.
- Record field read as an option (FR-054-AC-12): a `field?` slot and a required `Option<T>` field
  are both typed option by the checked package, and both are refused `NullablePresence`.
- `Some` (FR-054-AC-13): the FSL checker elides it, so no `filament.op.option.some` node exists and
  the clause is refused by the generic `V2ClauseConditionNotRendered`. Rewriting a `present`
  application's identity to `filament.op.option.some` on the wire is refused at package admission
  (`UnknownOperation`). Unit tests feed the classifier constructed input for `NestedOption` and
  `OptionOperationNotLowered` (not reached via FSL).
- Option reads outside a Boolean-result postcondition over a parameter: a precondition reading the
  option is refused by the generic `V2ClauseConditionNotRendered` (pinned by a test). An invariant
  over `self.amount` and `result = value(amount)` are refused by the FSL checker (`ill_typed`); the
  latter is only an integer-vs-Boolean mismatch against the fixture's Boolean result, so it says
  nothing about an option read under an integer result. An integer-result fixture and an option
  state field fixture are not built (unowned, planner to assign).
- Non-scalar payload (FR-054-AC-10): bounded text and String have source-backed typed refusals.
  Other payload families still lack a complete fixture matrix. The eager-read mutant of AC-6
  remains a host stop probe, and the combined refusal and precedence matrices remain partial.

## Linked record Option evidence

The harness reads the selected model record fields through Contract IR and draws presence, Boolean
`flag` and bounded integer `n`. The host runs enumerate 2003 admitted draws exactly once and
distinguish a mutant that permits a true flag on an absent record. Strict playback restores one
logical Option and checks the canonical absent payload. The host tests also exercise a record-held
Option's `NestedOption` refusal, a native Integer payload's `requires_bound` disposition naming
the payload node, and the first refusal between an option and an unsupported operator.

| Fixture | Receipt | Outcome | Process-group peak RSS |
| --- | --- | --- | --- |
| Healthy linked `Option<Pair>`, `n <= 1000` | ix-build r20460 | Verified, cover satisfied | 60,252,160 B |
| Linked subject uses `n < 1000` | ix-build r20461 | Falsified in the witness phase, produced-result assertion, present record with `n = 1000` | 32,296,960 B |

Installed Kani 0.68.0 and CBMC 6.11.0 ran serially with a 16 GB ix-build memory request.
The retained mutant wall time is 1.2 s. The healthy test's individual wall time was not printed.
The first mutant attempt in r20460 hit a Kani compiler filename limit before a verdict.
The successful r20461 retry changed only the scratch crate name.
