---
id: TC-074
title: "Verify proved-function-contract call abstraction"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-060
    type: verifies
---
# TC-074: Verify proved-function-contract call abstraction

## Description

This case verifies [FR-060](../functional/FR-060-proved-function-contract-call-abstraction.md)
using the installed Kani 0.68 toolchain through the bounded runner. It records
the exact run-set report, generated identities, checked target and typed
assumption manifest. A Kani process result or a successful caller entry alone
does not settle the contract proof obligation.

Exercise the production Codegen Kani execution subsystem in
`crates/kani-run/src/kani/run/execute.rs`, including its pinned-version probe,
bounded launcher, capture, report parser and classification. The contract
run-set path is a mode in that subsystem, not a hand-run Kani command, launcher
stand-in or loop over selected-harness requests.

## Test Procedure

1. **Healthy complete run set (AC-1, AC-2).** Build two checked callees with
   contract proofs and one caller using `stub_verified` for both targets. The
   caller invokes the first target twice and the second once. Use a caller
   domain whose values and receiver states are covered by both non-vacuous
   contract-proof domains. Run the complete generated crate with no
   `--harness`, `--exact` or other filter. Assert the sealed inventory contains
   both exact generated contracts, both contract proofs, the caller harness
   and all three call-site occurrences. Require exactly one successful report
   for each expected proof and caller, all bound to the same invocation,
   package/source lock, declaration, contract occurrence, generated contract
   bytes, caller/call-site identities, ordered signatures and Rust target.
   Only after every entry and occurrence joins may the aggregate report caller
   `Verified`.
2. **Narrower proof scope (AC-1, AC-3).** Narrow only one contract-proof
   domain so it omits a value or receiver state reachable at its associated
   call site. Also test relational narrowing: for two Boolean arguments, use
   a contract-proof premise `a == b` while the caller reaches `(false, true)`.
   Confirm that each argument's individual values remain covered, the raw
   contract proof and caller reports succeed, and the complete joint valuation
   is caller-reachable; the aggregate must withhold credit specifically because
   the pair is omitted. A vacuous proof scope also grants no credit. Neither
   marginal coverage nor success of the other prerequisite authorizes an
   affected caller when the joint set is incomplete.
   Keep that free-function control and add a bound-method control with a
   relevant receiver pre-state. For example, use a stateful
   `Gate { enabled: bool }` and `matches(&self, a: bool, b: bool) -> bool`, with
   checked premise `self.enabled == (a == b)`, postcondition
   `result == (a == b)`, and a body that returns `self.enabled`. The admitted
   contract-proof tuples `(enabled, a, b)` are `(true, false, false)`,
   `(false, false, true)`, `(false, true, false)`, and `(true, true, true)`;
   every receiver pre-state and argument marginal still contains both Boolean
   values. The caller can reach `(true, false, true)`, which the premise
   excludes. Require the raw bound-method contract proof and caller entries to
   succeed, and independently show that the checked caller domains and
   premises reach `(enabled=true, a=false, b=true)`. The aggregate must
   withhold caller proof credit specifically for that omitted joint
   receiver/pre-state and argument tuple, not because a raw report failed or an
   identity did not match.
3. **Wrong-contract and later-prerequisite mutants (AC-2).** First change only
   the second callee body so it violates its unchanged postcondition; require
   the first contract proof to pass, the second to fail, and the raw caller
   report to show `Success` while the raw contract report shows `Failure`,
   before the aggregate withholds `Verified` for the caller. Separately mutate
   only the exact generated contract bytes while
   keeping all harness identities stable; the generated-contract identity
   join must fail closed.
4. **Filtered run and complete-inventory controls (AC-1, AC-3).** Attempt a
   caller-only `--harness` selection and assert it cannot establish a
   prerequisite. Remove, duplicate, add, or make ambiguous an expected report
   entry; omit the second same-target call-site occurrence from the sealed
   inventory; and add an unaccounted same-target occurrence. Each invalidates
   the aggregate and yields no caller `Verified`.
