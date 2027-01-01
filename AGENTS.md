# AGENTS.md

These are the instructions for anyone, human or agent, who changes code in
this repository. For what WORTH is, read [README.md](README.md) and
[docs/architecture.md](docs/architecture.md). For how applications use it,
read [docs/build-an-application.md](docs/build-an-application.md).

## Review and verification policy

Before reviewing, read [REVIEW.md](REVIEW.md). Apply these repository skills
to each final platform slice:

- [qa-loop](skills/qa-loop/SKILL.md)
- [qa-tests](skills/qa-tests/SKILL.md)
- [code-quality-qa](skills/code-quality-qa/SKILL.md)

Work from the assigned phase or goal. Break it into slices where useful,
verify each slice, and continue until the phase is complete. Review briefs
must name the files under review; naming a skill alone does not apply it.

**Compile time is sacred.** Routine edits, reviews and slice landings use
cheap source checks and focused evidence for what the change affects.
Expensive gates belong to milestone completion, release verification and
nightly jobs. Do not automatically expand to every reverse dependency or to
full workspace CI. Reuse valid evidence, report any checks you deferred, and
never describe a focused pass as a full gate pass.

## Consumers and contributors

- **Applications** use the public facades listed below. The guard checks
  imports in `packages/` against `USERLAND_FACADE` in `tools/v2_guard_rules.py`.
- **The platform owns its guarantees.** Snapshot consistency, invalidation,
  disclosure, currentness, publication and recovery belong to public WORTH.
  A gap there is fixed in the owning crate, never rebuilt in a consumer.
  Before adding a capability, check that the facades and
  [docs/architecture.md](docs/architecture.md) do not already provide it.
  The platform never gains a second way to do the same thing.
