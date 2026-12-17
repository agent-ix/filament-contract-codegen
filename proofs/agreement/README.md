# Machine operation agreement

The generator admits a machine expression only when its entire operand range
fits a row in `crates/kani-gen/src/kani/generate/proof_table.rs`. Each row
names an operation, its domain and a Kani harness. The workspace supplies the
same Exact dependency to the generator and this crate. The build script uses
the generator’s own `machine.rs` to render each expression.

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
