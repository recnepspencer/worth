# Contributing to WORTH

Issues, design criticism, reproductions, documentation improvements, and code
contributions are welcome.

Before working on code, read [AGENTS.md](./AGENTS.md) and every document under
[`docs/coding-guidelines`](./docs/coding-guidelines). WORTH treats authority,
truth ownership, phase progression, physical placement, performance, and test
evidence as mechanically enforced architecture rather than local convention.

## Toolchain

`rust-toolchain.toml` pins stable Rust **1.99.1** (with `clippy`, `rustfmt`
and `llvm-tools`). CI uses the same pin. When you upgrade, change the
toolchain file, the workflow pins and `workspace.package.rust-version`
together, then rerun the full Tier-1, doc-test and release-court lanes.

## Build and test

The repository is one Cargo workspace: the 14 core packages in `crates/`,
userland in `packages/`, and tier-2 courts in `courts/`. Keep edits cheap.

- **Focused first.** Run `cargo nextest run -p <crate>` for the crate you
  touched (`cargo-nextest` 0.9.140 or newer) and
  `cargo test --doc -p <crate>` for its doc-tests. Widen only as far as the
  change's blast radius (`python3 -B tools/v2_guard.py --blast-radius --table`)
  requires.
- **One suite binary per crate.** Integration tests are modules under
  `tests/suite/`, declared inline in `tests/suite.rs`. Do not add new test
  binaries: each one links the whole dependency graph.
- **Courts run optimized.** `cargo test --release -p dst-court` (replay a
  failure with `WORTH_DST_SEED=<u64>`) and
  `cargo test --release -p signal-perf-court` are release lanes.
- **Shared caches.** Keep one `CARGO_TARGET_DIR` per checkout, or isolate it
  per parallel worktree. sccache works as a `rustc-wrapper`. Use
  `CARGO_INCREMENTAL=0` in cold CI-style environments.
- **Build scripts** declare `cargo::rerun-if-changed`.
- **Python tooling** always runs as `python3 -B`.

Before you open a pull request, run the source checks listed in
[AGENTS.md § Verification commands](./AGENTS.md#verification-commands).

## Pull requests

Keep a pull request centered on one coherent responsibility. Explain:

- the behavior or boundary being changed;
- the authority owner and destination topology;
- the focused tests or other evidence that protect the change; and
- any compatibility, recovery, or performance consequence.

## Contributor grant

WORTH uses a commercial/source-available licensing model. To preserve the
project's ability to issue commercial licenses and eventually convert released
versions to Apache-2.0, every contributor must agree to the
[Contributor License Agreement](./CONTRIBUTOR-LICENSE-AGREEMENT.md).

The pull-request template records that agreement. Do not submit a contribution
on behalf of an employer or another rights holder unless you are authorized to
make the grant.

## License

Contributions accepted into this repository are distributed under the same
[Business Source License 1.1](./LICENSE) terms as the repository and are also
covered by the contributor grant.
