---
id: FR-059
title: "Verify a bound Rust operation postcondition with Verus"
type: FR
org: agent-ix
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-026
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-036
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-307
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-331
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-350
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-353
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-483
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-833
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-838
    type: references
---
# FR-059: Verify a bound Rust operation postcondition with Verus

## Description

When an admitted implementation `operation-contract` item is routed to the
linked Verus provider, Codegen SHALL emit its selected postcondition on the
bound Rust function and return evidence attributable to verifying that function.
The first delivery covers the receiver-local `VersionAdvances` postcondition
on `store::Version::attempt_update`. The proof's subject is that function and
that clause under the recorded representation domain. The local generator
also accepts one explicitly selected checked operation precondition as an
authored method `requires`. A separate local slice covers the parameterized,
Unit-returning `withdraw` operation in the IR-948 `test/bank` profile.

These focused slices describe Verus proof evidence and controls; they do not
authorize an independent Verus request or preparation route. Under the
accepted proof architecture, the operation-contract target is projected once
from FSL's borrowed job, resolved once by `rule-function` against the
Driver-retained `UserSourceSnapshot`, and passed as a shared prepared member
to this Verus adapter and the Kani adapter. The selected authored precondition
and postcondition are checked members of that same prepared inventory. The
Verus renderer consumes the prepared binding and evidence; it does not repeat
source selection, derive a separate domain, or invent a premise. The body
remains the production definition. Existing narrow fixtures qualify only the
facts and controls they exercise and do not admit other operations or
representations.

### Compiler evidence for a prepared resolver member

For the prepared resolver entry, Codegen SHALL compare the ordinary Rust
compilation of the sealed user package with the compilation of the sealed
ordinary Rust package produced by proof erasure. Both compilations use the
admitted Cargo and rustc installation, target, features, configuration and
profile. Codegen SHALL require the recorded lock, verify both source snapshots,
resolve the package graph in confinement without network or ambient Cargo
configuration and bind compiled dependencies to their captured inputs.
For local path dependencies in a shared source mount, the qualification
comparison SHALL seal and compare the whole mount to cover source reads
across package directories. Missing locks, dependencies outside the
retained inputs and uncaptured expansion inputs SHALL refuse comparison.

Codegen SHALL resolve the authored receiver and method in the ordinary
compiler's expanded items and confirm their compiler identity in both
compilations. It SHALL compare complete expanded token streams and typed MIR
for the compilation unit, and require equality of the dependency inputs.
Qualification of the prepared resolver SHALL compare the authored and
expanded ABI projections independently of source spelling and spans. The
qualification result SHALL retain the opaque comparison receipt and the
source projection for the exact sealed source and selected item. A receipt
for a different snapshot, method, dependency graph or erased implementation
SHALL give no qualification result.

The Driver source owner SHALL bind the production source, resolved dependency
and generated-input closure, and complete build profile to the admitted
invocation. The Verus artifact producer SHALL authenticate the sealed erasure
against the exact emitted artifact received by the verification runner.
Production proof credit requires both producer bindings. The local capture
compares two candidate inputs under a fixed host, default-feature development
profile. The public prepared resolver and emitter continue to expose
source-only projections without proof credit. The compiler comparison of
those projections and prepared material is compiled only for qualification
tests until the production handoffs exist.

## Inputs

- The routed item, its original checked package and occurrence, its checked
  postcondition body, operand types and operation observation anchors.
- The same occurrence's complete owner-exported abstraction bindings from
  FSL FR-307, including the concrete Rust spellings of the operation,
  receiver and referenced field.
- For the routed case, the original FR-833 admitted package manifest, its
  one library target and the admitted verifier selection, which names an
  executable or installation entry point. Execution also takes the original
  caller deadline, cancellation and bounded process limits.
- For the local generation entry only, the typed `VerusEmissionKind` selection
  and checked occurrence, with the bound Rust function identified separately
  for `RustLoopInvariant`. A `Postcondition` selection may also carry one
  optional checked operation-precondition occurrence and its full
  occurrence-bound owner export. For a parameterized operation, the checked
  operation declaration supplies parameter identities, types and bounds; the
  selected occurrence's fresh complete owner export authenticates their
  concrete Rust argument spellings.

