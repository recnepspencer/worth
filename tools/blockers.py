#!/usr/bin/env python3
"""Append-only ledger of public WORTH review blockers, for meta-review pattern analysis.

Every entry records a blocker found in this repository (`repo` is always
"worth"); `check` refuses an entry from any other repository.

Usage:
  python tools/blockers.py add --slice "..." --found-by review-neon \\
      --class s8-disclosure --crate worth-query-host --commit-introduced abc1234 \\
      --commit-fixed def5678 --pr 1159 --round 2 --file crates/.../draft.rs:100 \\
      --summary "..." --explanation "..." --missed-by "..." [--prevention "..."]
  python tools/blockers.py tail [--n 20] [--repo worth] [--class s8-disclosure] [--summary]
  python tools/blockers.py check
"""

from __future__ import annotations

import argparse
import collections
import datetime as dt
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_LOG = ROOT / "blockers.jsonl"
REPO = "worth"

CLASSES = (
    "s8-disclosure",
    "missing-transition",
    "unsealed-plumbing",
    "refusal-state",
    "proxy-equality",
    "correctness",
    "perf-bound",
    "oracle-or-test",
    "formal-proof",
    "proof-gap",
    "concurrency",
    "durability",
    "liveness",
    "availability",
    "resource-bound",
    "authz-expiry",
    "security",
    "guard-bypass",
    "other",
)

FOUND_BY = (
    "review-astra",
    "review-neon",
    "review-claude",
    "review-opus",
    "review-codex",
    "ci-dst",
    "ci-tests",
    "ci-proofs",
    "human",
    "self",
)

SHA_RE = re.compile(r"^[0-9a-f]{7,40}$")


def utc_now() -> str:
    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def validate_entry(entry: dict) -> list[str]:
    errors: list[str] = []
    required_str = (
        "recorded_at",
        "repo",
        "slice",
        "found_by",
        "class",
        "crate",
        "commit_introduced",
        "summary",
        "explanation",
        "missed_by",
    )
    if entry.get("repo") != REPO:
        errors.append(f"repo must be '{REPO}', found {entry.get('repo')!r}")
    for key in required_str:
        val = entry.get(key)
        if not isinstance(val, str) or not val.strip():
            errors.append(f"missing or empty string field '{key}'")

    if entry.get("class") not in CLASSES:
        errors.append(f"invalid class '{entry.get('class')}' (expected one of {', '.join(CLASSES)})")
    if entry.get("found_by") not in FOUND_BY:
        errors.append(
            f"invalid found_by '{entry.get('found_by')}' (expected one of {', '.join(FOUND_BY)})"
        )

    for sha_key in ("commit_introduced", "commit_fixed"):
        val = entry.get(sha_key)
        if val is not None and (not isinstance(val, str) or not SHA_RE.match(val)):
            errors.append(f"invalid git sha for '{sha_key}': {val!r}")

    pr = entry.get("pr")
    if pr is not None and (not isinstance(pr, int) or pr <= 0):
        errors.append(f"invalid pr number: {pr!r}")

    rnd = entry.get("round")
    if rnd is not None and (not isinstance(rnd, int) or rnd <= 0):
        errors.append(f"invalid round number: {rnd!r}")

    files = entry.get("files")
    if not isinstance(files, list) or not files or not all(
        isinstance(f, str) and f.strip() for f in files
    ):
        errors.append("field 'files' must be a non-empty list of file[:line] strings")

    return errors


def load_entries(path: pathlib.Path) -> list[dict]:
    if not path.exists():
        return []
    entries: list[dict] = []
    with path.open("r", encoding="utf-8") as handle:
        for lineno, raw in enumerate(handle, start=1):
            line = raw.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError as exc:
                raise SystemExit(f"{path}:{lineno}: invalid JSON: {exc}") from exc
            if not isinstance(obj, dict):
                raise SystemExit(f"{path}:{lineno}: expected JSON object")
            entries.append(obj)
    return entries


def cmd_add(args: argparse.Namespace) -> int:
    if args.from_json:
        raw = sys.stdin.read() if args.from_json == "-" else args.from_json
        entry = json.loads(raw)
        entry.setdefault("recorded_at", utc_now())
    else:
        entry = {
            "recorded_at": args.recorded_at or utc_now(),
            "repo": args.repo,
            "pr": args.pr,
            "slice": args.slice,
            "round": args.round,
            "found_by": args.found_by,
            "class": args.blocker_class,
            "crate": args.crate,
            "commit_introduced": args.commit_introduced.lower(),
            "commit_fixed": args.commit_fixed.lower() if args.commit_fixed else None,
            "files": args.file or [],
            "summary": args.summary,
            "explanation": args.explanation,
            "missed_by": args.missed_by,
            "prevention": args.prevention,
        }

    errors = validate_entry(entry)
    if errors:
        for err in errors:
            print(f"error: {err}", file=sys.stderr)
        return 1

    log_path = pathlib.Path(args.log)
    line = json.dumps(entry, ensure_ascii=True, separators=(",", ":"))
    with log_path.open("a", encoding="utf-8", newline="\n") as handle:
        handle.write(line + "\n")
    print(f"Recorded blocker in {log_path} ({entry['class']} | {entry['crate']} | {entry['commit_introduced']})")
    return 0


