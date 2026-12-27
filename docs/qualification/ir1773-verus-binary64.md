# IR-1773 native binary64 feasibility

This diagnostic measures the Verus solver cost of connecting Rust's
`f64 +` and `f64 *` to the verifier's IEEE binary64 model. It does not
qualify an FSL operation or grant reusable machine encoding.

## Subject and trust

The positive cases execute the two Rust operators on arbitrary finite
operands. Each requires that the modeled result is not NaN. Each
postcondition compares the Rust result with the corresponding Verus
model operation. The two negative cases use operands `1.0` and `2.0`
and replace the right operand with the left. The mathematical results
are `3.0` versus `2.0` for addition and `2.0` versus `1.0` for
multiplication.

The selected Verus release exposes an IEEE specification and abstract
native operator callbacks. Four local trusted rules supply two
definitions of when finite operands may enter those callbacks and two
relations between the callbacks' result and the modeled operator.
They apply only to this artifact. They assume ordinary Rust binary64
rounding to nearest, ties to even. They do not establish the Exact
representation's admission, result conversion, restrictions, equality
or externally observable failures. The experiment does not characterize
NaN payloads, conversions, other operators, directed rounding or a
non-native Exact representation.

Sources for the selected Verus release are the
[float example](https://github.com/verus-lang/verus/blob/release/0.2026.11.02.8bf68ee/examples/float.rs)
and [native operator specification](https://github.com/verus-lang/verus/blob/release/0.2026.11.02.8bf68ee/source/vstd/std_specs/ops.rs).

## Measurement

Titan, x86-64 Linux, Verus `0.2026.11.02.8bf68ee` with Rust
`1.99.1-x86_64-unknown-linux-gnu`. Worktree base
`47652cb2d94bc81a1cbb445f409a3fd033709e54`. Each run used independent
ix-build admission with a 16,000,000,000-byte scope and an outer 299-second
timeout with one second for forced termination. Run one selector at a time.

```sh
IX_BUILD_QUEUE=off ix-build run --ticket IR-1773 \
  --head IR-1773=47652cb2d94bc81a1cbb445f409a3fd033709e54 \
  --base 47652cb2d94bc81a1cbb445f409a3fd033709e54 \
  --class must-fix --memory 16000000000B -- \
  timeout --kill-after=1s 299s "$verus_executable" --verify-root \
  --verify-function "$selector" --num-threads 4 --time --output-json \
  docs/qualification/ir1773-verus-binary64.rs
```

Verus elapsed time excludes ix-build queue time. The peak column is the
ix-build observation, which did not capture a usable value for the
first execution.

| Selector | Titan request | Verus elapsed | Observed peak | Verdict |
| --- | --- | ---: | ---: | --- |
| `add_positive` | r44834 | 1.039 s | unavailable | 1 verified, 0 errors |
| `multiply_positive` | r44843 | 0.764 s | 328,577,024 B | 1 verified, 0 errors |
| `add_wrong_operand` | r44847 | 0.670 s | 318,246,912 B | 0 verified, 1 postcondition failure |
| `multiply_wrong_operand` | r44850 | 0.936 s | 358,436,864 B | 0 verified, 1 postcondition failure |

The negative jobs exited 1 and each failed at the intended operation's
postcondition. Expected negative job exits are visible as failed jobs in
ix-build. The exact fixture has SHA-256
`2c308e14445f2816b55b1a5a6a9f594f4d41f06528ea7f36f17dcc56911c94a2`.

## Decision

Build the guarded Verus bridge for native binary64 addition and
multiplication. The observed solver cost leaves room for checked callers
and representation obligations. Before a production row chooses a
machine encoding, connect the bridge to the actual emitted fragment
and the owner definition, review the four assumptions as part of the
trusted base, and run positive and wrong-operand controls through the
shared route at the matching pins. Broader IEEE operations and
representations still need their own evidence.