## Outputs

Generation returns one associated Rust artifact or an item-local typed
refusal. Execution returns typed evidence for that artifact and invocation or
a typed execution refusal. The Driver passes eligible evidence to the owning
FR-331 settlement, which defines the wire basis and certification.

## Behavior

### Item admission and Rust address

The linked adapter SHALL follow [FR-026](FR-026-backend-adapter-contract.md)
and [ADR-002](../../decisions/ADR-002-backend-adapter-boundary.md) Q4. The
linked descriptor for the existing slice is `verus` and advertises only
`operation-contract` in `unbounded` mode, with no finite-bound domains.
FSL owns candidate selection under FSpec FR-290 and FR-838 as specified
at the Codegen boundary by FR-019. It may supply an eligible Verus candidate
automatically or from an admitted named selection. The `crate` and `toolchain`
options supply execution configuration after selection. The existing
`VersionAdvances` control uses explicit selection. The automatic inductive
route is planned and this requirement's qualified slice supplies no evidence
for a wider Verus scope. The negotiated provider, item index and claim
occurrence SHALL carry through
[FR-022](FR-022-routed-generation.md) unchanged. The Verus generator
SHALL consume the checked clause and the full binding projection for that
occurrence. A membership-only result does not establish the Rust spelling
of an operation or field. Codegen SHALL preserve the FR-353 unbound-item
refusal with the names and owning model identities from the exporter.

FR-833 admits and resolves the `crate` and `toolchain` options once under the
native request path rule. It owns option diagnostics and selects the one
library target of the manifest. Codegen SHALL consume the original admitted
target and executable or installation entry point from the Driver. It SHALL
check their association with the routed occurrence and generated artifact
before using them. Codegen uses that entry point and the matching compiler
identified by the selection probe. It performs no second native path resolution,
library target selection or verifier search. Within the admitted library,
Codegen SHALL resolve exactly one definition of the binding's Rust function.
The first delivery admits an inherent method with
an identified `&mut self` receiver, no other parameters and a Boolean return.
Use the same named-subject addressing as the Kani generator, with the subject
path taken from the checked operation binding. Emission SHALL annotate the
definition whose body Verus checks, preserving the implementation body. The
original package sources stay intact. A different function with the same
unqualified name, a synthesized wrapper, an assumed specification, or another
implementation body supplies no proof for this target.

If a referenced model field has no authored mapping in the object binding,
the item SHALL refuse `missing_declaration`/`missing-name`, naming the
effective field, its owning model identity and the referring checked locus.
If an authored path, receiver or field cannot resolve uniquely in the
selected Rust target, or resolves to the wrong Rust role, the item SHALL
refuse `invalid_model_binding`/`malformed-declaration`, naming the authored
binding and attempted Rust target at the referring locus. These refusals
occur before verification. Unresolved, stale or mismatched inputs produce no
proof-bearing artifact or run result.

### Local loop annotation exclusion

The local generation entry takes `VerusEmissionKind` with two values,
`Postcondition` and `RustLoopInvariant`. It accepts a real checked state
invariant occurrence and an explicitly bound Rust function as the selection
for `RustLoopInvariant`. That mode SHALL refuse the item before lowering or
looking up an actual loop, with `unsupported_projection`/
`unsupported-requested-capability`, form `loop-invariant`, reason
`rust-loop-addressing`, and the selected invariant's referring locus. It
emits no artifact. An independent `Postcondition` request over the same
checked package keeps its result. This typed input is local; the FR-483
native route only supplies `Postcondition`. An authored state invariant
does not itself designate a Rust loop, and native prove has no loop
annotation selection.

### Explicit authored operation precondition

