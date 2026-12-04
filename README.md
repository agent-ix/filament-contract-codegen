# Filament Contract Codegen

[![Discord](https://img.shields.io/badge/Discord-Join%20us-5865F2?logo=discord&logoColor=white)](https://discord.gg/k8DVhuYBR2)
[![Filament](https://img.shields.io/badge/Filament-Specification%20Language-1F6FEB)](https://github.com/agent-ix/filament-spec-language)

filament-contract-codegen is a Rust library that generates oracles, property tests,
proofs and evidence records from one checked contract package.

Its input is a checked contract package from
[filament-contract-ir](https://github.com/agent-ix/filament-contract-ir). The
property tests are proptest strategies and harnesses, the proofs are Kani
harnesses, and each evidence record links an output to its clause. The same
package always generates the same bytes. A counterexample from a failed proof
is replayed through FSL to confirm the violation.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hero-dark.svg">
  <img alt="One checked contract package goes into filament-contract-codegen and fans out into four generated outputs: Rust oracles, property tests, Kani proofs and evidence records. A counterexample from a Kani run is replayed natively through FSL, and the result is either a reproduced violation or an evidence failure." src="docs/images/hero-light.svg">
</picture>

> **Status: public prerelease.** The public API is not stable, `Cargo.toml`
> sets `publish = false`, and nothing here is a release approval. Expect
> breaking changes.

A clause that codegen cannot lower becomes a typed refusal in the claim map. A
counterexample that FSL cannot reproduce is reported as an evidence failure.

## Replay example

Codegen has no command line, and building its inputs takes a checked package.
The smallest self-contained piece is the replay step. It takes the values Kani
found, runs them through a FSL function that mirrors the clause, and checks
whether FSL agrees the clause is violated. These excerpts are from
[`tests/it/skeleton_spine.rs`](tests/it/skeleton_spine.rs), which runs in the
default test lane:

```rust
const VIOLATING_TWIN: &str = "balance_pre + amount_current";
const FUNCTION: &str = "balance_never_grows";

fn native_source(post_balance: &str) -> String {
    format!(
        "language \"ix:native\" edition \"1-draft\";\n{PROFILE}\
         function {FUNCTION} using v(amount_current: Int[0, 1000], balance_pre: Int[0, 1000]): \
         Boolean pure {{ {post_balance} <= balance_pre }}\n"
    )
}

#[test]
fn tc_026_a_falsifying_input_replays_through_fsl_to_the_same_violation() {
    let result =
        replay_against(&native_source(VIOLATING_TWIN), &values(1, 5)).expect("the replay settles");
    assert_eq!(
        result.settlement(),
        WitnessSettlement::ReproducedWithEvaluatedWitness
    );
    assert_eq!(result.category(), Category::Violation);
}
```

`replay_against` calls `replay_falsification` with the decoded witness values
(`amount_current = 1`, `balance_pre = 5`). The same file shows the opposite
case: a healthy twin does not reproduce the violation, so FSL settles
`inconclusive` and names both verdicts.

## Outputs

| Output | Entry points | What you get |
| --- | --- | --- |
| Rust oracles | `generate_exact_scalar_oracles`, `generate_composite_equality_oracles`, `generate_exact_function_oracles` | A small Rust crate (`Cargo.toml`, `src/lib.rs`) that computes each contract operation exactly, plus a claim map saying which clause each function came from or why it was refused. |
| Property tests | `generate_tristate_harness`, `generate_bound_strategy`, `generate_enum_strategy`, `generate_i64_strategy` | Proptest strategies and a harness that records every case as accepted, rejected by the precondition, or discarded, with the accounting kept. |
| Kani proofs | `negotiate_kani_obligations`, `generate_state_frame_obligations`, `generate_bounded_kani_corpus_case` | Kani harnesses with explicit bounds and typed per-obligation dispositions. |
| Running Kani | `execute_kani_obligation`, `execute_kani_obligations`, `classify_kani_run` | The run's outcome, classified (see below). |
| Replay | `decode_falsification`, `replay_falsification`, `replay_counterexample` | A Kani counterexample decoded and re-run in FSL. |
| Evidence | `analyze_bound_coverage`, `parse_llvm_coverage`, `classify_clause` | Observations of which bounded cases and clauses a test run reached. |
| Routing | `negotiate_contract_package`, `generate_routed` | Settles which backend takes each item of a package, then generates for it. |
| Publishing | `write_bundle_atomic` | Writes a generated bundle to disk all at once or not at all. |

Generated Rust depends only on
[filament-contract-runtime](https://github.com/agent-ix/filament-contract-runtime) and
the customer's own types.

### Kani run outcomes

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/outcomes-dark.svg">
  <img alt="A Kani run ends as verified, falsified, cover unsatisfied, cancelled or inconclusive. Only a falsified run returns a counterexample, which codegen replays through FSL: the result is a reproduced violation, or an evidence failure when the counterexample is not valid evidence." src="docs/images/outcomes-light.svg">
</picture>

A *cover unsatisfied* run is vacuous: nothing failed, but the contract's bounds
or precondition left no case to check. Codegen reports it separately from
verified.

### Output schemas

Each generated artifact is a path and its contents. The documents under
[`schemas/`](schemas/) are the output contracts:

| Schema | Describes |
| --- | --- |
| `generated-rust-oracle-v1.schema.json`, `oracle-source-map-v1.schema.json` | Generated oracle Rust and its source map. |
| `kani-corpus-proof-graph-v1.schema.json` | The bounded Kani corpus proof graph. |
| `bound-coverage-observations-v1.schema.json` | Bound coverage observations. |

## The Filament ecosystem

Codegen is a backend between the language layer and the tools that run its
output.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ecosystem-dark.svg">
  <img alt="The Filament repositories. The main chain runs from the standard, filament-specification, to the compiler, filament-spec-language, then filament-contract-ir, filament-contract-codegen and filament-contract-runtime. filament-spec-language also feeds filament-protocol, and filament-contract-ir feeds filament-analyze. filament-observation feeds filament-protocol and filament-mltl. Above the chain, filament-driver runs it, filament-integration tests it and filament-verification plans verification. Below it, shared libraries used throughout: filament-eval, filament-exact, filament-semantic-value, filament-walk, filament-canonical and filament-verification-contracts." src="docs/images/ecosystem-light.svg">
</picture>

It depends on [filament-contract-ir](https://github.com/agent-ix/filament-contract-ir)
(the checked package and its model types),
[filament-contract-runtime](https://github.com/agent-ix/filament-contract-runtime)
(what generated code builds on),
[filament-exact](https://github.com/agent-ix/filament-exact),
[filament-canonical](https://github.com/agent-ix/filament-canonical) (identity
encoding), and
[filament-spec-language](https://github.com/agent-ix/filament-spec-language) for one
crate only, `fsl-replay`. Its tests also use
[filament-verification-contracts](https://github.com/agent-ix/filament-verification-contracts).
It is used by [filament-driver](https://github.com/agent-ix/filament-driver) and
[filament-integration](https://github.com/agent-ix/filament-integration).

## Dependency versions

Before the alpha cut, pin each Agent IX Git dependency to a full commit revision
from `main`. Package-manager pins are also allowed where published. At the cut,
per-crate release tags become the supported form. Existing tags remain and may
lag `main`; check the latest tag before choosing one.

## Building and testing

The minimum Rust version is declared by `rust-version` in `Cargo.toml`. The
real-Kani tests need `make tools` once per machine, and the full gate reads
checked-package fixtures from a
[filament-specification](https://github.com/agent-ix/filament-specification) checkout:

```bash
make ci FSPEC_DIR=/path/to/filament-specification
```

The checkout must be at the revision `Cargo.lock` pins for `filament-specification-qualification`
(`cargo metadata` shows it); another revision gives misleading failures, and
`the_fspec_dir_checkout_is_at_the_pinned_revision` fails when `FSPEC_DIR` is not that revision.

A pull request runs the library and the integration tests per target, with `FSPEC_DIR` at the pinned
revision, so that a red target is seen in the target that owns it:

```bash
FSPEC_DIR=/path/to/filament-specification cargo test --lib -- --test-threads=4
FSPEC_DIR=/path/to/filament-specification cargo test --test it -- --test-threads=4
```

`make ci` runs formatting, specification validation, Clippy, the tests under the
minimum supported Rust version, license and source checks (`cargo deny`), the
unsafe-code audit, and the API documentation build. `make kani` runs the slower
real-Kani lane. CI workflows are manual-only, so run the gate locally before
opening a pull request.

The requirements, architecture and decisions are in [`spec/`](spec/) and
[`plan/`](plan/). Use [requirement traceability](docs/traceability.md) to inspect
code claims and compute the coverage matrix. See [CONTRIBUTING.md](CONTRIBUTING.md) and
[AGENTS.md](AGENTS.md). Contributions need the [CLA](CLA.md). Agent-assisted contributions must meet the same traceability and testing requirements. A human approves every release.


## License

Licensed under the GNU Affero General Public License, version 3 or (at your
option) any later version (`AGPL-3.0-or-later`). See [LICENSE](LICENSE).

Rust source that the generator emits carries its own
`SPDX-License-Identifier: MIT OR Apache-2.0` header, so generated code can be
used under those terms; the header applies to the output only.
