# WORTH app guard

Checks a downstream app built on Public WORTH for the platform laws its own
code can break. Python 3.11+, standard library only. Two layers, each covering
what the other cannot:

- **`check.py`**, a syntactic scan of the app's Rust and Cargo manifests. It
  reads comments (justifications), Cargo package identity and struct shapes.
- **`tools/clippy-worth-app.toml`**, a `disallowed-methods` policy that
  `rustc` resolves. Clippy follows every `use .. as` rename, re-export and
  macro expansion. The scan cannot.

## Running

```sh
python3 tools/worth_app_guard/check.py --root <app> [--manifest <json>] [--diff <ref>] [--strict-advisories]
python3 -B tools/worth_app_guard/check.py --root packages/worth-review-pkg --manifest packages/worth-review-pkg/worth_app_guard.json
python3 tools/worth_app_guard/check.py --selftest
python3 tools/worth_app_guard/clippy_control.py [--target-dir DIR]
```

| Exit | Meaning |
|---|---|
| 0 | Every error finding is within its ratchet. Advisories are printed but do not fail. |
| 1 | A violation, a stale ratchet, or, with `--strict-advisories`, any advisory. |
| 2 | The run cannot be trusted: no such root, nothing to scan, an unreadable file, a bad manifest or git ref. |

A full scan judges every ratchet. A ratchet that pins more than remain is
stale and fails with the exact lower count. `--diff <ref>` judges only files
that differ from `ref` or are untracked, so an untouched file raises no stale
ratchet. Use it on a branch, and a full scan before landing.

The scan skips `tests/` directories, `#[cfg(test)]` items, the blocks
`#![cfg(test)]` opens, the modules `#[cfg(test)] mod name;` loads, `target/`
and hidden directories. Comments and literal contents are blanked before
matching. Rules that read justification comments read the raw text at the
same offsets.

## Rules

A rule module exports `check(app)` under its filename with underscores
converted to hyphens. Modules such as `rules/merge_doors.py` can instead
export a `RULES` mapping of names to checks. Each rule has its own
`cases/<name>.py` fixture file. The self-test requires at least two
positive and two negative cases per rule.

