---
id: TC-072
title: "Verify proved-function-contract call abstraction"
type: TC
relationships:
  - target: ix://agent-ix/filament-contract-codegen/FR-058
    type: verifies
---
# TC-072: Verify proved-function-contract call abstraction

## Description

This case verifies [FR-058](../functional/FR-058-proved-function-contract-call-abstraction.md)
using the installed Kani 0.68 toolchain through the bounded runner. It records
the exact run-set report, generated identities, checked target and typed
assumption manifest. A Kani process result or a successful caller entry alone
does not settle the contract proof obligation.

## Test Procedure

1. **Healthy paired run (AC-1, AC-2).** Build one checked callee with a
   `requires` clause, an `ensures` clause, a `proof_for_contract` harness and
   one caller using `stub_verified`. Use caller domain `x in 0..=1` and a
   non-vacuous contract-proof domain covering both reachable values. Run the
   complete Kani set. Assert exactly one successful report for the contract
   proof and caller, linked to the same invocation, checked declaration,
   occurrence, exact call site and caller, ordered signature, generated
   identities and Rust target. Only after this pair is joined may the
   aggregate classify the caller as `Verified`.
2. **Narrower proof scope (AC-1, AC-3).** Narrow only the contract-proof
   domain to `x = 0` while the caller still reaches `x = 1`. Assert that the
   otherwise successful contract proof does not authorize that caller. Also
   verify a vacuous proof scope grants no caller `Verified`.
3. **Wrong-contract mutant (AC-2).** Change only the callee body so it
   violates the unchanged postcondition. Run the full set. Kani may report the
   caller `Success` while the contract proof fails; assert the aggregate does
   not report caller `Verified`.
4. **Caller-only selection (AC-3).** Select only the caller harness with
   `--harness`. Assert no contract proof report is present and the aggregate
   does not report caller `Verified`, regardless of caller status.
5. **Stale evidence and identity mutations (AC-3).** Supply an otherwise
   successful matching contract result from a prior invocation to the current
   caller-only run; assert the invocation mismatch prevents caller `Verified`.
   Independently remove, duplicate
   and make ambiguous an expected report entry; change the checked package,
   source owner/bytes, dependency lock, declaration, contract occurrence,
   call site, caller, ordered signature or Rust target; and attempt trusted,
   prior-run and externally supplied proof evidence. Each must fail closed
   without caller `Verified`.
6. **Assumption classification (AC-4, AC-5).** Include an in-domain caller
   argument violating `requires`, run the candidate stub, and observe the
   generated call-site assertion fail on that value. Assert no assumption
   filters the value out. Inspect the generated call assertion and typed
   manifest. Assert `requires` is an assertion, while
   `ensures` and the allowed havoc type-validity constraints are assumptions
   bound to their checked clauses, target and write set. Remove an assumption
   row and separately change its kind, clause and target; each mutant prevents
   caller `Verified`. Before manifest integration, assert the call remains
   inline or receives the existing typed unsupported/refusal result.
7. **Paired resource comparison (AC-6).** On one representative supported
   multi-call or recursive fixture, record one inline and one eligible
   contract run serially with the same toolchain, target, source identities,
   Kani class and ceilings. Record commands, verdicts, elapsed wall time and
   process-group peak memory. Report the comparison without inferring an
   improvement when either measurement is missing or the run conditions
   differ.

## Expected Results

- The healthy complete run grants caller `Verified` only after both exact
  entries succeed in the same run set and the non-vacuous proof scope covers
  every caller-reachable value.
- The narrower/vacuous scope, body mutant, caller-only selection, stale result
  and each evidence/identity mutant grant no caller `Verified`.
- The typed assumption manifest distinguishes checked preconditions from
  postcondition and havoc assumptions. No assumptions are inferred from a
  successful caller report.
- A reachable argument violating `requires` fails a call-site assertion and
  is not filtered from the caller's symbolic domain.
- Calls remain inline/refused until the manifest integration and exact
  run-set aggregation are available.
- Paired resource measurements preserve the full commands and bounded-run
  evidence; results may show no improvement.

## Status

PLANNED (IR-1686). The initial Kani 0.68 probes are recorded on IR-1686; they
show the wrong-contract caller can report success while its contract proof
fails, and that a caller-only invocation omits the contract proof. These
probes do not satisfy the future production-runner controls or performance
measurement.
