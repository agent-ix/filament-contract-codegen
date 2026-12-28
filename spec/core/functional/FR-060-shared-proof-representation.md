---
id: FR-060
title: "Share checked value representation across proof emission and replay"
type: FR
org: agent-ix
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-025
    type: references
  - target: ix://agent-ix/filament-contract-codegen/FR-039
    type: references
  - target: ix://agent-ix/filament-specification/ADR-005
    type: references
---
# FR-060: Share checked value representation across proof emission and replay

## Description

When a routed proof member requires value transport, Codegen SHALL prepare one
physical representation from the FSL checked program and share its ordered site
manifest with the selected emitter and witness replay. FSL supplies the checked
shape, declaration, domain, observations and structural codec. Exact supplies
the constructors and value laws. Codegen owns physical layout, its validity,
and its correspondence to the concrete Rust ABI. FSpec ADR-005 §§2–3, 5, 8.3
and 10–11 govern representation and qualification.

## Inputs

- The original admitted package, claim occurrence and prepared job, including
  the source and declaration projections, checked observation sites, selected
  domains and any explicit proof scope.
- The checked Rust binding for a code claim, the selected backend, and the
  original proof limits, deadline and cancellation token.
- For witness replay, the original proof identity and retained typed transcript.

## Outputs

- Backend `Material` tied to the sealed FSL `Program` and prepared member, with
  ordered sites, domain bindings and physical validity for emission and replay.
- Reconstructed values and observations at the original checked sites, or a
  typed diagnostic with the original and innermost loci and the first stop.

## Behavior

### Checked plan and value transport

Codegen SHALL project the routed package and claim through the owner-issued
`MemberSource`, `Declarations` and checked observation adapter. Its physical
planner SHALL derive sites and domains from the resulting sealed `Program`
and checked Rust ABI. It SHALL verify that every ordered slot has its declared
domain, activity and validity coverage before constructing `Material`. The
emitter and replay SHALL consume this plan and manifest. The emitter SHALL
consume typed operations and recorded domains directly.

The shared schema walk SHALL determine the order of fields, positions, arms
and element or key edges. A metered active-occurrence traversal SHALL follow
that order, visit each live occurrence and descend into only the selected
arm. It SHALL preserve the originating site, declaration, dynamic type,
presence, active payload, original population and logical reference key.
The representation SHALL cover every ADR-005 §3 shape S01–26, including
the selected quantity carrier, both IEEE widths as bits, Text and raw String,
payload-bearing variants and arbitrary nesting. Reference traversal SHALL
terminate at logical keys and check snapshot liveness on a resolving read.

Codegen SHALL preserve the codec's separate contracts for observation equality,
expression equality, key identity and traversal order. Observations SHALL retain
declared width, IEEE payload bits, written Decimal scale and recorded loss,
exact units, presence, nominal identity and ABI-observable order. Structural
comparisons SHALL use the checked expression law. Key comparison SHALL use
the Exact comparator under FR-144. Set membership, bag multiplicity, map keys
and ordered occurrences SHALL follow the checked formation and comparison
laws. Text and JSON SHALL use the pinned Unicode and JCS owners, respectively.
When a Rust container exposes order, Codegen SHALL cover every legal order or
establish observational equivalence for the order it uses.

### Physical validity and stops

The finite Kani layout SHALL derive capacities from the checked domain and ABI
or a proved bound in the request. It SHALL cover every admitted preimage,
assign spare bits and inactive slots a unique zero encoding, and check the
zeros while treating the payload as inactive. The planner SHALL determine
by-value recursive inhabitation and storage before allocation, using forward
shape IDs and checked size arithmetic. An uninhabited required cycle SHALL
produce an empty domain with an unsatisfied cover. Active traversal SHALL use
funded iterative storage and validate recursive arity and containment.
Verus and Lean SHALL preserve their checked inductive domains independently
of Kani's finite capacity and depth.