def cmd_tail(args: argparse.Namespace) -> int:
    log_path = pathlib.Path(args.log)
    entries = load_entries(log_path)
    if args.repo:
        entries = [e for e in entries if e.get("repo") == args.repo]
    if args.blocker_class:
        entries = [e for e in entries if e.get("class") == args.blocker_class]
    if args.crate:
        entries = [e for e in entries if e.get("crate") == args.crate]
    if args.found_by:
        entries = [e for e in entries if e.get("found_by") == args.found_by]

    window = entries[-args.n :] if args.n > 0 else entries
    if args.raw:
        for entry in window:
            print(json.dumps(entry, ensure_ascii=True))
        return 0

    if args.summary:
        print(f"Showing summary for last {len(window)} of {len(entries)} matching blockers:")
        for label, field in (
            ("By class", "class"),
            ("By crate", "crate"),
            ("By found_by", "found_by"),
        ):
            counts = collections.Counter(e.get(field, "?") for e in window)
            print(f"\n{label}:")
            for key, count in counts.most_common():
                print(f"  {count:3d}  {key}")
        print()

    for idx, e in enumerate(window, start=1):
        pr_str = f" PR#{e['pr']}" if e.get("pr") else ""
        rnd_str = f" R{e['round']}" if e.get("round") else ""
        fix_str = f"->{e['commit_fixed']}" if e.get("commit_fixed") else ""
        print(
            f"[{idx:02d}] {e['recorded_at']} {e['repo']}{pr_str}{rnd_str} "
            f"[{e['class']}] ({e['found_by']}) {e['crate']} {e['commit_introduced']}{fix_str}"
        )
        print(f"     summary:    {e['summary']}")
        print(f"     files:      {', '.join(e['files'])}")
        print(f"     missed_by:  {e['missed_by']}")
        if e.get("prevention"):
            print(f"     prevention: {e['prevention']}")
    return 0


def cmd_check(args: argparse.Namespace) -> int:
    log_path = pathlib.Path(args.log)
    entries = load_entries(log_path)
    bad = 0
    for idx, entry in enumerate(entries, start=1):
        errs = validate_entry(entry)
        if errs:
            bad += 1
            for err in errs:
                print(f"{log_path}:{idx}: {err}", file=sys.stderr)
    if bad:
        return 1
    print(f"OK: {len(entries)} valid blockers in {log_path}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Manage blockers.jsonl for meta-review.")
    parser.add_argument("--log", default=str(DEFAULT_LOG), help="Path to blockers.jsonl")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_add = sub.add_parser("add", help="Append one validated blocker entry")
    p_add.add_argument("--from-json", help="JSON object string or '-' to read from stdin")
    p_add.add_argument("--recorded-at", help="Override UTC ISO-8601 timestamp")
    p_add.add_argument("--repo", default=REPO, help=f"Repository short name (default {REPO})")
    p_add.add_argument("--pr", type=int, help="PR number if open/merged")
    p_add.add_argument("--slice", help="Human-readable capability / slice name")
    p_add.add_argument("--round", type=int, help="Review round number (1, 2, ...)")
    p_add.add_argument("--found-by", choices=FOUND_BY, help="Detector that caught it")
    p_add.add_argument("--class", dest="blocker_class", choices=CLASSES, help="Defect class")
    p_add.add_argument("--crate", help="Owning crate or subsystem")
    p_add.add_argument("--commit-introduced", help="Commit SHA that contained the blocker")
    p_add.add_argument("--commit-fixed", help="Commit SHA that fixed the blocker")
    p_add.add_argument("--file", action="append", help="file[:line] (repeatable)")
    p_add.add_argument("--summary", help="One-line crisp description of the blocker")
    p_add.add_argument("--explanation", help="Root cause, concrete trigger, and consequence")
    p_add.add_argument("--missed-by", help="Why tests/proofs/earlier checks did not catch it")
    p_add.add_argument("--prevention", help="Structural guard or habit that prevents recurrence")
    p_add.set_defaults(func=cmd_add)

    p_tail = sub.add_parser("tail", help="Inspect last N blockers and optional pattern summary")
    p_tail.add_argument("--n", type=int, default=20, help="Number of recent entries (0 = all)")
    p_tail.add_argument("--repo", help="Filter by repo")
    p_tail.add_argument("--class", dest="blocker_class", choices=CLASSES, help="Filter by class")
    p_tail.add_argument("--crate", help="Filter by crate")
    p_tail.add_argument("--found-by", choices=FOUND_BY, help="Filter by detector")
    p_tail.add_argument("--summary", action="store_true", help="Print class/crate/detector counts")
    p_tail.add_argument("--raw", action="store_true", help="Emit raw JSONL lines")
    p_tail.set_defaults(func=cmd_tail)

    p_check = sub.add_parser("check", help="Validate every line in blockers.jsonl")
    p_check.set_defaults(func=cmd_check)
    return parser


def main() -> int:
    parser = build_parser()
    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
