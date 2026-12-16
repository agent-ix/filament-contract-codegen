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
  - target: ix://agent-ix/filament-specification/FR-833
    type: depends_on
---
# FR-059: Verify a bound Rust operation postcondition with Verus

## Description

When an admitted implementation `operation-contract` item is routed to the
linked Verus provider, Codegen SHALL emit its selected postcondition on the
bound Rust function and return evidence attributable to verifying that function.
The first delivery covers the receiver-local `VersionAdvances` postcondition
on `store::Version::attempt_update`. The proof's subject is that function and
that clause under the recorded representation domain.

## Inputs

- The routed item, its original checked package and occurrence, its checked
  postcondition body, operand types and operation observation anchors.
- The same occurrence's complete owner-exported abstraction bindings from
  FSL FR-307, including the concrete Rust spellings of the operation,
  receiver and referenced field.
- The resolved `crate` and `toolchain` paths from the FR-833 item options,
  and the original caller deadline,
  cancellation and bounded process limits.

## Outputs

Generation returns one associated Rust artifact or an item-local typed
refusal. Execution returns typed evidence for that artifact and invocation or
a typed execution refusal. The Driver passes eligible evidence to the owning
FR-331 settlement, which defines the wire basis and certification.

## Behavior

### Item admission and Rust address

The linked adapter SHALL follow [FR-026](FR-026-backend-adapter-contract.md)
and [ADR-002](../../decisions/ADR-002-backend-adapter-boundary.md) Q4. The
linked descriptor is `verus` and advertises only `operation-contract` in
`unbounded` mode, with no finite-bound domains. FSpec FR-290 admits this
provider as a candidate only when the item explicitly names `verus` in
`backend`. Existing unnamed prove and analyze requests keep their candidate
sets. Supplying `crate` and `toolchain` alone does not select Verus. The
negotiated provider, item index and claim occurrence SHALL carry through
[FR-022](FR-022-routed-generation.md) unchanged. The Verus generator
SHALL consume the checked clause and the full binding projection for that
occurrence. A membership-only result does not establish the Rust spelling
of an operation or field. Codegen SHALL preserve the FR-353 unbound-item
refusal with the names and owning model identities from the exporter.

The `crate` option SHALL identify the actual package's `Cargo.toml`, resolved
once by the native request owner under FR-833. The `toolchain` option SHALL
identify the explicit Verus executable within its installation, resolved by
the same rule. FR-833 owns the separate refusals for unknown options and
missing `crate` or `toolchain` before generation. Codegen SHALL resolve exactly one
library target of that package and exactly one definition of the binding's Rust
function in that target. The first delivery admits an inherent method with
an identified `&mut self` receiver, no other parameters and a Boolean return.
Use the same named-subject addressing as the Kani generator, with the subject
path taken from the checked operation binding. Emission SHALL annotate the
definition whose body Verus checks, preserving the implementation body. The
original package sources stay intact. A different function with the same
unqualified name, a synthesized wrapper, an assumed specification, or another
implementation body supplies no proof for this target.

If a referenced model field has no authored mapping in the object binding,
the item SHALL refuse `missing_declaration`/`missing-name`, naming the
effective field, its owning model identity and the referring locus. If an
authored path, receiver or field cannot resolve uniquely in the selected Rust
target, or resolves to the wrong Rust role, the item SHALL refuse
`invalid_model_binding`/`malformed-declaration`, naming the binding and the
attempted target. These refusals occur before verification. Unresolved, stale
or mismatched inputs SHALL produce no proof-bearing artifact or run result.
A valid selection of a **loop invariant** is out of scope for the first
delivery and SHALL settle item-local `unsupported` as
`unsupported_projection`/`unsupported-requested-capability`, with form
`loop-invariant` and reason `rust-loop-addressing`. A loop requires a checked
binding to an actual loop statement and its observations. A line number,
source order or occurrence in the model does not identify that statement.

### Integer representation and emitted clauses

For the first subject, bind `self.versionNumber` to `self.number`. Verify
that `number` is `i64` and that the entire checked closed interval `[0, 1000]`
is exactly representable. Convert entry and exit `i64` values to mathematical
integers before comparison or addition. A domain with values outside the Rust
range, or a projection whose value cannot be preserved exactly, SHALL refuse
the item as `unsupported_projection`/`unsupported-requested-capability`,
with form `postcondition` and reason `inexact-integer-representation`. An
intersection, truncation or clamping is not a bound.