For local `Postcondition` generation, the caller may explicitly select one
checked operation precondition by its occurrence and supply that occurrence's
full owner-exported binding projection. The generator SHALL resolve the
occurrence from the same original checked package as the selected
postcondition, require `Precondition` kind, and require equal effective
context and exact operation identity. It SHALL freshly export and compare the
precondition's complete binding projection, consume only that export, and
retain the precondition occurrence with the artifact. It SHALL charge source
use setup and every location advance for both selected occurrences to the
same original `SourceUseBudget`, visiting the postcondition before the
precondition. The first source-use refusal SHALL retain its original cause
and locus; no traversal resumes after a refusal, and either occurrence's
failure produces no artifact. The precondition's selected field read SHALL
be associated with its exact checked query and referring locus. A missing,
mismatched or stale precondition produces a typed item-local refusal and no
artifact.

The selected precondition is an authored method `requires` clause. It is
separate from the representation premise below and SHALL be emitted exactly
from the selected checked body. With no selected precondition, generation
emits no authored `requires` clause. The generator SHALL NOT discover,
select, assume or omit a precondition by name or by scanning for clauses that
share a method; it SHALL NOT substitute a synthesized restriction for the
selected body. This slice supports only a checked integer field read compared
with an exact integer literal by `<`. The field must be the receiver's
checked pre-state field, projected through its full owner binding. Other
operators, operands, aliases, fields or observations receive a typed,
source-located refusal naming the precondition occurrence and form; a
precondition refusal SHALL NOT be reported as a postcondition refusal.
The existing concrete receiver inhabitant at model value `0` SHALL satisfy
the complete generated entry premise, including any selected authored
precondition. If it does not, generation SHALL return a typed refusal at the
precondition occurrence and produce no artifact; it SHALL NOT assume
satisfiability or invoke a general evaluator or solver.

### Integer representation and emitted clauses

For the first subject, bind `self.versionNumber` to `self.number`. Verify
that `number` is `i64` and that the entire checked closed interval `[0, 1000]`
is exactly representable. Convert entry and exit `i64` values to mathematical
integers before comparison or addition. A domain with values outside the Rust
range, or a projection whose value cannot be preserved exactly, SHALL refuse
the item as `unsupported_projection`/`unsupported-requested-capability`
at that projection's checked field-read locus, with form `postcondition`
and reason `inexact-integer-representation`. An
intersection, truncation or clamping is not a bound.

The selected authored postcondition is an `ensures`. Since `i64` by itself
permits states outside the model domain, the generator SHALL emit a distinct
representation `requires` over the exact admitted model entry interval. If
the caller selected an authored precondition, its exact `requires` is emitted
as a separate conjunct with that representation premise. A bound already
established by the representation needs no additional assumption. Codegen
SHALL retain the entry range as a representation premise in the artifact's
evidence. An unselected model precondition, an assumed post-state bound and a
narrower representation premise such as `number <= 999` are forbidden.

The first slice establishes satisfiability with the concrete entry
`store::Version { number: 0_i64 }`. The generator SHALL check that this is
a constructible receiver in the admitted target, that its field projects
exactly to model integer `0`, and that it satisfies the complete emitted
entry premise. It SHALL retain that evidence with the artifact. A receiver
or a premise for which this check fails provides no eligible proof evidence.
The check establishes one inhabitant of the premise; the method run still
checks the postcondition over the entire admitted domain. This evidence is
separate from the FR-331 Verus basis.

Write the postcondition against three observations: `p` is the field at entry,
`q` the field at exit and `r` the Boolean return. The representation entry
premise is `0 <= p && p <= 1000`. Any selected authored precondition is
emitted separately from that premise. The emitted postcondition is
semantically equivalent to
`0 <= q && q <= 1000 && (r ==> q == p + 1) && (!r ==> q == p)`, with
the exit projection's range a checked obligation. The renderer SHALL take the
typed clause, field selection and bounds from the admitted input. It SHALL
refuse other expression forms in the first delivery. The checked result
covers this clause and its observed receiver field. Other fields, frame
preservation, population conformance, and whole-operation FR-485 refinement
require their own evidence.

### Parameterized Unit withdrawal

