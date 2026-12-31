#!/usr/bin/env python3
"""Negative control for tools/clippy-worth-app.toml: real `cargo clippy` runs.

Builds a throwaway app crate against this checkout's facades, with the
policy as its clippy.toml and `disallowed_methods = "deny"`, three times:

  lawful    calls neighbouring, allowed methods, and
            names a scope -> clippy passes
  aliased   each policy path, called through a `use .. as` rename
            (`use worth_query_decl::ScopeKey as Sk; Sk::__from_raw_storage(1)`)
                                                     -> fails once per policy path
  every     each policy path, called through the facade re-exports
                                                     -> fails once per policy path

The last proves every path resolves: Clippy skips a path it cannot resolve,
so a stale one would leave its call unreported.

  python3 tools/worth_app_guard/clippy_control.py [--target-dir DIR]

Exit 0 when all three behave so. The first run checks worth-query-host and
its dependencies (a few minutes cold); later runs reuse --target-dir.
"""
from __future__ import annotations

import argparse
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import tomllib

REPO = pathlib.Path(__file__).resolve().parents[2]
POLICY = REPO / "tools" / "clippy-worth-app.toml"
LINT = "clippy::disallowed_methods"

CARGO = f"""[package]
name = "worth-app-clippy-control"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
worth-query-decl = {{ path = "{(REPO / 'crates/worth-query-decl').as_posix()}" }}
worth-query-host = {{ path = "{(REPO / 'crates/worth-query-host').as_posix()}" }}
worth-query-ops = {{ path = "{(REPO / 'crates/worth-query-ops').as_posix()}" }}

[lints.clippy]
disallowed_methods = "deny"

[workspace]
"""

LAWFUL = """use std::num::NonZeroU64;
use worth_query_decl::{EntityId, ScopeKey};
use worth_query_host::ExecutionBudget;
use worth_query_ops::CancellationSource;

pub fn orders() -> ScopeKey { ScopeKey::named("orders") }

pub fn lawful(rows: &[EntityId]) -> (Option<u64>, bool, usize) {
    let budget = ExecutionBudget::bounded(NonZeroU64::MIN, NonZeroU64::MIN).work_units();
    let token = CancellationSource::new().token();
    let worker = std::thread::current();
    (budget, token.is_cancelled(), std::mem::size_of_val(&(rows, worker)))
}
"""

# One call per policy path, in policy order, each under a rename.
ALIASED = """use std::thread::{spawn as sp, Builder as Spawner};
use worth_query_decl::lowering::{PersistentNameId as NameId, TableId as Tbl};
use worth_query_decl::{EntityId as Eid, ScopeKey as Sk};

pub fn aliased() {
    let _ = Sk::__from_raw_storage(1);
    let e = Eid::new(Tbl::new(1), 2, 3);
    let bytes = e.to_le_bytes();
    let _ = Eid::from_le_bytes(bytes);
    let n = NameId::from_bytes([0; 32]);
    let _ = n.to_bytes();
    let _ = sp(|| ()).join();
    let _ = Spawner::new().spawn(|| ()).map(std::thread::JoinHandle::join);
}
"""

# One call per policy path, in policy order, through the facade where it re-exports.
EVERY = """use worth_query_decl::lowering::{PersistentNameId, TableId};
use worth_query_decl::{EntityId, ScopeKey};

pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);

pub fn every() {
    let e = EntityId::new(TableId::new(1), 2, 3);
    let bytes = e.to_le_bytes();
    let _ = EntityId::from_le_bytes(bytes);
    let n = PersistentNameId::from_bytes([0; 32]);
    let _ = n.to_bytes();
    let _ = std::thread::spawn(|| ()).join();
    let _ = std::thread::Builder::new().spawn(|| ()).map(std::thread::JoinHandle::join);
}
"""


def clippy(crate: pathlib.Path, src: str, target: pathlib.Path) -> tuple[int, list[str], str]:
    """Clippy's exit code, the `disallowed_methods` diagnostics it raised, and its log."""
    (crate / "src" / "lib.rs").write_text(src)
    run = subprocess.run(
        ["cargo", "clippy", "--quiet", "--target-dir", str(target), "--message-format", "json"],
        cwd=crate, capture_output=True, text=True)
    hits, log = [], [run.stderr.strip()]
    for line in run.stdout.splitlines():
        message = json.loads(line).get("message") if line.startswith("{") else None
        if message:
            log.append(message["rendered"].strip())
            if (message.get("code") or {}).get("code") == LINT and message["level"] == "error":
                hits.append(message["message"])
    return run.returncode, hits, "\n".join(filter(None, log))


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--target-dir", type=pathlib.Path)
    args = parser.parse_args(argv)
    paths = [e["path"] for e in tomllib.loads(POLICY.read_text())["disallowed-methods"]]
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        crate = pathlib.Path(tmp) / "control"
        (crate / "src").mkdir(parents=True)
        (crate / "Cargo.toml").write_text(CARGO)
        shutil.copy(REPO / "Cargo.lock", crate / "Cargo.lock")
        shutil.copy(POLICY, crate / "clippy.toml")
        shutil.copy(REPO / "rust-toolchain.toml", crate / "rust-toolchain.toml")
        target = args.target_dir or pathlib.Path(tmp) / "target"
        for name, src, want in (("lawful", LAWFUL, 0), ("aliased", ALIASED, len(paths)), ("every", EVERY, len(paths))):
            code, hits, log = clippy(crate, src, target)
            print(f"== {name}: exit {code}, {len(hits)} `{LINT}` errors\n{log}\n")
            if want == 0 and (code != 0 or hits):
                failures.append(f"{name}: clippy failed on lawful code")
            elif want and (code == 0 or len(hits) != want):
                failures.append(f"{name}: expected {want} `{LINT}` errors and a failing exit, "
                                f"got {len(hits)} and exit {code}")
    for failure in failures:
        print(f"FAIL {failure}")
    print("clippy control: " + ("FAILED" if failures else "OK"))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
