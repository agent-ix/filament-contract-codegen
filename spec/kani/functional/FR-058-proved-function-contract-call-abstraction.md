---
id: FR-058
title: "Replace a function call only with its proved Kani contract"
type: FR
relationships:
  - target: ix://agent-ix/filament-contract-codegen/StR-001
    type: satisfies
  - target: ix://agent-ix/filament-contract-codegen/FR-015
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-017
    type: depends_on
  - target: ix://agent-ix/filament-contract-codegen/FR-028
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-196
    type: references
---
# FR-058: Replace a function call only with its proved Kani contract

## Description

CG may replace a generated call with a Kani verified function-contract stub
only when the exact checked function contract is proved in the same complete
Kani run set as every caller proof that relies on it. A successful caller
report by itself is insufficient. Calls that cannot meet this condition stay
inlined or receive the existing typed unsupported/refusal result; no separate
or prior proof result can enable a stub.

This requirement implements the Codegen side of FSpec
[FR-196](ix://agent-ix/filament-specification/FR-196).
It does not add another assumption manifest: every assumption introduced by a
stub is recorded through the typed manifest owned by the existing producer
(IR-1701 / PR #1090). Until that producer is integrated, a contract-based call
is ineligible and this requirement receives no substitution credit.

## Dependencies

- FSpec FR-196 defines the standard contract proof and assumption semantics.
- FR-017 and FR-028 supply bounded Kani execution and resource behavior.
- IR-1701 supplies the existing typed assumption manifest producer and schema.

## Inputs

- The admitted checked package and exact source owner/bytes and dependency
  lock used to generate the caller and selected callee.
- The checked callee declaration, function-contract occurrence, caller call
  site and caller identity, with ordered parameter/result types and domains.
- The generated `proof_for_contract` obligation and dependent caller harness,
  their producer-issued identities, and the resolved Rust target path and
  target instance.
- One complete Kani run-set request containing the selected caller and every
  contract proof required by that caller, with the normal bounded execution
  ceilings and cancellation behavior of FR-017 and FR-028.
- The existing typed assumption manifest producer and schema for the checked
  `requires`, `ensures`, and permitted `modifies` effects.

## Outputs

- For each eligible contract-based caller, a run-set aggregate that records
  the exact invocation identity and the typed result for every expected
  contract proof and caller harness. It preserves the checked declaration,
  contract occurrence, exact call site and caller, package/source/lock, ordered
  types, generated harness identities and Rust target binding. It also records
  that the non-vacuous contract-proof premises and input domain cover every
  receiver and argument value that can reach that call site.
- The aggregate grants caller `Verified` only if exactly one successful
  report entry exists for the caller and for each required contract proof,
  all entries came from that same invocation and target, and the typed
  assumption manifest matches the checked clauses and effects.
- If a required report is missing, duplicated, filtered, ambiguous, failed,
  or bound to another invocation, checked identity or target, the aggregate
  grants no caller `Verified` result. It returns the existing typed
  non-success/refusal for the failing stage and does not use another report
  as a substitute.
- Calls without an eligible complete run set retain the current inline path
  or its existing typed unsupported/refusal result. No stub is emitted as an
  eligible proof path before the typed assumption manifest integration is
  available.

## Behavior

- CG SHALL preserve inlining as the default. For a candidate abstracted call,
  it SHALL include the exact caller and its own `proof_for_contract`
  obligation in one complete run-set invocation. Emitting or running that
  candidate does not grant proof credit before all entries in the invocation
  are available and joined.
- The run-set executor SHALL invoke one complete Kani run without `--harness`
  filtering for an eligible contract-based caller. A caller-only or otherwise
  filtered invocation cannot establish the prerequisite proof and SHALL NOT
  produce caller `Verified`.
- CG SHALL reject `--trusted` and `--all-trusted` for this proof path. It SHALL
  not accept a proof from a previous invocation, cache, separately run
  contract harness, externally supplied result, or name-only match.
- When CG classifies results, it SHALL join the report entries to producer
  identities for the exact checked package and source owner/bytes, dependency
  lock, callee declaration and contract occurrence, caller and call site,
  ordered parameter/result types and domains, generated proof and caller
  harnesses, run-set invocation and resolved Rust target path/instance. A
  mismatch or a non-unique join SHALL fail closed. For the exact call site,
  the proof obligation's non-vacuous premises and input domain SHALL
  cover every receiver and argument value reachable under the caller's checked
  domains and premises after its `requires` assertion passes. A narrower or
  vacuous proof scope SHALL not authorize the caller.
- The run-set classifier SHALL require one attributable report entry for
  every expected caller and contract proof. Kani process success or a caller
  `Success` entry does not prove a contract prerequisite; if a contract proof
  fails while its caller report succeeds, the caller is not `Verified`.
- Each abstracted call SHALL retain the call-site `requires` checks as
  assertions. The postcondition predicates and the type-validity constraints
  of permitted havoc are assumptions; the `modifies` write set identifies
  the state affected by that havoc. CG SHALL emit each such assumption into
  the existing typed assumption manifest against its checked clause, type,
  target and write-set identities. It SHALL NOT classify a `requires`
  assertion as an assumption or add a parallel manifest.
- Until the typed assumption manifest producer is available, CG SHALL keep
  all calls inline or return the existing typed unsupported/refusal result;
  it SHALL not mark a stub-based caller proof eligible.
- A missing, duplicate, wrong-kind or mismatched assumption entry SHALL
  prevent caller `Verified`.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-058-AC-1 | A candidate caller and its exact `proof_for_contract` obligation run in one complete Kani invocation. After all report entries are available, the aggregate reports caller `Verified` only when each expected caller and contract entry appears once and succeeds, and binds the result to the exact package/source lock, declaration, contract occurrence, caller/call-site, ordered signature, generated identities, Rust target, and a non-vacuous proof domain covering every checked caller-reachable argument and receiver state. A successful caller report alone, a prior or external proof, a trusted proof, or a name-only match never establishes caller `Verified`. | Test |
| FR-058-AC-2 | For a healthy contract/caller pair whose contract-proof domain covers the caller's reachable arguments and premises, the aggregate reports caller `Verified` only after each exact entry succeeds in that same invocation. A body-only mutant that violates the unchanged postcondition yields a failed contract proof and no caller `Verified`, even if Kani reports the caller `Success`. | Test |
| FR-058-AC-3 | A caller-only filtered invocation, successful stale result from another invocation, missing/duplicated/ambiguous report entry, target or checked-identity mismatch, narrower or vacuous proof scope, failed proof, or trusted mode never yields caller `Verified`; the call remains inline or produces its existing typed non-success/refusal. | Test |
| FR-058-AC-4 | At each abstracted call, checked `requires` predicates remain call-site assertions. A reachable in-domain argument that violates `requires` fails that assertion and is not removed by an assumption. `ensures` predicates and permitted havoc type-validity constraints are assumptions, recorded in the existing typed assumption manifest with checked clause, type, target and write-set identities; omission, wrong-kind, wrong-clause or wrong-target mutations prevent caller `Verified`. No parallel manifest is emitted. | Test |
| FR-058-AC-5 | Until the typed assumption manifest producer is integrated, generated callers remain inline or receive the existing typed unsupported/refusal result; no contract stub is eligible for proof credit. | Test |
| FR-058-AC-6 | For one representative supported multi-call or recursive fixture, record paired runs with and without contract abstraction using the same source, checked identities, toolchain, Kani class, target and resource limits. Record commands, caller and contract outcomes, wall time and peak memory for each run; do not claim an improvement if either run lacks a comparable measurement. | Inspection |

## Status

PLANNED (IR-1686). FSpec FR-196 and the Kani 0.68 run-set controls define the
standard boundary. The Codegen run-set aggregator, typed assumption manifest
integration and paired representative measurements have not yet been
implemented or qualified.