For the IR-948 balance slice, the selected postcondition and optional selected
precondition SHALL be checked clauses of the same original package, owner,
context and exact operation. The generator SHALL freshly export and compare
the complete binding for each occurrence and charge both traversals to the
original source-use budget, retaining the selected precondition occurrence
and the checked parameter association in the artifact. The fresh complete
owner export authenticates the concrete Rust argument spelling through the
checked `FrameBinding.parameters` entry; it does not supply the parameter's
domain. The generator SHALL resolve that parameter identity against the
original checked operation declaration and take its type and inclusive
integer bound only from that declaration. Neither the Rust argument's type
nor caller input supplies or narrows a model bound. It then SHALL resolve the
mapped argument to one unique Rust method parameter. This slice admits exactly
one required integer parameter, `amount`, whose checked bound is `[0, 100]`,
mapped to one method argument of type `i64`; it admits a Unit-returning method
only. Missing, additional, stale, ambiguous, wrongly typed or differently
bounded arguments receive a located typed refusal and no artifact. The
generator SHALL preserve the original Unit return and method body. A method
adapter may bind `let balance = &mut self.balance;` and place the original
IR-948 statement `*balance -= amount;` directly in the verified method; it
SHALL NOT delegate the debit to an unverified helper. The under-debiting
mutant places its original statement `*balance -= if amount > 0 { amount - 1 }
else { 0 };` at the same location. The generator SHALL not invent a Boolean
result or change either customer's body.

For the profile's `Account.balance: Int[0, 100]`, the supported checked
precondition is `amount <= self.balance`; the supported checked postcondition
is `self.balance = pre(self.balance) - amount`. Their checked reads are
respectively the exact `amount` parameter and `Account.balance` at the
specified operation observations. The renderer SHALL support integer
less-than-or-equal, subtraction, addition used by the literal control, and
exact checked integer literals. It SHALL widen every operand to mathematical
integers before comparison or arithmetic. It SHALL emit distinct inclusive
entry premises for `balance` and `amount`, the authored `amount <= balance`
precondition separately, the exit range for `balance`, and the exact
postcondition. Other widths, bounds, operators, observations or projections
receive a typed source-located refusal at the owning clause or binding locus.
The positive complete-premise witness is `balance = 0, amount = 0`; failure
of that witness is a refusal and cannot qualify an artifact.
A checked parameter domain that excludes `0` fails that witness whether or not
a precondition is selected. The refusal reason is `receiver-inhabitant`, at the
precondition occurrence when one is selected and with form `postcondition`
otherwise.

### Bounded run and evidence handoff

The run entry SHALL check association with the exact original package and
occurrence, admitted target and function, generated bytes, and original
execution selection before probing. Under FSpec FR-290 and FR-331, after
successful generation a bounded selection probe of the admitted entry point
records the exact expected Verus version and identifies its matching Rust
toolchain. A second bounded pre-run probe of the same entry point reads the
observed version independently and checks it against that selection. The
final probe also confirms the selected Rust toolchain still matches and its
compiler is available. Only a passing pre-run
probe permits verification of the associated annotated target, using the
selected verifier and that compiler for the target and dependencies. The
proof run SHALL check the body and all generated obligations. The runner
SHALL retain effective verifier option strings in argument order, excluding
the executable and positional inputs, and retain the complete invocation.

The runner SHALL use the existing bounded child-process mechanism. The
original caller deadline and cancellation apply across both probes and
verification, and a stop terminates the owned process group. Both probes
and verification consume the same original caller budget. A probe's own
bound is distinguished from caller cancellation or expiration of the
original caller deadline.

Only a complete successful run that identifies the selected function as
verified and reports no verification errors supplies positive evidence. A
successful process exit with zero functions verified, or a summary that
cannot be attributed to the selected function, supplies no such evidence. A
completed check reporting an attributable failed obligation supplies failure
evidence. The adapter SHALL retain the following typed phase evidence and
pass it to FSL through Driver for the corresponding settlement.

| Observed phase and outcome | FR-331 settlement |
| --- | --- |
| Either probe finds the verifier or matching compiler missing, reports an error or exhausts its own bound, or the pre-run probe observes a different verifier version. | `unsupported` with `unsupported_projection`/`tool-unavailable`, naming `operation-contract` and `verus`. A mismatch includes `expected_version` and `observed_version`. The `supported` disposition and emitted artifact are retained. No verification process starts. |
| Verifier or matching compiler becomes unavailable after a passing pre-run probe. | `failed` with `unsupported_projection`/`tool-unavailable` naming the same kind and backend, retaining the `supported` disposition and artifact. |
| Verification reaches a time or resource limit. | `incomplete` with the original timeout or resource-exhaustion cause, keeping the artifact. |

