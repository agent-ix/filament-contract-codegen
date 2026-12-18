---
id: FR-060
title: "Generate accounting-bound AOT artifacts from admitted entries"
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
  - target: ix://agent-ix/filament-spec-language/FR-294
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-1059
    type: depends_on
---
# FR-060: Generate accounting-bound AOT artifacts from admitted entries

## Description

When Codegen prepares an ahead-of-time artifact for a selected entry from one
admitted checked package, it SHALL qualify support for that entry under the
logical accounting contract before emission, bind generated checkpoints to the
package's exact checked source occurrences, and return only deterministic
artifacts whose ABI and accounting identity bindings match the admitted inputs.

This is Codegen's generation and artifact-admission contract for FSL
[FR-306](ix://agent-ix/filament-specification/FR-306).
The AOT backend seam, compiler and toolchain selection, host compilation and
preparation limits, and child-process execution remain owned by their
respective providers; Codegen receives their already selected opaque identity
where artifact identity needs it. This requirement does not widen the closed
`BackendKind` used by the routed Kani/Verus generator arms.

## Inputs

- One FR-039 admitted FR-330 `ContractPackage`, its selected lowered entries,
  and the authenticated source-occurrence provenance that joins those entries
  to the originating admitted FR-322 package and every selected dependency.
  The provenance names each FR-322 occurrence's original `source_map` array
  position and its FR-330 source-key correspondence; it carries source
  identity, not an alternate semantic graph.
- The current admitted package format and the capability declaration for
  each selected entry. The carried accounting identity is
  `filament.value.accounting/v2`, as FSpec FR-306 requires.
- The expected package ABI supplied by the same-run AOT owner seam. This is
  authoritative; Codegen does not derive ABI from the artifact, the source map
  or a body digest.
- The preparation meter and cancellation capability supplied by the owning AOT
  seam, as required by FSL FR-294 and FR-1059, plus the already selected AOT
  target and opaque generator/toolchain identities. Codegen does not create
  its own preparation budget or resolve/probe a toolchain.

## Outputs

- Per-entry capability declarations and typed supported/unsupported
  dispositions.
- For each supported entry, a deterministic artifact and checkpoint map bound
  to the exact checked package, ABI, accounting identity, entry, target and
  source occurrences.
- A typed artifact-admission result that a caller can check before any
  execution begins, or the owner seam's whole-prepare `Limit`, `Cancelled` or
  fault result with no partial artifact set.

## Behavior

### Entry admission and capability declaration

Before emission, the generator SHALL join the admitted FR-330 source
identity and each selected entry's capability declaration. The declaration
SHALL name the exact FR-330 package source identity, selected entry and
accounting identity `filament.value.accounting/v2`. The identity names the
one logical accounting schedule used by all entries. Codegen SHALL refuse
an artifact carrier with an invalid format or accounting identity through
the carrier's typed format refusal.

For each selected entry, the AOT generator SHALL report support only for
qualified tuples of source form, resolved semantic type and operation, with an
explicit `not-applicable` value for an axis that does not apply. A declaration
is specific to that entry; a form-only
declaration does not cover all types or operations of that form. The
declaration must bind the exact package and entry before it can authorize
emission.

The generator SHALL check the FR-330 lowered entry and every transitive call
in its admitted package closure against those tuples. It SHALL use only
entries admitted as `lowered` by FR-039. It SHALL NOT inspect the originating
FR-322 graph to turn a typed FR-330 lowering refusal into support. For each
FR-330 semantic source key, an authenticated provenance row SHALL identify
its source FR-322 package and occurrence key, and the original position of
that occurrence in that package's `source_map` array. The generator SHALL
preserve the ordered FR-330 source-key groups and use this joined original
FR-322 position to order call occurrences across the package and dependency
closure; it SHALL NOT flatten per-node groups or sort reconstructed keys to
choose an unsupported construct. Dependency-package order is the validated
FR-322 closure order (depth first through each package's lock entries), and
each package's occurrences use their original `source_map` array positions.
Missing, ambiguous or mismatched provenance or a missing lowered entry is a
typed refusal before emission.

If an entry reaches an unsupported construct, Codegen SHALL return a typed
unsupported disposition naming its form, resolved type, operation and exact
package-qualified source occurrence. It SHALL emit no artifact or checkpoint
for that entry. Admission is per entry, so a supported sibling may still
produce an artifact. No other backend is selected as a substitute.

### Occurrence and artifact identity

Each emitted checkpoint SHALL identify the exact source occurrence by its
admitted package identity and FR-322 occurrence key, including `node_id`,
`role` and `ordinal`, joined through the authenticated FR-330 source-key
provenance. A transitive callee's occurrence retains its own identity when
reached from multiple callers, and distinct occurrences of one node remain
distinct. An occurrence from an unrelated entry or a package outside the
admitted closure SHALL be rejected.

Each artifact SHALL carry the FR-330 package source identity (source name and
complete lock), selected entry and its source-key binding, the exact
capability declaration used for that entry, authoritative owner-supplied
expected package ABI, admitted accounting identity, target and opaque
generator/toolchain identity. Its checkpoint map SHALL carry the same
package, entry, declaration, ABI, accounting identity and producer bindings and the
complete set of checkpoint rows emitted for that entry.

At release to an executor, Codegen SHALL compare the
artifact and checkpoint map with the exact expected FR-330 package source
identity and dependency lock/closure, the requested entry, the selected ABI,
capability declaration, accounting identity, target, generator and toolchain
identities, and the emitted checkpoint set. An artifact or map from another package,
dependency closure, entry or producer input SHALL be refused. An ABI mismatch
is a typed preparation refusal before execution. Invalid format or accounting
identity is a typed format refusal before execution.

### Logical-stop checkpoint contract

For each supported expression occurrence that can incur an accounting
charge, the checkpoint map SHALL retain the accounting identity, the
static logical charge-point family and checked source location, and the
authenticated source occurrence. It SHALL NOT claim the runtime event
ordinal, reached-event order, paid prefix or snapshot: those depend on
execution, including loop counts, repeated callee calls and short-circuiting,
and are reported by the executor under FR-1059 and FR-306. Codegen consumes
the owner-provided preparation meter before translating each checked node
and polls the owner's cancellation capability at the meter's charge points.
The meter owns work and byte counters and returns its typed limit/cancellation
outcome. Codegen creates no local preparation budget and publishes no partial
artifact set when preparation stops.

The static checkpoint mapping is the input to the owning executor's
end-to-end interpreter/AOT boundary-stop comparison under FSL FR-306 and
STD-794; it is not itself evidence of a runtime ordinal or paid snapshot.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-060-AC-1 | Before emission, the capability declaration binds the exact admitted FR-330 package and entry and carries the single accounting identity. For an unsupported construct, Codegen reports the exact qualified tuple and joined source occurrence with no output for that entry, while supported siblings remain independently available. | Test |
| FR-060-AC-2 | For each lowered entry, the authenticated FR-330 source-key provenance joins to the originating FR-322 package and original `source_map` position across the selected dependency closure; missing, ambiguous, mismatched or outside-closure joins refuse before emission. The unsupported winner follows breadth-first callee discovery, then original FR-322 source-map order, independent of FR-330 per-node group order and generator traversal order. | Test |
| FR-060-AC-3 | An artifact and its checkpoint map bind the exact FR-330 source identity and complete dependency closure, lowered entry, exact capability declaration, owner-supplied expected ABI, accounting identity, target and producer identities. Before release Codegen rejects an artifact, declaration or checkpoint map crossed from another package, dependency closure, entry or producer input; an ABI mismatch or invalid format refuses before execution. | Test |
| FR-060-AC-4 | With identical admitted inputs, per-entry artifact bytes and checkpoint-map bytes are identical regardless of selected-entry order. A transitive callee's exact occurrence is retained across callers and distinct occurrences of one node remain distinct. | Test |
| FR-060-AC-5 | The checkpoint map records only static logical charge-point family and checked source location/occurrence; it makes no claim about runtime event ordinal, reached order or paid snapshot. For each supported node, the generator charges the owner-supplied preparation meter before translation and observes owner cancellation; an injected one-under limit or cancellation returns the owner's typed whole-prepare result with no partial artifact. The static checkpoint sites for EB-14 are compared with their FSL fixture locations. | Test |

## Dependencies

- FSL [FR-306](ix://agent-ix/filament-specification/FR-306)
  defines format admission, unsupported disposition, backend equivalence and
  logical-stop semantics.
- FSL [FR-322](ix://agent-ix/filament-specification/FR-322)
  defines checked-package source-map occurrences; it does not define the
  package ABI. The authoritative expected ABI must be a typed value supplied
  from the same admitted package by the owning same-run AOT seam (FSL
  FR-1059). Codegen must not infer an ABI from FR-322 package bytes or
  generated artifacts.
- Codegen [FR-039](./FR-039-contract-package-consumption.md) supplies the one
  admitted FR-330 package used for production meaning. The AOT seam must
  supply its authenticated source-key join to the original FR-322 package and
  every dependency's source-map positions; the FR-322 graph is used for
  provenance only and cannot override FR-039 lowering results.
- FSL [FR-294](ix://agent-ix/filament-spec-language/FR-294) and
  [FR-1059](ix://agent-ix/filament-spec-language/FR-1059) own the same-run
  injected-generator contract and charge/cancellation behavior. QSL-1956 owns
  the AOT provider seam, selected `PrepareLimits`, host policy and
  toolchain/probe behavior. Codegen consumes the owner-supplied meter and
  cancellation capability without selecting limits, creating defaults or
  defining new counters or outcomes.
