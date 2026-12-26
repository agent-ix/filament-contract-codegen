# filament-contract-codegen

Deterministic Rust, property-test, proof, and evidence generation from Filament contracts.

## Commands

```bash
make fmt              # format with rustfmt
make fmt-check        # verify formatting (CI gate)
make lint             # locked clippy with -D warnings
make test             # locked cargo test
make build            # locked release build
make msrv
make spec             # Quire-validate the specification, plan and review documents
make clean            # cargo clean
make tools            # once per machine: llvm-tools (stable), cargo-llvm-cov and Kani, which the test suite drives
make deny             # cargo-deny dependency policy checks
make use-local        # patch first-party git deps to sibling checkouts via a gitignored .cargo/config.toml; snapshots Cargo.lock to .cargo/Cargo.lock.pre-local; fails if cargo metadata fails or a patch is unused
make use-remote       # delete the patch config and restore Cargo.lock from that snapshot (no snapshot: lock untouched)
make rustdoc          # build warning-free API documentation
make ci               # every local gate above except build and clean
```

`LOCKED` (default `--locked`, empty while `.cargo/config.toml` exists) is passed to the cargo
targets that resolve dependencies (`lint`, `test`, `build`, `msrv`, `kani`, `rustdoc`); override
it, e.g. `make lint LOCKED=`, when a patch or a deliberate lock change makes `--locked` wrong.

## Bounded Kani execution

The runner starts Kani inside a host-enforced memory group with the smaller of the harness ceiling
and the product-wide 16 GB (16,000,000,000 bytes) maximum, and stops the whole group at either its memory or wall-clock
ceiling. It records the maximum process-group RSS sample as evidence; sampling does not enforce the
limit. It refuses before launch if the host cannot enforce the ceiling and terminate the whole group.
Ordinary Kani runs retain their host filesystem and network environment. Generated proofs of
user libraries run on Linux inside bubblewrap with network access disabled and writes limited to
the staged proof package and its target directory; the existing cgroup launcher still wraps that
process. User-library proofs refuse before launch when this boundary is unavailable and are not
supported on other platforms. A structural scan (`tests/it/kani_run_scan.rs`) keeps platform and
confinement implementation details out of `src/kani/run/`.

## Safety scaffolding

- `clippy.toml` caps cognitive complexity / arg count
- `deny.toml` allow-lists licenses and denies unknown registries/git sources
- The root crate opts into the workspace's denied Clippy `undocumented_unsafe_blocks` lint; `make lint` and CI enforce it.
- `rustfmt.toml` uses stable rustfmt settings with a 100-char width. CI fails on drift.

## Layout

```
src/lib.rs                 # crate root
tests/it/main.rs           # the merged integration test binary; each former tests/*.rs file is a mod here
schemas/                   # domain output contracts included by their owning library producers
spec/                      # spec.md (Subsystem Registry), tests.md (matrix index), <subsystem>/{stakeholder,functional,non-functional,matrix}/ per filament-contract-ir:ADR-0056; the suite registry is spec/core/matrix/suites.md
reviews/                   # quire-validated SpecReview artifacts
scripts/                   # dependency gate data and one-copy check
scripts/cg_gates.rs        # Rust Kani scope/gate and FSpec preflight selftest
```

New integration tests go under `tests/it/` as a module of the single `it` binary (add the file plus a
`mod <name>;` line in `tests/it/main.rs`), not as a new top-level `tests/<name>.rs` -- Cargo links and
starts a whole new process per top-level `tests/*.rs` file, which is exactly what `it` exists to avoid
(IR-237). A file only stays a separate `[[test]]` target when it genuinely needs its own process
(racy process-global state, or a subprocess assumption of being the sole executable); none of the
current files needed that.
