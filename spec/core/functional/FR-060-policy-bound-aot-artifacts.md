---
id: FR-060
title: "Generate policy-bound AOT artifacts from admitted entries"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-039
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-306
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-322
    type: references
---
# FR-060: Generate policy-bound AOT artifacts from admitted entries

## Description

When Codegen prepares an ahead-of-time artifact for a selected entry from one
admitted checked package, it SHALL qualify support for that entry and its
selected accounting policy before emission, bind generated checkpoints to the
package's exact checked source occurrences, and return only deterministic
artifacts whose ABI and policy bindings match the request.

This is Codegen's generation and artifact-admission contract for FSL
[FR-306](ix://agent-ix/filament-specification/FR-306).
The AOT backend seam, compiler and toolchain selection, host compilation and
preparation limits, and child-process execution remain owned by their
respective providers; Codegen receives their already selected opaque identity
where artifact identity needs it. This requirement does not widen the closed
`BackendKind` used by the routed Kani/Verus generator arms.

## Inputs

- One admitted checked package and its package ABI, source-map occurrences and
  dependency closure, as consumed under [FR-039](./FR-039-contract-package-consumption.md).
- Selected entry identities and one admitted accounting identity for each
  generation request, with the policy vocabulary and meaning owned by FSL
  FR-306 and STD-794.
- The AOT target and opaque generator/toolchain identities already selected by
  the owning backend seam; Codegen does not resolve or probe them.

## Outputs

- Per-entry capability declarations and typed supported/unsupported
  dispositions.
- For each supported entry, a deterministic artifact and checkpoint map bound
  to the exact checked package, ABI, accounting identity, entry, target and
  source occurrences.
- A typed artifact-admission result that a caller can check before any
  execution begins.

## Behavior

### Entry admission and capability declaration

For each selected entry, the AOT generator SHALL report support only for
qualified tuples of source form, resolved semantic type and operation, with an
explicit `not-applicable` value for an axis that does not apply. A declaration
is specific to that entry and accounting identity; a form-only declaration
does not cover all types or operations of that form. Before emission, the
generator SHALL check the entry and every transitively called checked
function in the admitted package closure against the declared tuples, using
FSL FR-306's deterministic breadth-first declaration traversal and the
admitted source-map array order for occurrences.

If an entry reaches an unsupported construct, Codegen SHALL return a typed
unsupported disposition naming its form, resolved type, operation and exact
package-qualified source occurrence. It SHALL emit no artifact or checkpoint
for that entry. Admission is per entry, so a supported sibling may still
produce an artifact. No other backend is selected as a substitute.

### Occurrence and artifact identity

Each emitted checkpoint SHALL identify the exact source occurrence by its
admitted package identity and FR-322 occurrence key, including `node_id`,
`role` and `ordinal`. A transitive callee's occurrence retains its own
identity when reached from multiple callers, and distinct occurrences of one
node remain distinct. An occurrence from an unrelated entry or a package
outside the admitted closure SHALL be rejected.

Each artifact and checkpoint map SHALL carry the checked-package ABI,
accounting identity and selected entry, together with the selected target and
opaque generator/toolchain identity. With the same admitted package,
selection, qualified capability declaration, target, identities and
preparation settings, repeated generation SHALL produce byte-identical
artifacts and checkpoint maps. Adding this AOT path SHALL NOT change bytes
emitted by existing Codegen generation paths.

Before an artifact is released to an executor, Codegen's artifact-admission
check SHALL compare the artifact ABI with the admitted package ABI and
compare the request, package, artifact and checkpoint accounting identities.
An ABI mismatch SHALL be a typed preparation refusal before any entry starts
execution. Missing or malformed policy identity, an unsupported identity and
a recognized cross-carrier identity mismatch SHALL remain distinct typed
refusals, as FSL FR-306 specifies.

### Logical-stop checkpoint contract

For each supported expression occurrence that can incur an accounting
charge, the checkpoint map SHALL retain the selected accounting policy, its
logical charge point, the exact source occurrence and its position in the
selected policy's schedule. A backend consuming that map can therefore stop
before a denied charge at the same occurrence and preserve the paid prefix
required by FSL FR-306. Codegen does not own the accounting schedules or the
runtime meter; end-to-end interpreter/AOT stop parity is qualified by the
owning AOT executor against FSL FR-306 and STD-794.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-060-AC-1 | For each selected entry and accounting identity, the declaration reports only qualified `(source form, resolved type, operation)` tuples, and the generator checks the entry and its transitive calls before emission. An unsupported construct returns its exact tuple and package-qualified occurrence with no artifact/checkpoint for that entry; a supported sibling remains independently available. | Test |
| FR-060-AC-2 | Given the same admitted package closure, selected entries, qualified declarations, policy, target, opaque generator/toolchain identities and preparation settings, repeated generation yields byte-identical artifacts and checkpoint maps; reversing caller-supplied selection order does not change each entry's bytes or identity. | Test |
| FR-060-AC-3 | Every checkpoint names the exact admitted package identity and `(node_id, role, ordinal)` source occurrence. Reaching one transitive callee from two callers preserves one callee occurrence identity, distinct source occurrences of one node remain distinct, and unrelated-entry or outside-closure occurrences are rejected before publication. | Test |
| FR-060-AC-4 | An artifact with a changed ABI is refused by artifact admission before the executor is invoked; the unchanged matching-ABI artifact passes. Missing/malformed policy identity, unsupported policy identity and a recognized request/package/artifact/checkpoint identity mismatch each produce their distinct typed refusal before execution. | Test |
| FR-060-AC-5 | Under each admitted accounting policy, the checkpoint map records the exact logical charge point, source occurrence and schedule position for a denied boundary charge. Existing non-AOT artifact bytes are unchanged by the AOT implementation. | Test |

## Dependencies

- FSL [FR-306](ix://agent-ix/filament-specification/FR-306)
  defines policy admission, unsupported disposition, backend equivalence and
  logical-stop semantics.
- FSL [FR-322](ix://agent-ix/filament-specification/FR-322)
  defines checked-package ABI and source-map occurrence identity.
- Codegen [FR-039](./FR-039-contract-package-consumption.md) supplies the one
  admitted package used for production meaning and source correspondence.
- QSL-1956 owns the AOT executor seam, toolchain/probe behavior and host
  preparation limits; IR-1733 does not specify or implement those mechanisms.