- **Contributors** follow the [hard laws](#hard-laws-guard-enforced) below
  and [REVIEW.md](REVIEW.md). The v1 coding guidelines and milestone plans
  are archived in the `recnepspencer/worth-legacy` repository for historical
  reference. When a law blocks the cheapest local move, the law is right and
  the move is wrong. If the honest path is truly
  impossible, stop and raise the conflict. Do not invent a wrapper, alias,
  compatibility shim or parallel authority lane.

## The crate DAG

The workspace has one Cargo DAG of 24 core packages including the internal
query runtime, the three query role facades (`worth-query-host`,
`worth-query-open`, `worth-query-ops`) and five edge crates. `tools/v2_guard.py`
and `tools/v2_guard_boundaries.py` pin every edge:

```text
 1 worth-id           ← (none)
 2 worth-value        ← id
 3 worth-expr         ← id, value
 4 worth-ptree        ← id, value
 5 worth-exec         ← (none)
 6 worth-merge        ← id
 7 worth-signal       ← id, ptree, exec
 8 worth-store        ← id
 9 worth-authz        ← id, value, ptree
10 worth-schema       ← id, value, ptree, authz
11 worth-relational   ← id, value, ptree, exec, merge, signal, store, authz, schema
12 worth-home         ← id, value, ptree, exec, merge, signal, store, authz, relational
13 worth-macros       ← id                      (the only proc-macro crate)
14 worth-query-decl   ← id, value, expr, authz, macros
15 worth-query-settle ← id, value, exec, authz, relational, decl
16 worth-query-runtime ← id, value, decl, settle, relational, home, signal, store, exec, authz, merge (internal, allowlisted)
17 worth-query-host   ← id, value, decl, settle, runtime, relational, home, signal, store, exec, authz, merge
18 worth-query-open   ← id, value, decl, settle, runtime, host, relational, home, store, exec, authz
19 worth-query-ops    ← id, value, decl, settle, runtime, host, relational, home, signal, store, exec, authz
20 worth-http         ← id, signal, decl, host
21 worth-net          ← decl, http, host, ops
22 worth-devtools     ← signal, decl, host, open, ops, store
23 worth-sso          ← id, signal, value, decl, host, open, ops, http, net
24 worth-jobs         ← id, value, decl, host, open, ops, http, sso
```

- `packages/*` are userland and may import only `worth-query-decl`,
  `worth-query-host`, `worth-query-open`, `worth-query-ops`, `worth-http`,
  `worth-net`, `worth-sso`, `worth-jobs` and `worth-devtools` from WORTH
  (direct `worth-macros`, `worth-query-settle` and `worth-query-runtime`
  imports are forbidden by `tools/worth_app_guard/` and `tools/v2_guard_boundaries.py`).
  Import derives from the root of `worth_query_decl`. Its `lowering` and
  `__macro` modules are platform-only.
- `worth-query-runtime` is internal to `tools/host-runtime-callers.txt`
  (`worth-query-host`, `worth-query-open`, `worth-query-ops`).
- `courts/*` are tier-2 test crates. No core package may depend on one.
- `worth-net` uses the binary transport in `worth-http` with its HTTP feature disabled.
- The guard prints each package's current size and blast radius.

Before adding a type, place it at the lowest crate that owns its meaning.
Before deciding that some vocabulary does not exist, check that the crate
can actually see the dependency in its manifest.

## Hard laws (guard-enforced)

`python3 -B tools/v2_guard.py` fails the build on each of these:

| Law | Rule |
|---|---|
| Structural ownership | Counts of known dependencies in `tools/v2_guard_ownership.txt` may only shrink. Reviewers check lifecycle and scheduling decisions. See [ownership and removal](docs/primitives.md#ownership-and-removal). |
| Tests outside `src/` | No `#[test]` and no `cfg(test)` in `src/`. Tier-1 tests live in `tests/suite.rs` and `tests/suite/`. Test modules and functions are named for a behaviour, never `_r2`, `fix_468`, `misc` or `smoke`. |
| No test doors | No `*_for_test`, `*_for_tests` or `*_for_testing` items anywhere in non-test code. |
| No erasure | No `dyn Any` and no `std::any::Any` erasure. `dyn Trait` is allowed only for the sanctioned seams (`Media`, `NodeStore`, `Index`, `Producer`, `FactReader`, `ReadView`, `EffectDriver`, `KeyProvider`, `Clock`, `FreshAuthenticator`, `HttpAuthenticator`) and std's `Fn*`, `Error`, `Display`, `Debug`, `Read`, `Write` and `Iterator`. |
| Codecs | No `serde`, `Serialize` or `Deserialize` in packages 1–16. Only `worth-http` may use `serde_json` in production. |
| Transport | The engine stays free of `mio`, `httparse`, `rustls` and `aws-lc-rs`. All platform packages exclude Tokio, Hyper, h2, web frameworks and the ring provider, including transitive dependencies. |
| Determinism | No hash collections in any package. OS time (`SystemTime::now`, `Instant::now`, `thread::sleep`) appears only in the OS clock adapter, and OS randomness only in `LocalKmsProvider`. No global mutable state: no `static mut`, no lock or cell statics, no `lazy_static!`. |
| Curated public surface | Only the declaration root may expose `pub mod lowering` and hidden `pub mod __macro`. The declaration and open roots may expose only the pinned manual naming exports in `advanced_naming`. No glob `pub use`. Each crate root re-exports a deliberate list. Every `pub trait` is a sanctioned seam or is marked `// v2-guard: law-trait`. Every relational re-export has a Home or host caller or a recorded reason. Home exports are checked against the host. |
| Small signatures | A `pub fn` takes at most **6** generic parameters and at most **6** positional arguments. |
| One error per crate | Each core library has one public `Error` enum. `worth-home` re-exports the relational error. |
| Safety | Every crate root has `#![forbid(unsafe_code)]`. The one exemption is the store's OS synchronization file. |
| Lints | The root `Cargo.toml` denies `unwrap_used`, `expect_used`, `panic`, `as_conversions`, `indexing_slicing`, `wildcard_enum_match_arm` and the rest. Each crate inherits them with `[lints] workspace = true`, and no `allow` may silence one. |
| Module DAG | A crate's top-level modules may not form a cycle. |
| Doc-tests | Each `lib.rs` carries a caller doc-test. |
| Proofs | `proof-mirror:` line pins are banned. A proof is either inline (Verus) or checked by executable conformance vectors and traces (Lean, Quint). |
| Front doors | The host reads the spine only through `Core::open_view` and opens authenticated transactions only through `Core::open_tx`. Only `worth-authz` constructs a `DisclosedField`. |

`tools/v2_guard_selftest.py` plants a violation of each rule and requires the
guard to report it.

## Verification commands

Run the cheap source checks on every change:

```bash
python3 -B tools/v2_guard.py --blast-radius --table   # DAG, token laws, blast radius
python3 -B tools/v2_guard_selftest.py --check-anchors # every self-test anchor still exists
python3 -B tools/proof_scope.py --check               # proof tracks match the tree
python3 -B tools/proof_scope.py --diff origin/master  # proof tracks this change must run
cargo fmt --all --check
```

Then run focused tests for the crates you touched. Widen only as the change
requires:

```bash
cargo nextest run -p <crate>                      # Tier-1 suite of one crate
cargo test --doc -p <crate>
cargo clippy -p <crate> --all-targets -- -D warnings
```

For formal changes, run the tracks `proof_scope.py` selects, and follow
[skills/formal-verification](skills/formal-verification/SKILL.md):

```bash
python3 -B tools/verus/kernel_suite.py check --kernels <k>      # needs VERUS_BIN
python3 -B tools/verus/kernel_suite.py mutants --kernels <k>
python3 -B tools/lean/run_lean.py build proofs/lean/<p> --manifest proofs/lean/<p>/theorems.json
python3 -B proofs/lean/<p>/mutants.py
python3 -B proofs/quint/<track>/check_models.py                 # host, store, relational
```

These are milestone, release and nightly gates (CI runs them on `master`):
`cargo nextest run --workspace --exclude dst-court`,
`cargo test --workspace --doc`, and
`cargo test --release -p signal-perf-court -p dst-court`.

Always run Python with `python3 -B`. When working in a parallel checkout,
use an isolated `CARGO_TARGET_DIR`.

## Repository skills

| Skill | Use |
|---|---|
| [qa-loop](skills/qa-loop/SKILL.md) | Review and correct platform work against its governing spec |
| [qa-tests](skills/qa-tests/SKILL.md) | Test failures and test quality during production changes |
| [code-quality-qa](skills/code-quality-qa/SKILL.md) | Ownership, placement and naming; applied after behaviour and test QA |
| [test-suite-simplify](skills/test-suite-simplify/SKILL.md) | Reduce the cost or fragility of an existing suite |
| [spec-designer](skills/spec-designer/SKILL.md) | Design or revise phase-based specifications |
| [formal-verification](skills/formal-verification/SKILL.md) | Lean, Quint and Verus models, their conformance and CI |
| [crate-split](skills/crate-split/SKILL.md) | Plan, implement or review Rust crate splits and dependency cuts |
| `cad-*` | CAD kernel work: use cad-qa-loop and cad-qa-tests in place of the generic pair |

## Search and navigation

Scope searches to the narrowest relevant crate, directory or owner. Treat
truncated or overbroad search output as incomplete evidence.

## Destructive-action safety

- Do not exfiltrate private data.
- Do not perform destructive operations outside the scope the user
  authorized.
- Resolve and verify exact targets before deleting or replacing anything.
- Prefer recoverable deletion when practical.
