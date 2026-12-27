# X1 standalone Kani controls

This is the standalone Kani adapter experiment from Filament Specification ADR-005 §10.
The [handwritten subject](../../tests/fixtures/ir1781_x1.rs) contains no generated proof program.
The [qualification test](../../tests/it/ir1781_x1.rs) uses the installed standalone Kani executable,
the existing bounded process runner, the exported report reader, and the strict assertion playback
reader. Its native confirmation evaluates the handwritten Rust subject on the retained typed draws.

Terra run r3975 qualified all 34 cold and warm rows with Kani 0.68.0 and CBMC 6.11.0.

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
CaDiCaL, an explicit unwind, and launch-local exported JSON, with playback printing on the
selected assertion mutant and both batch controls. Each trial takes place in a fresh scratch
directory. Cold and warm denote the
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

The test verifies an enclosing cgroup-v2 memory limit of at most 16,000,000,000 bytes with swap
disabled before launching any tools. The test executable and verifier remain in that scope.
Each trial budgets 300 seconds including fixture copy, report parsing and native observation.
The launcher stops at 290 seconds to reserve time for teardown. Each trial records the scope's
aggregate peak from its own open `memory.peak` measurement, including the host test executable,
the verifier and cache charged to that scope. The summary also records the enclosing cgroup's
lifetime peak at completion. The test records each selected harness's reported verification
duration along with launcher and postprocessing wall times.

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
| Two failures | The report identifies both failed assertions. The same-draw control refuses the second cover witness. The replacement control requires independent native confirmation of both selected assertion blocks. |

## Retained evidence

The local output includes the input source hash, launcher hash, tool versions, unchanged report
and console bytes, per-trial timing and peak observations, and the native witness disposition.
Publish fixtures with scratch and toolchain checkout paths replaced and trailing spaces removed
from the printed harness headings. Retain both
original and published hashes so a redacted fixture is not confused with the exact observed bytes.

The first integrated attempt, `r45583`, retained all 32 dispositions. Four playback launches
exited 2 before creating a report because the pinned CLI requires `-Z concrete-playback` with
`--concrete-playback print`. The other 28 controls passed in that attempt. The corrected command
enables the feature for the two playback cases and keeps the same handwritten subject and bounds.
The subsequent Titan request `r45599` and Terra request `4723` were both cancelled before
launch. The qualification test now keeps the verifier in the test host's enclosing cgroup so
the memory limit covers their combined usage. The installed Kani driver and CBMC hashes agree
across both hosts. The launcher hashes differ and are recorded separately above.

### Luna r2056

The run at `624d08a8` used Kani launcher
`e531fdf2fdfb764bb8d7a4c52e32029b409cce220417cd80a6a14e10ddf6bec0` and handwritten source
`7836ff4e3abf90d474632cf59d6d040a8c4df4342dbb5236a8eede859b11f7b7`. Its confirmed cgroup
limit was 16,000,000,000 bytes with swap disabled. The enclosing lifetime peak was
9,923,559,424 bytes. Thirty of 32 rows met their original expectations. Both remaining rows
reported failures on the two exact authored assertions, but the second harness printed only a
cover witness at byte `7`. The selected first witness replayed natively as
`true, -3_i8, 258_u16`. The second witness earns a refusal because the report establishes
the failed check while the printed block supplies only reachability.

| r2056 case | First wall ms / peak B | Repeat wall ms / peak B |
|---|---:|---:|
| Selected assertion mutant | 737 / 7,309,492,224 | 705 / 7,311,011,840 |
| Same-draw batch | 1,001 / 7,310,573,568 | 956 / 7,311,613,952 |

The replacement batch selects the same first harness and a separate second harness whose
cover is satisfied at byte `6` and whose assertion fails at byte `7`. The acceptance case
requires the strict reader to select both witnesses
by name and the handwritten native predicates to reproduce both assertions. If the pin still
cannot provide both witnesses, ADR-005 §10 calls for split independent harness reports under
one budget, preserving all checks.

The representative cold report and stdout files below preserve the tool output with the
scratch and toolchain path prefixes replaced and trailing heading spaces removed from stdout.
The original hashes bind the bytes retained by
r2056. The published hashes bind the linked copies.

| File | Original SHA-256 | Published SHA-256 |
|---|---|---|
| [Selected mutant report](ir1781-evidence/assertion-mutant.report.json) | `75e3f620e81e07ab699447cda386ba6535fd744f61ef930acaae5a8c0ff084f3` | `339fad687c775444f2d108323e9d96093606cddfcd919a169ea615ddf29bcc80` |
| [Selected mutant stdout](ir1781-evidence/assertion-mutant.stdout.txt) | `88b815193d59560a926ac3f660fe6cbef0650381f2aa3144eb6f89146bc46686` | `22ae86f0c88e120151f2255e0d81370f75286b36f199e12abf3c8865448ddb74` |
| [Same-draw batch report](ir1781-evidence/cover-only-batch.report.json) | `123dd47cb8852b4f073ddaf3b77efbdfc16de5bd26e3b6652a7795c1517d9843` | `ec266f903791a724f9ff22e39ec5a7665094c4d06a3b101f5277105e38676014` |
| [Same-draw batch stdout](ir1781-evidence/cover-only-batch.stdout.txt) | `e9f300f742d4ce5560d79a638c1d1b25db0d12a1c90a396f341a0c408153a548` | `a73aab76e163774d51af98ae84be22103fe11f46cf7435945f6a818c666c51ce` |

