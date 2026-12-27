# X1 standalone Kani controls

This is the standalone Kani adapter experiment from Filament Specification ADR-005 §10.
The [handwritten subject](../../tests/fixtures/ir1781_x1.rs) contains no generated proof program.
The [qualification test](../../tests/it/ir1781_x1.rs) uses the installed standalone Kani executable,
the existing bounded process runner, the exported report reader, and the strict assertion playback
reader. Its native confirmation evaluates the handwritten Rust subject on the retained typed draws.

## Reproduction

Set `IR1781_KANI_BIN` to the absolute path of the pinned standalone Kani 0.68.0 executable.
Choose a new absolute output directory for `IR1781_EVIDENCE_DIR`. On a host with enforceable
process-tree memory scopes, run the ignored qualification test via ix-build:

```sh
IX_BUILD_QUEUE=off ix-build run --ticket IR-1781 --class point --memory 16000000000 -- \
    env IR1781_KANI_BIN=/absolute/path/to/kani \
        IR1781_EVIDENCE_DIR=/absolute/path/to/new-output \
    cargo test --locked --test it -j 4 -- \
        ir1781_x1_pinned_standalone_controls --ignored --nocapture --test-threads=4
```

The test checks the Kani 0.68.0 and CBMC 6.11.0 version report. It selects exact harness names,
CaDiCaL, an explicit unwind, and launch-local exported JSON, with playback printing on the two
assertion controls. Each trial takes place in a fresh scratch directory. Cold and warm denote the
first and repeated control sets under the same installed tools; neither the OS nor the installed
tool caches are reset.

| Installed executable | SHA-256 |
|---|---|
| Kani launcher, Titan | `db108ee27d423ac59ce778484b76a84b024e9503ca4e1517cd96c200a8ae03e5` |
| Kani launcher, Terra | `6692cd9b880217a6ff377ef0d838061dd3bd24b4fed2c8441d7a316dde6525e6` |
| Kani driver | `a0f84272664e45a6b9f1ad7671c2e20aa4523676fb57f5310c18b0a359278a6d` |
| CBMC 6.11.0 (`cbmc-6.11.0`) | `01ae2ae74a9dc5673631e42256f780393081650f4a22d6f4220566c0deb1643a` |

The installed Kani compiler pins `nightly-2026-08-21-x86_64-unknown-linux-gnu`,
`rustc 1.100.0-nightly (8925ea358 2026-08-20)`. The exported report uses schema `1.0`,
with target `x86_64-unknown-linux-gnu` and build mode `release`. The solver identifies itself
as CaDiCaL 3.0.0 in the retained Kani console output.

The shared outer ix-build scope uses a 16,000,000,000-byte hard limit. The nested process runner
disables swap and confirms the same cap for each verifier tree before launch. Each trial budgets
300 seconds including fixture copy, report parsing and native observation. The launcher stops
at 290 seconds to reserve time for teardown. Per-case peak in the test record is the existing
runner's observed process-group RSS sample. The outer ix-build receipt supplies a separate
aggregate peak for the entire invocation, including the test executable and its retained data.

## Controls

| Control | Evidence required |
|---|---|
| Loop 0, 1, 4 | Complete coverage with explicit exit-condition unwinding. One-short controls establish whether the tool refuses, reports an unwind failure, or needs no positive unwind at zero. |
| False guard / absent cover | The former has a reported but unreachable cover. The latter can report a successful property without any required cover. Both are refused as proof by the qualification test. |
| Healthy / wrong stub | A matching stub preserves the handwritten callee's property. The wrong stub reports the selected assertion failure. |
| Recursion | The complete depth check covers the largest admitted input; the shortened bound reports an unwind failure. |
| Panic | The panic reappears as a property failure with the declared assertion identity. |
| Healthy / mutated threshold | Healthy covers the edge input and verifies. The mutant yields Boolean, signed 8-bit, unsigned 16-bit draws in that order; the native body agrees with the original domain and reproduces the failed assertion. |
| Truncated / duplicated playback | Removing the final fence or appending a second console copy must not produce a valid selected assertion. |
| Two failures | The report identifies both original harnesses, with their distinct assertion blocks. An unselected transcript does not identify a sole counterexample. |

## Retained evidence

The local output includes the input source hash, launcher hash, tool versions, unchanged report
and console bytes, per-trial timing and peak observations, and the native witness disposition.
Publish report fixtures with only scratch and toolchain checkout paths replaced. Retain both
original and published hashes so a redacted fixture is not confused with the exact observed bytes.

The first integrated attempt, `r45583`, retained all 32 dispositions. Four playback launches
exited 2 before creating a report because the pinned CLI requires `-Z concrete-playback` with
`--concrete-playback print`. The other 28 controls passed in that attempt. The corrected command
enables the feature for the two playback cases and keeps the same handwritten subject and bounds.
The corrected Titan request `r45599` was cancelled before launch while waiting for memory
admission. The corrected run was submitted to central admission and placed on Terra as `4723`.
The installed Kani driver and CBMC hashes agree across both hosts. The launcher hashes differ
and are recorded separately above.
