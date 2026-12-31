#!/usr/bin/env python3
"""Guard a downstream WORTH app: the platform's laws an app's own code can break.

Usage:
  python3 tools/worth_app_guard/check.py --root <dir> [--manifest <json>] [--diff <ref>]
                                         [--strict-advisories]
  python3 tools/worth_app_guard/check.py --selftest

Exit 0 when every error finding is within its ratchet; 1 on a violation, a
stale ratchet, or (with --strict-advisories) any advisory; 2 when the run
cannot be trusted: a missing root, nothing to scan, a bad manifest or git ref.
A full scan judges every ratchet; `--diff <ref>` judges only files that differ
from `ref` (or are untracked), so untouched files raise no stale ratchet.
See README.md beside this file.
"""
from __future__ import annotations

import argparse
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]  # tools/: v2_guard_* and this package

from worth_app_guard import policy, scan  # noqa: E402


def run(root: pathlib.Path, manifest: pathlib.Path | None, diff: str | None,
        strict_advisories: bool) -> tuple[int, str]:
    if not root.is_dir():
        return 2, f"error: --root {root} is not a directory"
    try:
        rules = scan.rule_modules()
        declared = (policy.load(manifest, set(rules), root) if manifest
                    else policy.Policy())
        app = scan.load_app(root, declared)
        changed = scan.changed_paths(root, diff) if diff else None
    except (policy.PolicyError, scan.ScanError) as e:
        return 2, f"error: {e}"
    report = scan.judge(app, rules, changed)
    return int(report.failed(strict_advisories)), scan.render(report, strict_advisories)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--root", type=pathlib.Path)
    parser.add_argument("--manifest", type=pathlib.Path)
    parser.add_argument("--diff", metavar="REF")
    parser.add_argument("--strict-advisories", action="store_true")
    parser.add_argument("--selftest", action="store_true")
    if len(argv) == 1 and not argv[0].startswith("-"):
        root = pathlib.Path(argv[0])
        parser.error(f"use --root {root.as_posix()} --manifest {(root / 'worth_app_guard.json').as_posix()}")
    args = parser.parse_args(argv)
    if args.selftest:
        from worth_app_guard import selftest
        return selftest.main()
    if args.root is None:
        parser.error("--root is required unless --selftest")
    code, text = run(args.root.resolve(), args.manifest, args.diff, args.strict_advisories)
    print(text, file=sys.stderr if code == 2 else sys.stdout)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
