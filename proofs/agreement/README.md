# Generator agreement proofs

Only maintainers run these obligations. Nothing in a user proof builds this crate.
The Codegen admission table is in `crates/kani-gen/src/kani/generate/agreement.rs`.
Its private renderer `machine.rs` is compiled directly into this crate's build script.
The script supplies symbolic variables to that renderer. It does not transcribe the
operator formulas. The reference calls use Codegen's pinned production Exact API.

## Reproduction

From this directory, select one proof by its exact name in `verified.tsv`.
Run serially on Titan with Kani 0.68.0, CaDiCaL, CBMC 6.11.0 and unwind checks enabled.

```sh
ix-build run --class kani --ticket IR-1696 --units 1 --memory 16GB -- env RUSTC_WRAPPER= CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR="$PWD/target" /usr/bin/time -v timeout --foreground -k 5 1750 cargo kani --harness add --exact --unwind 8 --solver cadical --output-format regular -Z unstable-options --export-json "$PWD/add.json"
```

Require one successful harness, no failed checks and both covers. Negative controls
`bad_add`, `bad_lt` and `boolean_bad_and` must fail the agreement assertion
(r20897, r20904 and r20922 respectively). Wall time includes compilation and
maximum RSS is in KiB. IR-1696 records the original Titan runs.

## Adding a row

1. Implement the candidate in the shared renderer and generate its obligation in
   this crate. Keep it inaccessible from user generation until it passes.
2. Draw every input of the intended domain. Check values and refusal kinds
   against Exact, using a fresh unlimited meter. Add a failing control per family.
3. Record successful selectors in `verified.tsv` and add the operation, domain
   and exact proof selector to the admission table. Route every producer through
   admission. Repeat affected proofs on renderer changes and all on Exact changes.
   Remove stale rows until the proofs succeed. Fall back to Exact or a named refusal.
4. Run the agreement tests in filament-codegen-kani-gen. The inventory test checks
   renderer patterns against the table, proof receipts and Exact dependency pin.

## Scope

Add, subtract and negate require representable signed 128-bit results. Multiplication
requires signed 64-bit operands and product. The generator checks the entire operand
rectangle. Integer comparisons cover all signed 128-bit pairs. Boolean operations
cover all truth values. Arithmetic draws arbitrary nonempty signed 128-bit result
intervals and tests both completion and domain refusal. The Exact outcome is
retained until proof exit to avoid destructor traversal. The obligations establish
operation values and domain refusals, not arbitrary resource schedules or drop behavior.

The runtime gate checks the recorded operation, domain and selector together,
and declines all rows if the renderer or proof inputs have drifted. After
verifying affected obligations, record the SHA-256 of the RFC 8785 string
encoding of the concatenated inputs. From this directory the following command
prints the digest for comparison with `inputs.sha256`.

```sh
cat ../../crates/kani-gen/src/kani/generate/machine.rs Cargo.toml build.rs src/lib.rs | jq -Rsj 'tojson' | sha256sum
```

This digest detects stale inputs. The Kani results establish agreement.