5. **Stale evidence and identity mutations (AC-3, FR-015-AC-191).** Supply an otherwise
   successful matching contract result from another invocation, changing only
   the invocation identity; assert the join refuses it. Independently change
   the checked package, source owner/bytes, checked source-package lock,
   generated `Cargo.lock` digest, declaration, contract occurrence,
   caller/call-site, ordered signature, Rust target path/kind/triple/instance;
   and attempt trusted, prior-run or externally supplied proof evidence. Each
   must fail closed without caller `Verified`.
6. **Assumption classification (AC-4, AC-5).** Include an in-domain caller
   argument violating `requires`, run the candidate stub, and observe the
   generated call-site assertion fail on that value. Assert no assumption
   filters it out, and retain the checked `requires` clause and generated
   assertion identities outside the assumption entries. Inspect the typed
   manifest: every `ensures` predicate and each Kani-generated validity
   assumption for the havoced result and write-set state is bound to its
   checked clause, type, target and checked `modifies` write set; `modifies`
   identifies the write set but is not itself an assumption. Remove an
   assumption row and separately mutate its kind, clause, type, target and
   write set; each mutation prevents caller `Verified`. Before manifest or
   runner integration is qualified, assert the call remains inline or receives
   the existing typed unsupported/refusal result.
7. **Paired resource comparison (AC-6).** On one representative supported
   multi-call or recursive fixture, record one inline and one eligible
   contract run serially with the same toolchain, target, source identities,
   Kani class and ceilings. Record commands, verdicts, elapsed wall time and
   process-group peak memory. Report the comparison without inferring an
   improvement when either measurement is missing or the run conditions
   differ.

## Expected Results

- The healthy complete run grants caller `Verified` only after both exact
  contract proofs and the caller succeed in the same run set, all three
  affected call-site occurrences are accounted for, and each non-vacuous proof
  scope covers the complete joint set of caller-reachable receiver, argument
  and relevant pre-call-state valuations.
- A later prerequisite failure with an earlier proof passing, the raw caller
  `Success`, unary or relational narrowing despite successful raw reports,
  vacuous scope, body or generated-contract mutant,
  caller-only selection, stale result, incomplete occurrence inventory and
  each evidence/identity mutant grant no caller `Verified`.
- Repeated occurrences of one callee retain separate verified receipts. A
  mutated alias/frame identity or a member with a different unwind bound is
  refused before launch; an exhausted unwind result supplies no verified
  callee receipt.
- The bound-method relational control has successful raw proof and caller
  entries and full individual receiver/argument marginals, but no caller proof
  credit because `(enabled=true, a=false, b=true)` is reachable at the call
  site and omitted by the joint proof domain.
- The typed assumption manifest distinguishes checked preconditions from
  postcondition and havoc assumptions. No assumptions are inferred from a
  successful caller report.
- A reachable argument violating `requires` fails a call-site assertion and
  is not filtered from the caller's symbolic domain.
- AC-5 currently holds by inspection: Codegen has no production
  `stub_verified` emission path, so callers remain inline and the executor
  cannot grant contract-stub proof credit.
- Calls remain inline/refused until typed manifest integration and production
  producer/runner qualification; the current runner controls authorize no
  generated stub substitution.
- Paired resource measurements preserve the full commands and bounded-run
  evidence; results may show no improvement.

## Status

PARTIAL (IR-1686). Focused Codegen runner tests now retain exact per-occurrence
callee receipts, compare those receipts with the sealed affected-call-site
inventory, bind each to its checked alias/frame identity, reject unwind-bound
mismatches before launch, and keep a successful caller from passing when a
callee proof fails. The installed Kani 0.68 complete-run qualification remains
unresolved; the typed assumption-manifest integration and paired resource
measurements are also open. Calls therefore remain inline or refused.