Caller cancellation, caller deadline, incomplete output, ordinary compilation
error and verifier failure retain their original typed causes. No stop yields
a basis or counterexample. The adapter launches no fallback candidate, mode,
verifier or compiler. FR-350's VER-01 keeps the prior SMT settlement and
certification with the Verus availability warning.

The run evidence SHALL retain the exact claim and selected Rust function,
artifact and invocation identities, declared domain and effective assumptions,
the observed tool, version and toolchain, effective options, bounded tool
output and typed outcome. These are producer facts under
[FR-036](../../evidence/functional/FR-036-source-obligation-census.md).
For a successful checked function, FR-483 delegates to FR-350 and the FSL
settlement uses FR-331's `verus` proof
basis with the Rust path components and the actual `tool` (`name`,
`version`, ordered `options`). It settles `proved`, `uncertified`. That
settlement cannot satisfy `require_certified`.
An attributable failed obligation without a replay-confirmed counterexample
supplies `inconclusive` evidence with cause `verus-obligation-unproved`.
FSL requires a replayable counterexample before it settles `refuted`.
Native diagnostics and fixture values supply no counterexample. FR-350-AC-4
remains open for this delivery.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-059-AC-1 | The FSpec ConfigVersion fixture with the full checked relation selects the `VersionAdvances` occurrence. Generation puts the exact entry-domain premise and scoped postcondition on `store::Version::attempt_update` in the selected library source. Equal inputs yield byte-equal artifacts. A same-named function elsewhere is unchanged. | Test |
| FR-059-AC-2 | The accepted installation entry point selects the original library and matching compiler even with ambient decoys. Removing the operation or effective field mapping yields `missing_declaration`/`missing-name` with its model owner and referring locus. An unresolved or wrong-role Rust target yields `invalid_model_binding`/`malformed-declaration` with the binding, attempted target and referring locus. Replacing `i64` storage with `i8` yields `unsupported_projection`/`unsupported-requested-capability`, `postcondition`, `inexact-integer-representation` at the field read. A workspace-only manifest or a package without a unique library target yields FR-833 `invalid_capability`/`invalid-option-value` for `crate` at option admission, before the adapter. Refused items start no verification and preserve sibling results. | Test |
| FR-059-AC-3 | The emitted logic admits entry `1000` and checks exit `1000` for an unchanged `false` return. A mutant increments the `i64` field and returns `true` throughout the admitted interval. At entry `1000` it reaches exit `1001` and violates only the exit-domain conjunct, while the mathematical equation holds for every admitted entry value. Inspection finds no `pre <= 999` premise or exit-domain assumption. | Test |
| FR-059-AC-4 | A local `RustLoopInvariant` request with the checked `ParentOrder` invariant and bound `store::Version::attempt_update` returns item-local `unsupported_projection`/`unsupported-requested-capability`, `loop-invariant`, `rust-loop-addressing` at the invariant locus, before loop lookup. It produces no artifact and leaves an independent `Postcondition` request's artifact unchanged. | Test |
| FR-059-AC-5 | The closed Verus adapter route verifies the selected false-returning unchanged body, records `store::Version { number: 0_i64 }` satisfying the complete generated entry premise, and hands typed evidence via Driver to FSL for FR-331 `proved`, `uncertified`. A mutant returning `true` with the field unchanged yields `inconclusive`/`verus-obligation-unproved` without a replayed counterexample. This evidence and basis contain no Kani cover result. | Test |
| FR-059-AC-6 | Separate controls for either probe's missing verifier or matching compiler, error or own bound exhaustion, and pre-run version mismatch settle `unsupported` with `unsupported_projection`/`tool-unavailable`. The mismatch retains the exact expected and observed versions. Tool loss after passing the pre-run probe settles `failed` with the same cause. Verification limit stops settle `incomplete` with their original causes. Each retains the artifact and supported disposition with no fallback, basis or counterexample. A swapped occurrence, changed target or artifact, zero verified functions, ambiguous attribution and malformed or truncated evidence give no successful proof. | Test |
| FR-059-AC-7 | Local `Postcondition` generation with no selected precondition emits no authored `requires` and retains the existing representation premise and byte-identical no-pre artifact. A selected checked precondition is accepted only when its occurrence and fresh full binding export belong to the same checked owner, context and exact operation as the selected postcondition; its source uses are charged to the original budget and its occurrence is retained. The supported `self.versionNumber < n` form emits that exact authored entry predicate separately from the exact `[0, 1000]` representation premise, and the existing zero receiver satisfies the complete premise. A selected `< 0` precondition produces a located typed refusal with no artifact, since the zero receiver does not satisfy it. With `< 1000`, real Verus verifies an unconditional increment body, a caller at `999` verifies and a caller at `1000` fails specifically at the authored precondition. Changing only the authored condition to `< 1001` admits `1000` and real Verus rejects the resulting `1001` exit as a failed postcondition. With `< 999`, a caller at `998` verifies and a caller at `999` fails at the authored precondition. Other term forms and mismatched occurrences/bindings receive located typed refusals with no artifact. | Test |
| FR-059-AC-8 | For the checked `test/bank` withdrawal operation with `balance: Int[0, 100]`, `amount: Int[0, 100]`, selected `CanAfford { amount <= self.balance }` and `Debited { self.balance = pre(self.balance) - amount }`, generation binds the checked `amount` identity through the full owner export and `FrameBinding.parameters` to the unique Rust `i64` argument of the original Unit method. It emits separate inclusive field and parameter entry premises, the exact selected authored precondition, the exit field range, and the postcondition widened to mathematical integers; it preserves Unit and the method body. The complete premise admits the concrete witness `(balance=0, amount=0)`. Other parameter identities, bindings, widths, bounds, observations and term forms refuse at their owning locus. Real Verus proves the healthy body `*balance -= amount` through a transparent method adapter. It rejects the IR-948 under-debiting body at the `Debited` obligation. A translation changing `<=` to the reversed order fails the exit-range obligation; changing it to `<` rejects a valid equal-balance caller at the call precondition. Replacing the postcondition's checked `amount` read with `0` and changing subtraction to addition each fail a postcondition obligation. A separate checked postcondition with `+ 37` on both sides proves with the healthy body and fails when only one emitted `37` is mutated, establishing exact integer-literal lowering. Every reported failure is attributable to a Verus proof obligation, not generation, parsing, typing or tool failure. Existing ConfigVersion generation and refusals, including the no-pre artifact, remain byte-identical. | Test |
| FR-059-AC-9 | The runner accepts only an opaque generator-owned artifact and derives the target and generated source bytes from it. Before any process launch it requires the artifact's original library source to match its recorded digest and scans that exact source snapshot using the generator's bounded regular-file limit on both reads. The scan refuses calls to `assume` and `admit` that do not resolve to a unique local function, `#[verifier::external_body]`, and `assume_specification!`; comments, strings and identifier substrings do not trigger these refusals. Every other callable expression must resolve to one unique local free function or constructor. The scan refuses a call if a lexical parameter or any block-scope binding or item, including module, constant, static, type or nested function items, shadows its first path segment; enclosing block-item bindings remain in force while nested functions are scanned. Calls outside an audited function body are refused, including calls in const, static and associated const initializers, enum discriminants and const blocks. It refuses absolute callable paths with a leading `::`, inherent impls with qualified owners and type-qualified associated calls because the closed scanner cannot establish their Rust resolution. Receiver method calls are admitted only for `self` in an inherent impl with an unqualified local type owner and one unique matching method. Unresolved or unsupported call and method targets refuse with the source-closure reason. A unique local function named `assume` or `admit` remains admissible when the call resolves to that local function. The supported user source is one self-contained file with inline modules: out-of-line modules, source-including macros, other macros, imports, foreign declarations, trait implementations and non-document attributes refuse as unsupported source. Generated Verus wrappers are trusted only as part of the generator-owned artifact and are not exempted by a text scan. Verus receives the artifact's exact generated bytes from a private runner-owned staging location, never a caller-edited generated file. The run record retains original source path/digest, generated source digest and selected function. Crate-root selection and an inline module named `root` produce distinct verifier argument forms. Stale source and each forbidden form refuse before verifier launch; source changed during the version probe is refused before proof launch. A real generated artifact verifies with the pinned Verus executable. | Test (TC-072) |
| FR-059-AC-10 | The runner returns distinct typed outcomes for each observed stop. A pre-run mismatch or disagreement between selection and final probes returns `ToolUnavailable` with the expected and both observed versions; an unrecognized token or malformed response is `Refused`. A missing executable remains `MissingTool`. A completed nonzero Verus run is `CompilationFailed` only when coherent compiler-stage JSON metadata reports `encountered-error=true`, `encountered-vir-error=false`, `verified=0`, `errors=0`, non-whole-crate mode, the pinned version, and stderr has a Rust compiler diagnostic headed `error[E<digits>]:` followed by a nonempty message; pre-proof compiler errors need no function-detail entry. A selected proof result is usable only with coherent nonzero proof-error metadata, the selected `func-details` object and both note arrays well-formed, and a source-located Verus diagnostic block whose generated-source location falls within the selected function's generated source span. The span lookup preserves the typed crate-root versus inline-module selection, including an inline module named `root`. A solver resource marker becomes `Incomplete(SolverResourceLimit)` only in the selected error headline, and only a source location attached to that same error block can bind it to the selected function. Peer warning, note, or help diagnostics cannot lend their source span to a preceding error. Missing/malformed target evidence, generic verifier `error:` headings, absent version metadata, and incomplete compiler diagnostics remain `Refused`. The runner's own wall-clock deadline remains `TimedOut`, and caller cancellation and process capture/memory/input stops remain `Stopped` with their existing typed causes. | Test (TC-073) |
| FR-059-AC-11 | A linked Verus operation-contract item is accepted only from the same prepared member and source snapshot used by the Kani adapter. An independently supplied `VerusGenerationRequest`, repeated live-source read, caller-provided expected result, or Verus-only target resolution cannot produce a proof-bearing artifact. The adapter retains its named refusal and stop distinctions, and an unproved Verus obligation provides no replay input or proof credit. | Test and Inspection |
| FR-059-AC-12 | The qualification comparison uses a verified sealed source with an exact lock and captured dependency inputs. An ordinary library with an out-of-line module, an import, a derive and a declarative macro reaches compiler expansion. A missing lock, absent external dependency or changed dependency content refuses capture or comparison. A change to a file read by a dependency across package boundaries refuses comparison even when that dependency directory is unchanged. | Test |
| FR-059-AC-13 | The expanded receiver and method agree with the compiler item identity. Equal tokens and typed MIR produce a comparison receipt for the exact source and selected item. A changed selected body, changed callee or substituted method gives no receipt for the original selection. The diagnostic comparison carries no authority to prove an artifact without both producer bindings. | Test and Inspection |
| FR-059-AC-14 | The public prepared resolver and emitter expose the source-only projection with compiler verification unset. Qualification compares that prepared material with the ordinary Rust comparison receipt for its exact source and method. Distinct authored and expanded source text and spans are admitted when the ABI projections agree. A receipt for an equal-byte but foreign source owner or a different named method is refused. | Test |

## Dependencies

- FSpec [FR-350](ix://agent-ix/filament-specification/FR-350) and [TC-267](ix://agent-ix/filament-specification/TC-267) own the first case's conformance and open replay requirement.
- [TC-037](../matrix/TC-037-backend-adapter-contract.md) records the Codegen adapter and evidence controls.
- [TC-038](../matrix/TC-038-linked-verus-operation-preconditions.md) records local selected-precondition generation and installed-Verus controls.
- [TC-072](../matrix/TC-072-verus-runner-trust-boundary.md) records artifact binding and assumption refusal controls.
