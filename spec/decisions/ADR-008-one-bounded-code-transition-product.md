---
id: ADR-008
title: "Use one bounded code transition product for refutation"
type: ADR
relationships:
  - target: ix://agent-ix/filament-specification/ADR-005
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-839
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-841
    type: depends_on
  - target: ix://agent-ix/filament-specification/FR-488
    type: relates_to
  - target: ix://agent-ix/filament-spec-language/ADR-018
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/ADR-019
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/ADR-022
    type: depends_on
  - target: ix://agent-ix/filament-spec-language/FR-252
    type: relates_to
  - target: ix://agent-ix/filament-contract-codegen/FR-019
    type: relates_to
  - target: ix://agent-ix/filament-contract-codegen/FR-022
    type: relates_to
---

# ADR-008: Use one bounded code transition product for refutation

## Status

Decision for IR-1461 under FSpec ADR-005 §§6–8 and 11. FSL ADR-018,
ADR-019 and ADR-022 specify the corresponding EN-8 route. Implementation
and source-bound qualification remain planned under IR-1462.

## Context

Temporal, fairness and state-graph code claims need a shared transition
and evidence contract. Their bounded search needs an observed executable
transition on each lane and an independent check of the result. Exact
one-step operation contracts have a different coverage criterion.

## Decision

### Product and monitor

Use one FR-839 product. FSL selects and admits the checked obligation.
Codegen consumes its prepared members, shared shapes and exact operation
bindings, then emits the Kani harness through the existing FR-022 renderer.
The caller supplies a positive finite bound `k`. A missing required bound
settles `requires-bound` during negotiation. Keep the original subject,
scope and emitted-source identity through the existing proof runner and
native confirmation. One proof budget covers preparation, every lane and
transition, replay and teardown. The ceilings are 300 seconds and
16,000,000,000 bytes, reduced by a tighter caller or parent allowance.

Start from every authorized initial state and check every prefix, including
the initial point. Independently choose the eligible operation, receiver,
arguments, schedule and outcome in each lane. Check demanded guards for
definedness before an ineligible choice is pruned. Execute the resolved
production body once per lane and advance state, abstraction image, history,
environment, event cursor and monitor from its actual observations. Retain
distinct edge identities. Check terminal status against every eligible
alternative at each asserted closure, including at the bound. Preserve a
decisive prefix violation before pruning an unextendible suffix. An
unexpanded alternative or open frontier supplies no closure evidence.

Keep the ADR-018 property class (TP-1 reachable invariant, TP-2 bounded
MLTL, TP-3 LTL safety or TP-4 liveness) independently of the FR-839
observation profile (event-position false-extension, fixed-sample,
timestamped-event or infinite-trace). Refuse a disallowed pairing at
admission. Use the checked `fsl-eval::automaton` monitor, with the layer-5
`TemporalTrace` evaluator as semantic authority. `tl-mltl` serves
cross-evaluation. Apply the selected profile's clock, interval, activation
and closing rules including relevant terminal observations. Reaching
`k` leaves an open prefix open. Keep pending, undefined, unavailable and
false observations distinct. FR-252 and FR-022 own finite timing agreement
and its stated extent.

### Decisive witnesses

For a lasso, choose a loop start before the final position and exhibit
the actual closing edge. Require equality of continuation-relevant state,
including environment and monitor, or a proved time-shift quotient.
Require a repeatable schedule and the applicable accepting sets of the
negated property. In FR-362 fairness, enabledness includes both the
effective precondition and existence of a permitted successor. Taken means
the actual retained edge matches the transition identity. `whole` joins
receivers and arguments and `each` checks every such identity separately.
Weak fairness requires a taken or a disabled position on the loop for
each owed identity. Strong fairness requires a taken position or no
enabled position. Validate loop observations before applying a fairness
premise. A closed violating loop can refute a fairness goal.

For SG-1 through SG-3, retain directed edges and their identities, reachable
vertices, the initial census, successor coverage and the open frontier.
A target-free trap must be reachable from an owed vertex and have checked,
complete successor closure. Distinct first-hit paths to a target can
refute uniqueness, including two paths arising from a productive cycle.
A decisive undefined evaluation carries its actual locus. Confirm each
candidate through the existing FR-839-AC-4 and FR-841 route. Independent
native recheck uses actual production calls from the same retained source
snapshot under the original item, representation, scope and emitted artifact
identity. Recheck the closure or both paths where needed. Model-system
witnesses and solver reports can guide the search. The code result requires
reproduction from the original implementation observations.
A positive possibility witness, a single path or missing exploration
alone leaves the graph search `BoundReached`.

### Results and transfer

A completed bounded search settles `Falsified` only for a replayed
decisive violation. Absence of one through `k`, including an open
monitor, loop or frontier, settles `BoundReached`. Keep typed admission
refusals, unavailable tools, resource and cancellation stops and
inconclusive replay disagreements in their existing result paths.
A completed search supplies no `Proved` result. An exact finite one-step
operation contract, including HP-1, retains FR-838-AC-11 proof settlement
after nonvacuous exhaustive coverage even inside a `k = 1` wrapper.

Model theorems have independent evidence. The Verus relational proof
owner for VER-6 uses the corresponding separately selected relational
obligation under FSpec ADR-005 §6. A local Verus invariant or scheduler
lemma settles only its own obligation. The existing FSL planner owns
FR-488 transfer. It requires a proved model theorem and premise receipts
for the exact bound implementation, mapping and extent, including
initialization, step simulation, frame, environment and the applicable
no-divergence, progress and fairness premises. A missing, failed or
mismatched premise prevents transfer. Refuting a premise establishes its
own violation and leaves the implementation guarantee unsettled.

## Consequences

The checked product supplies goals to the existing harness and evidence
path. Codegen has one bounded product across these rule families, while
FSL supplies their checked semantics and confirms witnesses. Separate
property classes and observation profiles preserve the scope carried to
native confirmation. FR-019 and TC-030 record the planned admission and
mutation controls. IR-1462 supplies actual harness and replay evidence.
