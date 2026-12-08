"""Reject growth in ordinary WORTH escape calls against the PR base."""

import argparse
from collections import Counter
from pathlib import Path
import re
import subprocess
import tomllib


ROOT = Path(__file__).resolve().parents[2]
PACKAGE_ROOTS = ("crates", "workspaces/worth-query/crates", "workspaces/worth-query-bank-world/crates")
PRODUCTION_SOURCE = [f":(glob){directory}/*/src/**/*.rs" for directory in PACKAGE_ROOTS]
# Count the application oracle on both sides of its move into Query.
PRODUCTION_SOURCE.append(":(glob)workspaces/worth-store/crates/worth-store-testkit-application-oracle/src/**/*.rs")
STANDARD_CLOCK_METHODS = {
    "std::time::SystemTime::now", "std::time::Instant::now", "std::time::Instant::elapsed",
}
CLOCK_METHODS = STANDARD_CLOCK_METHODS | {"jiff::Zoned::now", "chrono::Utc::now"}
ESCAPES = {
    "raw scoped request": (r"\.\s*request\s*\(\s*&", "use the Session action or its scoped handle"),
    "raw primary graph": (r"\.\s*primary_graph\s*\(", "use the Home or Session capability"),
    "field selection by string": (r"\bFieldSelection\b[^;=()]*::\s*at\s*\(", "use a typed field selector"),
    "discarded auth or inspection error": (r"\.\s*map_err\s*\(\s*\|\s*_\s*\|", "preserve the typed denial cause"),
    "ambient clock": (r"\b(?:SystemTime|Instant|Zoned|Utc)\s*::\s*now\b", "use the installed clock"),
}


def count_escapes(revision):
    # Filter in Git to avoid materializing both trees. Rust's resolved-path
    # Clippy lint covers clock aliases and line breaks in addition to this census.
    pattern = "|".join(f"(?:{pattern})" for pattern, _ in ESCAPES.values())
    command = ["git", "grep", "-I", "-P", "-n", "-z", pattern, revision,
               "--", *PRODUCTION_SOURCE]
    result = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=False)
    if result.returncode not in (0, 1):
        result.check_returncode()
    counts = Counter()
    for row in result.stdout.decode("utf-8").split("\n"):
        if not row:
            continue
        path, _, line = row.split("\0", 2)
        if line.lstrip().startswith(("//", "*")):
            continue
        for name, (pattern, _) in ESCAPES.items():
            if name == "discarded auth or inspection error" and not re.search(
                r"(?:authorization|inspection)[_/\.]", path
            ):
                continue
            counts[name] += len(re.findall(pattern, line))
    return counts


def clock_configuration_failures():
    root = ROOT / "clippy.toml"
    configs = {root, ROOT / "crates/clippy.toml", ROOT / "workspaces/clippy.toml"}
    for directory in PACKAGE_ROOTS:
        configs.update((ROOT / directory).rglob("clippy.toml"))
        configs.update((ROOT / directory).rglob(".clippy.toml"))
    for config in sorted(configs):
        methods = tomllib.loads(config.read_text(encoding="utf-8")).get("disallowed-methods", [])
        required = STANDARD_CLOCK_METHODS if config == root else CLOCK_METHODS
        missing = required - {entry if isinstance(entry, str) else entry["path"] for entry in methods}
        if missing:
            yield f"{config.relative_to(ROOT)} is missing {', '.join(sorted(missing))}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base")
    parser.add_argument("head", nargs="?", default="HEAD")
    args = parser.parse_args()
    base = subprocess.check_output(
        ["git", "merge-base", args.base, args.head], cwd=ROOT, text=True
    ).strip()
    previous, current = count_escapes(base), count_escapes(args.head)
    failures = list(clock_configuration_failures())
    for name, (_, guidance) in ESCAPES.items():
        print(f"{name}: {previous[name]} -> {current[name]}")
        if current[name] > previous[name]:
            failures.append(f"{name} increased. {guidance.capitalize()}.")
    for failure in failures:
        print(f"FAIL: {failure}")
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