### Terra r3967

The run at `ed521b36` used handwritten source
`b8d58ebdc1a717d4a414ee251e2a782f4b88b0b2ad365ea6d3cf04ad70d877f8` and the Terra launcher
identified above. The hard limit was 16,000,000,000 bytes with swap disabled, and the enclosing
lifetime peak was 10,863,824,896 bytes. Twenty-eight of 34 rows met their expectations. All six
remaining rows reported the primary mutant's authored assertion failure and a satisfied cover
but printed only the cover block for that harness. Luna had printed the assertion for those
same shared draws.

The distinct second harness printed both blocks on Terra, with cover byte `6` and assertion
byte `7`. Its cold report lists the second harness at 53 ms and the primary mutant at 288 ms.
The unchanged same-draw second harness printed its byte-`7` cover and no assertion on Terra.
The same-draw control accepts the exact cover-only refusal or an exact assertion witness
confirmed against the native subject, since the pin can select different block kinds for shared
draws. Both outcomes require the report to identify the failed assertion.

| r3967 case | First wall ms / peak B | Repeat wall ms / peak B |
|---|---:|---:|
| Selected assertion mutant | 713 / 7,086,555,136 | 814 / 7,083,311,104 |
| Same-draw batch | 895 / 7,087,271,936 | 917 / 7,084,478,464 |
| Distinct batch | 890 / 7,086,936,064 | 978 / 7,084,384,256 |

The primary mutant now covers the passing draw `true, -3_i8, 259_u16` and retains the unique
failure at `true, -3_i8, 258_u16`. The healthy threshold still covers the original edge at
`258`. Terra r3975 measured the revised pair below.

| File | Original SHA-256 | Published SHA-256 |
|---|---|---|
| [Terra distinct batch report](ir1781-evidence/terra-distinct-batch.report.json) | `96b0a31b8d60bf05dfff11a0387114e26bb711fc710493fefb60a14200990596` | `603f4b30e97a3d317c50e4479d24f5bc17083f0992babd08502cf44a8acd3788` |
| [Terra distinct batch stdout](ir1781-evidence/terra-distinct-batch.stdout.txt) | `b0597dcfc292e5a474028b5cd9e13b62d897776489bef5393d901eabbb63532b` | `834e001ee2ff9e50bdc4091b7906225b736f2ac446ff1a9e905dac07b059d13c` |

### Terra r3975

Central admission request `4793` ran commit `a33fddbc4556bf4230dede6e2da32f3463928125`
with handwritten source SHA-256
`e68e3b3aba9863ea32a788fb1e5fba32f607b931da99426f5b92be06b6e2f95b`. All three Rust
tests passed, including the installed cold and warm suite and both report regressions. All
34 trial rows passed. Trial wall times ranged from 308 to 1,069 ms. The maximum trial
aggregate peak was 6,742,745,088 bytes and the enclosing lifetime peak was 9,581,015,040
bytes, against the effective 16,000,000,000-byte limit with swap disabled.

The loop bounds `1`, `2`, and `5` verified lengths `0`, `1`, and `4` respectively.
An unwind bound of zero also verified the length-zero case. One-short bounds failed
unwinding for lengths `1` and `4` and for recursion. The false guard and absent cover
were refused, while the wrong stub and panic reported the authored assertion failures.
The standalone mutant replayed with the Boolean, signed 8-bit, and little-endian unsigned
16-bit draws `true, -3, 258`. Duplicated and truncated playback were refused.

Both rounds refused the same-draw second harness's byte-`7` cover as assertion evidence.
The distinct batch confirmed both failed assertions against the handwritten native predicates.
The first cover used `true, -3, 259` and its assertion witness used `true, -3, 258`. The
second cover used byte `6` and its assertion witness used byte `7`. The cold report records
294 ms for the first harness and 56 ms for the second.

| r3975 case | First wall ms / peak B | Repeat wall ms / peak B |
|---|---:|---:|
| Selected assertion mutant | 674 / 6,726,828,032 | 656 / 6,711,521,280 |
| Same-draw batch | 935 / 6,725,083,136 | 935 / 6,711,373,824 |
| Distinct batch | 955 / 6,721,716,224 | 1,069 / 6,711,595,008 |

Only the documented scratch and toolchain prefixes and stdout heading spaces were changed
in the published cold artifacts.

| File | Original SHA-256 | Published SHA-256 |
|---|---|---|
| [Qualified distinct batch report](ir1781-evidence/terra-qualified-batch.report.json) | `ae21ed4ea764ee6c30ee342912d28cae5e83aea58ae9b97f555840f687a52b00` | `553aecedce1421547514306201af194788e9f9168125c0927fe37a9e030a702d` |
| [Qualified distinct batch stdout](ir1781-evidence/terra-qualified-batch.stdout.txt) | `45a00c47c03879d1331c905f421a8445e76c026fb5b4489885a57af102c47b3e` | `a6186a97bad05b79e9ead81aaa5785f65fe0c1e5ccaad5ed3698b80b22c0ebb7` |