Planning, construction and replay SHALL enforce the original budget,
cancellation and deadline. Proof-wide execution, including replay, SHALL
respect the 300 s and 16,000,000,000-byte ceilings. On the first denial or
stop, the operation SHALL propagate the cause at the original locus and
publish no partial material or replay evidence. Malformed data, resource
denials and backend exclusions SHALL carry distinct typed diagnostics.
Shape-level backend refusal SHALL follow ADR-005 §8.3. Operation qualification,
including X3 IEEE arithmetic and the installed full-width Decimal row, follows
its own evidence requirements.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|-----------|--------------|
| FR-060-AC-1 | On a routed checked member, inspect the plan and emitted material for the original package, member, domains and checked loci. A foreign package or declaration, or an omitted, duplicated or reordered slot or validity check, yields a typed refusal before material is built. | Test |
| FR-060-AC-2 | For each S01–26 on small boundary domains, transport the admitted value through encode, symbolic draw, concrete Rust construction and view, then decode to an observationally equal value. Encode the decode of every valid draw in the same domains and compare with its canonical draw. Check that construction and view preserve their declared correspondence. Include payload-bearing arms and multiple recursive combinations with live repetitions. | Test |
| FR-060-AC-3 | Compare observation, expression, key and visit results independently against the owning laws. Exercise equal Decimal magnitudes with different retained scale, IEEE signed zeros and NaN payloads, nominal descendants, missing and null fields, and recycled reference slots. Compare set membership, bag multiplicity, map key collisions, and position-sensitive sequence and ordered-set changes. Exercise pinned Text normalization and canonical JSON key order. Refuse duplicate supplied set members and map keys. | Test |
| FR-060-AC-4 | Check an inactive union arm and an unused collection tail with all padding zero. Change one inactive word and require rejection without visiting that payload. Reject a wrong primitive width, invalid scale, invalid tag or presence, wrong declaration or reference identity, and malformed recursive arity or arena extent. Exercise the exact finite depth or capacity and the first excess, plus an uninhabited required cycle. Verify that Verus and Lean material for a checked inductive domain retains that domain when the Kani material needs a finite bound. | Test |
| FR-060-AC-5 | Test exhaustion on the first unaffordable unit, sizing overflow and cancellation before allocation, and cancellation or deadline during traversal. Check the original typed stop and locus, no partial material or replay result, and distinct outcomes for malformed input and a documented §8.3 exclusion. | Test |
| FR-060-AC-6 | Route real native Source and Package requests through the production preparation, emission and replay paths. Compare their recorded site identities, physical types, draw order and replay order with the shared manifest. Across the admitted shapes, run healthy and discriminating mutant controls through the applicable installed proof route, with result and witness observations bound to the production site. Record an applicable §8.3 exclusion with its specific backend, case and diagnostic. | Test |
| FR-060-AC-7 | Run the IR-1526 full-width Decimal multiplication and equality fixture through production checked clause lowering. Record that the original checked `let` is represented by the shared plan and reaches installed Kani. Record the run's actual outcome separately from qualification. | Test |
| FR-060-AC-8 | Replay a Boolean invariant counterexample through the production typed snapshot, binding and transcript path. Confirm the failed invariant on the original checked site. Change the Boolean witness and require rejection of the claimed failure. | Test |
| FR-060-AC-9 | For each S01–26, record the tested domain and layout, first refusal boundary and cause, tool and dependency revisions, effective unwind when applicable, cold and warm wall time, phase times and peak enforced bytes. Include compile through replay and cleanup in the proof envelope. Record any miss with its exact tuple and cause. | Analysis |

## Dependencies

- [FR-022](../../routed/functional/FR-022-routed-generation.md) supplies the
  production routed member. [FR-039](FR-039-contract-package-consumption.md)
  supplies the admitted package provenance.
- [FR-025](../../kani/functional/FR-025-generated-subject-abi.md) owns the
  Kani binding and physical slot ABI.
- [FSpec ADR-005](ix://agent-ix/filament-specification/ADR-005) defines the
  checked representation and backend realization contract.