The selected authored clause is an `ensures`. Since `i64` by itself permits
states outside the model domain, the generator SHALL emit a distinct
representation `requires` over the exact admitted model entry interval. A
bound already established by the representation needs no additional assumption.
Codegen SHALL retain the entry range as a representation premise in the
artifact's evidence. An unselected model precondition, an assumed post-state
bound and a narrower premise such as `number <= 999` are forbidden.

Write the postcondition against three observations: `p` is the field at entry,
`q` the field at exit and `r` the Boolean return. The entry premise is
`0 <= p && p <= 1000`. The emitted postcondition is semantically equivalent to
`0 <= q && q <= 1000 && (r ==> q == p + 1) && (!r ==> q == p)`, with
the exit projection's range a checked obligation. The renderer SHALL take the
typed clause, field selection and bounds from the admitted input. It SHALL
refuse other expression forms in the first delivery. The checked result
covers this clause and its observed receiver field. Other fields, frame
preservation, population conformance, and whole-operation FR-485 refinement
require their own evidence.

### Bounded run and evidence handoff

The run entry SHALL check association with the exact original package and
occurrence, resolved target and function, generated bytes, and execution
selection before launch. It SHALL invoke the selected Verus executable on the
annotated target using the actual package's build context. The probe of that
executable supplies its actual version and matching Rust toolchain, which the
runner SHALL use for the target and its dependencies. The runner SHALL retain
the effective verifier option strings in argument order, excluding the
executable and positional inputs, and retain the complete invocation in run
evidence. The runner SHALL use the existing bounded child-process mechanism,
apply the original
deadline across probes and verification, preserve capture and cancellation
causes, and terminate its owned process group on stop. There is no ambient
crate, toolchain or alternative verifier selection. The proof run SHALL enable
checking of the selected body and all of its generated obligations.

Only a complete successful run that identifies the selected function as
verified and reports no verification errors supplies positive evidence. A
successful process exit with zero functions verified, or a summary that
cannot be attributed to the selected function, supplies no such evidence. A
completed check reporting an attributable failed obligation supplies failure
evidence. Crate or toolchain refusal, unavailable Verus, incomplete output,
timeout, cancellation, compilation error and verifier failure each retain
their typed cause. An unavailable Verus yields `unsupported` with a warning
naming the capability and backend. FR-350's existing SMT-settled case keeps
its settlement and certification with the Verus availability warning.

The run evidence SHALL retain the exact claim and selected Rust function,
artifact and invocation identities, declared domain and effective assumptions,
the observed tool, version and toolchain, effective options, bounded tool
output and typed outcome. These are producer facts under
[FR-036](../../evidence/functional/FR-036-source-obligation-census.md).
For a successful checked function, the Driver uses FR-331's `verus` proof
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
| FR-059-AC-2 | Removing the operation binding or the `versionNumber` field mapping refuses the item as unbound. Renaming only the concrete Rust field, changing its type, losing the full domain on the target type or changing the selected crate to one with an absent or ambiguous target yields the corresponding typed refusal before verification. Each control leaves a supported sibling's result unchanged. | Test |
| FR-059-AC-3 | The emitted logic admits entry `1000`, checks exit `1000` for an unchanged `false` return, and rejects exit `1001` for a `true` return from entry `1000`. The postcondition's increment is exact mathematical addition. Inspection of the generated function finds no `pre <= 999` premise or exit-domain assumption. | Test |
| FR-059-AC-4 | A selected loop invariant refuses as unsupported with a diagnostic naming that form. A postcondition on a different supported item keeps its result, with no loop annotation emitted. | Test |
| FR-059-AC-5 | A selected real Verus run over the false-returning unchanged implementation verifies the exact annotated method and yields evidence for FR-331 `proved`, `uncertified`. With only the method body changed to return `true` while leaving `number` unchanged, the attributable failed obligation yields `inconclusive` without a replayed counterexample. | Test |
| FR-059-AC-6 | A swapped occurrence, changed target or artifact bytes cannot supply evidence for the original item. Exit zero with no verified function, ambiguous attribution, malformed or truncated output, and solver or process stops supply no successful proof evidence. Captured versions, options and causes come from the associated tool probe and bounded verification run. | Test |

## Dependencies

- FSpec [FR-350](ix://agent-ix/filament-specification/FR-350) and [TC-267](ix://agent-ix/filament-specification/TC-267) own the first case's conformance and open replay requirement.
- [TC-037](../matrix/TC-037-backend-adapter-contract.md) records the Codegen adapter and evidence controls.
