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
   one caller using `stub_verified`. Run the complete Kani set. Assert exactly
   one successful report for the contract proof and the caller, linked to the
   same invocation, checked declaration/occurrence, ordered signature,
   generated identities and Rust target. Only this paired result may classify
   the caller as `Verified`.
2. **Wrong-contract mutant (AC-2).** Change only the callee body so it
   violates the unchanged postcondition. Run the full set. Kani may report the
   caller `Success` while the contract proof fails; assert the aggregate does
   not report caller `Verified`.
3. **Caller-only selection (AC-3).** Select only the caller harness with
   `--harness`. Assert no contract proof report is present and the aggregate
   does not report caller `Verified`, regardless of caller status.
4. **Evidence and identity mutations (AC-3).** Independently remove, duplicate
   and make ambiguous an expected report entry; change the checked package,
   source owner/bytes, dependency lock, declaration, contract occurrence,
   call site, caller, ordered signature or Rust target; and attempt trusted,
   prior-run and externally supplied proof evidence. Each must fail closed
   without caller `Verified`.
5. **Assumption classification (AC-4, AC-5).** Inspect the generated call
   assertion and typed manifest. Assert `requires` is an assertion, while
   `ensures` and the allowed havoc type-validity constraints are assumptions
   bound to their checked clauses, target and write set. Remove an assumption
   row and separately change its kind, clause and target; each mutant prevents
   caller `Verified`. Before manifest integration, assert the call remains
   inline or receives the existing typed unsupported/refusal result.
6. **Paired resource comparison (AC-6).** On one representative supported
   multi-call or recursive fixture, record one inline and one eligible
   contract run serially with the same toolchain, target, source identities,
   Kani class and ceilings. Record commands, verdicts, elapsed wall time and
   process-group peak memory. Report the comparison without inferring an
   improvement when either measurement is missing or the run conditions
   differ.

## Expected Results

- The healthy complete run grants caller `Verified` only after both exact
  entries succeed in the same run set.
- The body mutant, caller-only selection and each evidence/identity mutant
  grant no caller `Verified`.
- The typed assumption manifest distinguishes checked preconditions from
  postcondition and havoc assumptions. No assumptions are inferred from a
  successful caller report.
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
