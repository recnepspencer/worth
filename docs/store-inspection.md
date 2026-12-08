# Inspect a Store directory

Use `worth-devtools store` on a closed Store Format v1 directory. The commands
open media read-only, refuse symbolic links at the Store directory entry or
inside it, refuse multiply linked files, and report a typed refusal for retired
Store formats. Paths leading to the Store directory and to an external
verification cursor resolve normally. The cursor file itself must also be a
regular file with one link.

```text
worth-devtools store inspect <DIR> [--json]
worth-devtools store verify <DIR> [--resume <CURSOR_FILE>] [--max-memory-mb <MB>] [--json]
worth-devtools store blobs <DIR> [--namespace <SCOPE_DIGEST>] [--prefix <OBJECT_HEX>] [--verify-chunks] [--json]
worth-devtools store recover <DIR> --dry-run [--json]
worth-devtools store scrub <DIR> [--json] [--max-bytes-per-step BYTES]
```

| Command | Result |
| --- | --- |
| `inspect` | The published root, root selectors, selected record count, WAL frame inventory, and committed blob catalog totals. |
| `verify` | Seals and references for the selected record trees, extent ranges, record payloads, sealed WAL frames, and committed blobs. Verification uses a 64 MiB working-memory budget by default. |
| `blobs` | Committed blob generations and logical sizes. `--namespace` takes a 64-digit scope digest and `--prefix` takes up to 32 hexadecimal digits of the object identifier. `--verify-chunks` also checks the selected chunk tree and logical digest. |
| `recover --dry-run` | The published root and the sealed WAL prefix, including any incomplete final frame. The command reports zero bytes written. |

| `scrub` | Bounded, resumable passes over selected physical record data and WAL. The default read ceiling is 4 MiB per step. |

With `scrub --json`, each line is a version 3 step report. Check `findings` for
artifact identities, byte ranges and typed outcomes. The last line has
`complete: true`. Exit codes are `0` for a clean pass, `1` when findings were
reported, and `2` when an input, media or output error stopped the run.

Build either entry point from the repository root.

```sh
cargo build --locked --manifest-path workspaces/worth-devtools/Cargo.toml -p worth-devtools
cargo build --locked --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-inspect
```

The standalone `worth-store-inspect` binary supports `inspect`, `verify`,
`blobs` and `recover` starting with the command name. The library entry point is `StoreInspection::open`.

With `--json`, each line is one `store.physical.integrity-observation` event.
A verification emits `progress` events and finishes with `verified` or `refused`.
Save the JSON output in a file outside the Store directory and pass it to
`verify --resume`. The cursor binds to the observed directory and selected
root. The resumed run rechecks preceding records and resumes progress output
past the saved position. Media changes can invalidate a cursor.

The process exits with status `0` on success, `1` on an inspection refusal,
and `2` for invalid command arguments.
