# Machine operation agreement

The generator admits a machine expression only when its entire operand range
fits a qualified row in `crates/core/src/core/agreement/proof_table.rs`. Each
row names the checked operation, its domain, the public Exact obligation and
the positive and negative harnesses. The workspace pins the same Exact source
for the generator and this crate. The qualification build uses the production
renderer in `crates/core/src/core/machine.rs`.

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

The machine harnesses for addition, subtraction and negation cover
representable signed 128-bit results. The public Exact bridges qualify signed
64-bit operands for those operations and integer comparisons. Arithmetic
harnesses draw arbitrary ordered result bounds and check completion and
domain refusal. Boolean harnesses cover all truth assignments. Multiplication,
conversion and narrowing remain pending while their public Exact obligations
are open. A missing qualification or an operand range outside its domain
requires an Exact evaluator or a typed refusal.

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
