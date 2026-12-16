---
id: FR-026
title: "Reach linked backends through one adapter trait and the closed backend enum"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/ADR-002
    type: references
  - target: ix://agent-ix/filament-spec-language/ADR-013
    type: references
---
# FR-026: Reach linked backends through one adapter trait and the closed backend enum

## Description

The code generator shall hold everything specific to one linked proof backend in that backend's adapter,
one implementation of a single adapter trait, and shall reach an adapter only through an exhaustive
match on the closed `BackendKind` enum
([ADR-002](../../decisions/ADR-002-backend-adapter-boundary.md) Q0, Q1 and Q4). ADR-002 Q4 states how a
second linked backend registers. `Process(BackendId)` has no CG adapter; the
driver's plugin host owns its process adapter (FSL ADR-029 PV-4).

## Inputs

- The closed `BackendKind` enum ([FR-019](./FR-019-capability-settlement.md)).
- One adapter per linked `BackendKind` variant. Kani and the planned
  [Verus slice](FR-059-linked-verus-operation-contract.md) use this seam.

## Outputs

- An adapter trait whose associated items are the four parts of an adapter: the generation arm,
  execution, the transcript parser and the witness renderer.
- One implementation of that trait per linked `BackendKind` variant.

## Behavior

- The generator shall define one adapter trait whose associated items are the generation arm
  ([FR-022](./FR-022-routed-generation.md)), execution
  ([FR-017](../../kani/functional/FR-017-kani-execution-evidence.md)), the transcript parser and
  the witness renderer ([FR-024](../../replay/functional/FR-024-counterexample-envelope-intake.md)).
- The generator shall implement that trait once for each linked `BackendKind` variant.
- The generator shall not implement a CG adapter for `Process(BackendId)`; its
  generation arm returns empty `KindOutput::Process` as FR-022 states.
- The generator shall reach a linked adapter from settlement, routed generation,
  execution and terminal dispatch through exhaustive matches on `BackendKind`.
- Kani terminal dispatch uses the Kani-specific
  [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md) map.
  The Verus terminal arm sends its typed `VerusExecutionEvidence` or typed
  execution refusal through Driver to the owning FSL FR-331 settlement.
  Codegen's Verus arm produces no `TerminalValue`, Kani outcome or proof
  basis. FSL applies the result and certification rules to the associated
  Verus evidence.
- The generator shall register no adapter at run time.
- The generator shall define every backend-specific item, namely the printed-output wording, the playback typing and the witness rendering, inside that backend's
  adapter module.
- Each adapter shall own its own execution evidence type.
- When a linked run produces no usable counterexample, the witness path SHALL
  return the absence documented by that adapter. The first Verus delivery
  carries failed-obligation evidence without a witness and follows FR-059's
  inconclusive rule.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-026-AC-1 | PLANNED (IR-1316; IR-629). The Kani adapter implements the adapter trait, and a function generic over that trait reaches the Kani adapter's generation arm, execution, transcript parser and witness renderer through it. | Test (TC-037) |
| FR-026-AC-4 | PLANNED (IR-1316; IR-629). The execution evidence type is an associated type of the adapter trait, and the Kani adapter's is `KaniExecutionEvidence`. | Test (TC-037) |
| FR-026-AC-5 | PLANNED (IR-629). `Process(id)` has no CG adapter trait implementation or CG execution path; an inspection of all adapter implementations and execution dispatch arms finds no process arm. | Analysis |
| FR-026-AC-6 | The production Verus path reaches generation, execution and terminal evidence dispatch through the closed kind. Its typed successful and failed-obligation evidence reaches the Driver and FSL, which settles the terminal result. The Kani FR-029 map is reached only for Kani. | Test |

## Dependencies

- **Upstream**: [FR-019](./FR-019-capability-settlement.md), whose closed `BackendKind` is the
  registry; [FR-022](./FR-022-routed-generation.md); FSL ADR-013 T-7, under which FSL converts the
  FR-331 provider envelope.
- **Downstream**: [TC-037](../matrix/TC-037-backend-adapter-contract.md),
  [FR-029](../../kani/functional/FR-029-run-outcome-terminal-record.md).

## Scoped evidence status (IR-1316)

FR-026-AC-1/4/5 remain Planned (IR-1316; IR-629). No production adapter trait or associated
execution-evidence contract exists, so direct Kani generation/parser/witness APIs do not prove a
function generic over the required trait reaches all four parts. The Process generation arm is
empty, but that limited absence fact does not establish the specified adapter architecture or an
inspection of implemented adapter/dispatch boundaries. No CG backend-execution credit is inferred.
