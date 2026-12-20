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
| `facade-only` | error | Cargo dependencies (`[workspace.dependencies]`, `package =` aliases and `target.'..'` tables resolved) on a `worth-*` package other than a userland facade (`v2_guard_rules.USERLAND_FACADE`) or the app's own code, which is a `path` dependency inside the root. A git, registry or outside path dependency is never exempt, even if a local crate has the same name. Rust paths are checked against the dependencies of the file's own package. |
| `whole-table-reading` | error | `.rows(..)` anywhere in the builder chain of `Reading::of` / `Reading::whole_tables` (`Reading::of(..).seed(..).rows(..)`) |
| | advisory | a whole-table `Reading` without `// worth-whole-table: <reason>` on its line or the line above |
| `conflict-ladder` | error | Comparing a field conflict's `.row` or `.field` to a string or `ROW_NAME`, or calling `choose_field`. Use `conflict.is(Task::DUE_DATE)` for typed dispatch. |
| `landing-door` | error | Calls to `ref_transaction`, `merge_branch`, `try_land`, `.merge(...)` or `RefTransaction::merge` outside the exact Rust files listed in the manifest's `landing_doors` array. The default is empty. |
| `raw-scope` | error | `ScopeKey::new` outside the manifest's `scopes_module` |
| `unbounded-compute` | error | `ExecutionBudget::new(None, ..)`, `::UNLIMITED`, `::default()`, `CancellationToken::never()` / `::default()`, a `compute_job` run never calling `.work()`, `.check_stop` or `.charge`, directly or through a function in the same file |
| `shadow-authority` | error | outside `composition_root`, a struct keeping `Arc`/`Weak` of a `Home` beside a `PinnedSnapshot` or `Session`, or an `impl Deref` targeting one |
| `unclassed-ref` | advisory | a `#[derive(WorthSchema)]` struct with an `EntityRef<..>` field and no `disclosed_with` |
| `manual-codec` | error | an `impl` of `WorthBinaryValue` or `FieldType` (its header read with delimiters balanced, a shift such as `[u8; 1 << 2]` no angle bracket); a `FINGERPRINT` or `IDENTITY` constant (a `const` item, in a macro call or block too, never a const generic parameter), or a `const`, `static` or `fn` whose declared type holds a `TypeFingerprint` anywhere (`(u8, Fp)`, `Option<(u8, Fp)>`, `[Fp; 2]`; a fingerprint delegated to another type), a `fn`'s declared type being its own return type up to its body, `;` or `where`, and a callback signature inside it (`impl Fn(Fp) -> u8`, `impl r#Fn() -> Fp`), a callback parameter, a bound or a `fn` type staying free, absolute paths and raw names (`r#Fp`, `as r#Fp`, `as r#where`, never read as the keyword) included; in a file naming `ColumnWriter`, `ColumnReader` or `InlineBytes`, a serde byte format (`bincode::`, `postcard::`, `serde_json::`, ..) or a `Serialize`/`Deserialize` derive, renames and grouped renames followed |
| `macro-private` | error | any identifier beginning `__private`, `__derived` or `__Derived` (`TypeFingerprint::__derived_new`, `__DerivedFieldMarker`), raw (`r#..`) or not, anywhere in app source, `#[cfg(test)]` items included |
| `clippy-policy` | error | with `clippy_toml` declared: a declared file Clippy never discovers (it must be `clippy.toml` or `.clippy.toml` beside the root's workspace `Cargo.toml`), a package that discovers no config under the root, a config under the root that lacks a policy path, or a workspace or package that does not deny `clippy::disallowed_methods` |

The names `Reading`, `ScopeKey`, `ExecutionBudget`, `CancellationToken`,
`Arc`, `Weak`, `Home`, `PinnedSnapshot`, `Session`, `EntityRef`,
`WorthSchema`, `WorthBinaryValue`, `FieldType`, `TypeFingerprint`,
`ColumnWriter`, `ColumnReader`, `InlineBytes`, `Serialize`, `Deserialize`
and the serde format crates are followed through `use .. as` renames (a grouped
`X::{self as Y}` included) and `type` aliases, raw, spaced or parenthesized
(`type r#Y = (( :: a :: X ));`) (`names.py`); a name bound raw as a keyword (`as r#impl`) is named only raw. A binding applies only where it is in scope: inside the block
that writes it or, when written at a file's top level, in that file and
wherever another file imports it.

`#[cfg(test)]` removes only the item, field, variant or statement it marks.
An inner `#![cfg(test)]` removes only its enclosing block, or the whole file
when it is written at the file's top level.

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
   `use worth_query_host::ScopeKey as Sk; Sk::new(1)`, and leaves lawful
   calls alone.

`ExecutionBudget::new`, `Work::new`, `CancellationToken::never` and
`Reading::of` no longer exist in the facades, so `rustc` refuses them and the
policy does not list them.
