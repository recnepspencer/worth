#!/usr/bin/env python3
"""Choke-point confinement gate and architectural X-ray for the WORTH v2 core.

Usage:
  python3 tools/choke_audit.py --check                  # hard gate; exit 1 on any error
  python3 tools/choke_audit.py --discover [--top N] [--json]   # advisory; always exit 0

`--check` enforces `tools/choke_audit/chokepoints.json` over the production
Rust of `crates/*/src` and, for workspace rules, packages, courts and tests
(comments, strings and `#[cfg(test)]` items never
count): each `confine` rule keeps a protected primitive inside the code
allowed to write it, and each `seal` keeps a choke point's visibility at most
its declared scope, so `rustc` itself proves nothing outside reaches it.
A stale manifest (an allow entry or sealed item that no longer matches) is an
error too.

`--discover` ranks advisory findings (default top 15 per analysis):
visibility-tightening candidates, host flattening (unwired engine
capability, dummy-constant arguments, constant-stub bodies), module-level
sink fan-in and deviant guard omissions. It never gates CI.

Both modes read source syntactically; neither resolves a call to its
target. A resolved cross-trait call graph is a rust-analyzer or dylint job.
Pure standard library; `tools/choke_audit/selftest.py` tests every rule.
"""

from __future__ import annotations

import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "choke_audit"))

import check  # noqa: E402
import discover  # noqa: E402
import workspace  # noqa: E402

ROOT = HERE.parent
MANIFEST = HERE / "choke_audit" / "chokepoints.json"


def usage(message: str) -> int:
    print(f"choke_audit: {message}\n{__doc__.split('`--check` enforces')[0].strip()}", file=sys.stderr)
    return 2


def main(argv: list[str]) -> int:
    modes = [a for a in argv if a in ("--check", "--discover")]
    if len(modes) != 1:
        return usage("pass exactly one of --check or --discover")
    top, as_json, rest = 15, False, [a for a in argv if a not in modes]
    while rest:
        arg = rest.pop(0)
        if arg == "--json" and modes[0] == "--discover":
            as_json = True
        elif arg == "--top" and modes[0] == "--discover" and rest and rest[0].isdigit():
            top = int(rest.pop(0))
        else:
            return usage(f"unexpected argument {arg!r}")
    ws = workspace.load(ROOT)
    if modes[0] == "--discover":
        print(discover.render(discover.run(ws), top, as_json))
        return 0
    manifest = check.load_manifest(MANIFEST)
    check.include_consumers(ws, manifest)
    errors = check.run(ws, manifest)
    for line in errors:
        print(f"error: {line}")
    print(f"choke_audit: {len(ws.units)} files, {len(manifest['confine'])} confinement rules, "
          f"{len(manifest['seals'])} seals, {len(errors)} errors")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
