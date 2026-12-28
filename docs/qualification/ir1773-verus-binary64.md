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

## IR-1697 guard and mutation controls

Luna ran the extended fixture at Codegen
`18c78a93cd77c91aa3ba17c8a85dba18caa80e45` using Verus
`0.2026.11.02.8bf68ee` and Rust `1.99.1-x86_64-unknown-linux-gnu`.
The copied fixture's SHA-256 was
`44bad2c579a15ed65882d14d8ce72bbe4ce0a4193836b229cfa4a3517c2c2134`.
Each selector ran in a non-interactive central ix-build request with a
16,000,000,000-byte hard cap and a 299-second timeout plus one second for
forced termination. The wall column is the verifier's own total time.

| Selector | Central / Luna | Verus wall | Observed peak | Result |
| --- | --- | ---: | ---: | --- |
| `add_positive` | 4766 / r2053 | 1.180 s | 313,339,904 B | Verified |
| `multiply_positive` | 4768 / r2055 | 1.027 s | 154,583,040 B | Verified |
| `add_wrong_operand` | 4765 / r2051 | 1.306 s | 317,235,200 B | Intended postcondition failed |
| `multiply_wrong_operand` | 4767 / r2054 | 0.745 s | Unmeasured | Intended postcondition failed |
| `add_two_wrong_operands` | 4758 / r2047 | 1.092 s | 137,498,624 B | Intended postcondition failed |
| `multiply_two_wrong_operands` | 4760 / r2049 | 1.257 s | 186,322,944 B | Intended postcondition failed |
| `add_outside_guard` | 4761 / r2050 | 1.324 s | 282,611,712 B | Finite-operand precondition failed |
| `multiply_outside_guard` | 4759 / r2048 | 1.148 s | 283,881,472 B | Finite-operand precondition failed |

The two-operand mutations execute the same Rust operator on `3.0` and
`4.0` while retaining the expected result for `1.0` and `2.0`. The guard
controls pass a symbolic nonfinite operand to the guarded callable. The
original four assumptions are unchanged. These verifier results support
the finite-input, non-NaN-result diagnostic only. Production identity,
exception observations and full native row qualification are still open.