| Rule | Severity | Refuses |
|---|---|---|
| `facade-only` | error | Cargo dependencies (`[workspace.dependencies]`, `package =` aliases and `target.'..'` tables resolved) on a `worth-*` package other than a userland facade (`v2_guard_rules.USERLAND_FACADE`) or the app's own code, which is a `path` dependency inside the root. A git, registry or outside path dependency is never exempt, even if a local crate has the same name. Rust paths are checked against the dependencies of the file's own package. Import derives from `worth_query_decl`. Direct `worth-macros` dependencies and imports of `worth_query_decl::lowering` or `worth_query_decl::__macro` are rejected. |
| `memo-smuggle` | error | Ignoring the recipe arguments to probe with `Err(Error::NotExecuted { .. })` or put a bare precomputed value with `Ok(mass)`. Compute inside the callback. |
| | advisory | An installed `recipe` closure mentions an outer `pin`, `snapshot`, `session` or `home`. Use `Confined::ask` for child readings. The scan checks common inline forms by name and cannot resolve aliases or local shadowing. |
| `conflict-ladder` | error | Comparing a field conflict's `.row` or `.field` to a string or `ROW_NAME`, or calling `choose_field`. Use `conflict.matches_field(Task::DUE_DATE)` for typed dispatch. |
| `landing-door` | error | Calls to `ref_transaction`, `merge_branch`, `land`, `.merge(...)` or `RefTransaction::merge` outside the exact Rust files listed in the manifest's `landing_doors` array. The default is empty. |
| `raw-scope` | error | `ScopeKey::__from_raw_storage` in application code |
| `unbounded-compute` | error | `ExecutionBudget::new(None, ..)`, `::UNLIMITED`, `::default()`, `CancellationToken::never()` / `::default()`, a `compute_job` run never calling `.work()`, `.check_stop` or `.charge`, directly or through a function in the same file |
| `shadow-authority` | error | outside `composition_root`, a struct keeping `Arc`/`Weak` of a `Home` beside a `PinnedSnapshot` or `Session`, or an `impl Deref` targeting one |
| `unclassed-ref` | advisory | an `EntityRef<..>` field without a link, weak reason or class owner |
| `action-breadth` | advisory | a writes list naming at least eight distinct rows |
| `manual-codec` | error | a hand-written `impl` of `WorthBinaryValue` or `FieldType`, renamed or qualified (its `FINGERPRINT` could delegate another type's); bounds by either trait and reading a derived fingerprint stay free |
| `macro-private` | error | any identifier beginning `__private`, `__derived` or `__Derived` (`TypeFingerprint::__derived_new`, `__DerivedFieldMarker`) anywhere in app source, `#[cfg(test)]` items included |
| `clippy-policy` | error | with `clippy_toml` declared: a declared file Clippy never discovers (it must be `clippy.toml` or `.clippy.toml` beside the root's workspace `Cargo.toml`), a package that discovers no config under the root, a config under the root that lacks a policy path, or a workspace or package that does not deny `clippy::disallowed_methods` |
| `raw-entity-string` | error | a direct `BoundedString<N>` (or `Option<BoundedString<N>>`) field on a `#[derive(WorthEntity)]` struct; use `Label<N>` for human prose or `#[derive(WorthScalar)]` for validated domain strings |
| `draft-in-fn` | error | `Draft` appearing inside any `Fn`, `FnMut`, `FnOnce`, or `fn(...)` function-pointer type |
| `act-outer-pin` | advisory | an outer `pin` identifier referenced inside a `.act(` / `.act_checked(` call |

The names `ScopeKey`, `ExecutionBudget`, `CancellationToken`,
`Arc`, `Weak`, `Home`, `PinnedSnapshot`, `Session`, `EntityRef`,
`WorthEntity`, `WorthRelation`, `WorthBinaryValue` and `FieldType` are followed through
`use .. as` renames and `type` aliases (`names.py`). A binding applies only where it is in scope: inside the block
that writes it or, when written at a file's top level, in that file and
wherever another file imports it.

`#[cfg(test)]` removes only the item, field, variant or statement it marks.
An inner `#![cfg(test)]` removes only its enclosing block, or the whole file
when it is written at the file's top level.

## Manifest

```json
{
  "composition_root": "src/app",
  "clippy_toml": "clippy.toml",
  "ratchets": []
}
```

Paths are relative to `--root`. Every key is optional. An unknown key, or
any malformed value (`ratchets` not a list, a ratchet without exactly
`rule`, `path`, `count` and `reason`, an unknown rule, a count that is not a
positive integer, a blank reason), refuses the run with exit 2, before
`--diff` narrows anything. A ratchet pins the exact error count of one rule in one
file. It never covers an advisory, so a ratchet on an advisory-only finding
is stale.

## Installing the Clippy policy

1. Copy every entry of `tools/clippy-worth-app.toml` into the
   `disallowed-methods` array of the workspace-root `clippy.toml`, next to
   the app's own entries. Clippy reads only the nearest config file, so
   compose the entries rather than pointing at the file. Do not add another
   `clippy.toml` inside a member: it would shadow the workspace's.
2. Deny the lint in the workspace and inherit it in every member:

   ```toml
   # Cargo.toml (workspace root)
   [workspace.lints.clippy]
   disallowed_methods = "deny"

   # each member's Cargo.toml
   [lints]
   workspace = true
   ```

3. Use `ScopeKey::DEFAULT`, `ScopeKey::named` or `ScopeKey::derived`.
   Clippy and the scan both refuse the platform storage constructor.
4. Declare `"clippy_toml": "clippy.toml"` in the guard manifest. From then
   on `clippy-policy` refuses a dropped path, a nested config that shadows
   the workspace one, and a member that stops inheriting the lint.
5. Keep the pin: re-copy the entries when this file changes.
   `clippy_control.py` proves against this checkout that every path
   resolves, follows a rename such as
   `use worth_query_decl::ScopeKey as Sk; Sk::__from_raw_storage(1)`, and leaves lawful
   calls alone.

`ExecutionBudget::new`, `Work::new`, `CancellationToken::never` and
closure-based memo calls no longer exist in the facades, so `rustc` refuses them and the
policy does not list them.
