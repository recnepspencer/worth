#!/usr/bin/env python3
"""Enforce Worth Store's physical-owner -> courtroom-support direction."""

from __future__ import annotations

import pathlib
import sys
import tomllib


ROOT = pathlib.Path(__file__).resolve().parents[2]
STORE = ROOT / "workspaces" / "worth-store"
CRATES = STORE / "crates"

PHYSICAL_OWNERS = {
    "worth-store-physical-backend",
    "worth-store-physical-format",
    "worth-store-physical-integrity",
    "worth-store-recovery-physics",
    "worth-store-wal",
}
UPWARD_CRATES = {
    "worth-store-test-support",
}


def manifest(path: pathlib.Path) -> dict:
    with path.open("rb") as source:
        return tomllib.load(source)


def production_dependencies(document: dict) -> set[str]:
    names: set[str] = set()
    for table_name in ("dependencies", "build-dependencies"):
        names.update(document.get(table_name, {}))
    for target in document.get("target", {}).values():
        for table_name in ("dependencies", "build-dependencies"):
            names.update(target.get(table_name, {}))
    return names


def main() -> int:
    violations: list[str] = []
    crate_dependencies: dict[str, set[str]] = {}

    for path in sorted(CRATES.glob("*/Cargo.toml")):
        document = manifest(path)
        name = document.get("package", {}).get("name")
        if name:
            crate_dependencies[name] = production_dependencies(document)

    for owner in sorted(PHYSICAL_OWNERS):
        if owner not in crate_dependencies:
            # A renamed or moved owner must move this guard with it, never silently escape it.
            violations.append(f"physical owner {owner} is missing from the Store workspace")
            continue
        forbidden = crate_dependencies[owner] & UPWARD_CRATES
        for dependency in sorted(forbidden):
            violations.append(f"{owner} must not depend on {dependency}")

    if violations:
        print("Phase 34 dependency-direction violations:", file=sys.stderr)
        for violation in violations:
            print(f"- {violation}", file=sys.stderr)
        return 1

    print(f"Phase 34 dependency direction verified across {len(crate_dependencies)} crates.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
