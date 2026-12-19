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

The scan skips `tests/` directories, `#[cfg(test)]` items and
`#![cfg(test)]` files, the modules `#[cfg(test)] mod name;` loads, `target/`
and hidden directories. Comments and literal contents are blanked before
matching. Rules that read justification comments read the raw text at the
same offsets.

## Rules

Each rule is `rules/<name>.py` (rule `name` with `_` as `-`), exporting
`check(app)`. Its fixtures are `cases/<name>.py` with at least two positive
and two negative cases, which `--selftest` enforces. A new rule is a new
pair of files. No registry needs editing.

| Rule | Severity | Refuses |
|---|---|---|
| `facade-only` | error | Cargo dependencies (`[workspace.dependencies]`, `package =` aliases and `target.'..'` tables resolved) and Rust paths that name a `worth-*` crate other than the userland facades (`v2_guard_rules.USERLAND_FACADE`) or the app's own local packages |
| `whole-table-reading` | error | `.rows(..)` chained onto `Reading::of` / `Reading::whole_tables` |
| | advisory | a whole-table `Reading` without `// worth-whole-table: <reason>` on its line or the line above |
| `raw-scope` | error | `ScopeKey::new` outside the manifest's `scopes_module` |
| `unbounded-compute` | error | `ExecutionBudget::new(None, ..)`, `::UNLIMITED`, `::default()`, `CancellationToken::never()` / `::default()`, a `compute_job` run never calling `.work()`, `.check_stop` or `.charge`, directly or through a function in the same file |
| `shadow-authority` | error | outside `composition_root`, a struct keeping `Arc`/`Weak` of a `Home` beside a `PinnedSnapshot` or `Session`, or an `impl Deref` targeting one |
| `unclassed-ref` | advisory | a `#[derive(WorthSchema)]` struct with an `EntityRef<..>` field and no `disclosed_with`. `#[worth(independent_disclosure)]` silences it and is never required. |
| `macro-private` | error | `__private` / `__derived` anywhere in app source, `#[cfg(test)]` items included |
| `clippy-policy` | error | with `clippy_toml` declared: a Clippy config under the root that lacks a policy path, or a workspace or package that does not deny `clippy::disallowed_methods` |

The type names `Reading`, `ScopeKey`, `ExecutionBudget`, `CancellationToken`,
`Home`, `PinnedSnapshot`, `Session`, `EntityRef` and `WorthSchema` are followed
through `use .. as` renames and `type` aliases anywhere in the app.

## Manifest

```json
{
  "scopes_module": "src/scopes.rs",
  "composition_root": "src/app",
  "clippy_toml": "clippy.toml",
  "ratchets": [
    {"rule": "raw-scope", "path": "src/program.rs", "count": 2, "reason": "Migrated in Phase 6"}
  ]
}
```

Paths are relative to `--root`. Every key is optional, and an unknown key
refuses the run. A ratchet pins the exact error count of one rule in one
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

3. Clippy refuses `ScopeKey::new` everywhere, including the declared
   scopes module. Mark that module's mints
   `#[expect(clippy::disallowed_methods, reason = "the app's scopes module")]`.
   The scan's `raw-scope` rule still confines them to that file.
4. Declare `"clippy_toml": "clippy.toml"` in the guard manifest. From then
   on `clippy-policy` refuses a dropped path, a nested config that shadows
   the workspace one, and a member that stops inheriting the lint.
5. Keep the pin: re-copy the entries when this file changes.
   `clippy_control.py` proves against this checkout that every path
   resolves, follows a rename such as
   `use worth_exec::CancellationToken as Ct; Ct::never()`, and leaves lawful
   calls alone.
