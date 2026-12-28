# Machine operation agreement

The generator admits a machine expression only when its entire operand range
fits a row in `crates/kani-gen/src/kani/generate/proof_table.rs`. Each row
names an operation, its domain and its agreement proof. The workspace supplies
the same Exact dependency to the generator and this crate. The build script
uses the generator’s own `machine.rs` to render each Kani agreement harness.

FR-038-AC-4 assigns the Decimal equality and inequality rows to the Verus
obligation on Exact's public `planned_equality`. The separate installed Kani
tests execute the authored healthy and mutant Decimal rules and replay the
counterexample through the native evaluator.

**Maintainer rule.** Run the installed suite during review of every change to
`machine.rs`, admission in `agreement.rs`, the proof table, this crate or the
workspace version of Exact.
Record the results in the review. With Kani and CaDiCaL installed, run

```sh
cargo test -p codegen-agreement --test installed -- --ignored --exact installed_agreement --test-threads=1
```

The test runs each selector serially with unwind checks enabled. Each positive
proof must verify and reach both covers. Each deliberately wrong expression
must fail only the agreement assertion. To inspect an individual proof, run

```sh
cargo kani -p codegen-agreement --harness add --exact --solver cadical --unwind 8
```

Addition, subtraction and negation cover representable signed 128-bit results.
Multiplication takes signed 64-bit operands with a representable signed 64-bit
product and widens the result. Arithmetic proofs draw arbitrary ordered result
bounds and check completion and domain refusal. Comparisons cover all signed
128-bit pairs. Boolean proofs cover all truth assignments. A missing row or an
operand range outside the proved domain requires an Exact evaluator or a typed
refusal. User proofs never run this suite.

`composite_eq_step` is operation-level evidence only. It proves the
shape-independent Boolean composition operator
`equal(prefix + field) = equal(prefix) && equal(field)` against pinned Exact's
Boolean `And` evaluator on arbitrary completed Boolean results.
`composite_eq_step_drop_last` is its negative control. This does not prove
record or tuple equality, does not authenticate declarations or slot layout,
and is not an enablement basis for a user-proof row. Composite equality stays
disabled with a named refusal until a record-level equivalence proof exists.
The direct `planned_equality` composite fixture was not tractable under the
tested Kani bounds; the positive and negative operator receipts remain useful
only for the conjunction operation itself. Activating the dormant fieldwise
path also requires an Exact API for a caller-funded, allocation-free i128
projection of bounded integer leaves: `Integer::as_big()` may allocate or
populate a cache without the caller's funding callback, so it cannot be used
for that extraction. This block does not change Exact or add such an API.

Measure the first step with the same solver and unwind bound:

```sh
cargo kani -p codegen-agreement --harness composite_eq_step --exact --solver cadical --unwind 8 --output-format regular
```
