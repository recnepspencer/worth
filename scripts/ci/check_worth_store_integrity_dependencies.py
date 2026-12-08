#!/usr/bin/env python3
"""Keep Store certification authority and volatile sync out of product builds."""

from __future__ import annotations

import pathlib
import sys
import tomllib


ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKSPACE = ROOT / "workspaces" / "worth-store"
CRATES = WORKSPACE / "crates"
# Each owner mints expected limits for other crates' tests behind its mint
# feature. Only dev-dependencies and test-only features may enable it: a
# production edge would let any crate mint an owner's limit. Runtime
# integrity's release-custody walk mint lives in physical-format behind its
# certification feature.
TEST_SUPPORT = "test-support"
LIMIT_OWNERS = {
    "worth-store": TEST_SUPPORT,
    "worth-store-physical-backend": TEST_SUPPORT,
    "worth-store-physical-format": "certification-test-authority",
    "worth-store-recovery-physics": TEST_SUPPORT,
}
# `volatile-sync-for-tests` skips the OS flush. Cargo unifies normal-dependency
# features across every member a build selects, so even a court or testkit that
# requests it from `[dependencies]` silences fsync in a whole-workspace build.
# Only dev-dependencies, resolved for test targets alone, may request it.
VOLATILE_SYNC = "volatile-sync-for-tests"


def certification_role(name: str) -> bool:
    """The canonical court/testkit roles enforced by boundary-check's graph rules."""
    return (name.startswith("worth-store-court-") or name == "worth-store-testkit"
            or name.startswith("worth-store-testkit-"))


def production_certification_edges(document: dict) -> list[str]:
    """A product may not obtain test authority through a court or testkit."""
    return [spec.get("package", name) if isinstance(spec, dict) else name
            for table in production_tables(document) for name, spec in table.items()
            if certification_role(spec.get("package", name) if isinstance(spec, dict) else name)]


def production_tables(document: dict) -> list[dict]:
    tables = [document.get(name, {}) for name in ("dependencies", "build-dependencies")]
    for target in document.get("target", {}).values():
        tables.extend(target.get(name, {}) for name in ("dependencies", "build-dependencies"))
    # Workspace-wide features reach every member that inherits the dependency.
    tables.append(document.get("workspace", {}).get("dependencies", {}))
    return tables


def production_test_support(document: dict) -> list[str]:
    """The limit owners whose mint feature a production edge enables."""
    enabled: list[str] = []
    for table in production_tables(document):
        for name, spec in table.items():
            if not isinstance(spec, dict):
                continue
            owner = spec.get("package", name)
            if owner in LIMIT_OWNERS and LIMIT_OWNERS[owner] in spec.get("features", []):
                enabled.append(owner)
    # A default feature is on in every production build.
    package = document.get("package", {}).get("name")
    for feature in document.get("features", {}).get("default", []):
        owner, _, enables = feature.rpartition("/")
        owner = owner.rstrip("?") or package
        if owner in LIMIT_OWNERS and enables == LIMIT_OWNERS[owner]:
            enabled.append(owner)
    return enabled


def production_volatile_sync(document: dict) -> list[str]:
    """The dependencies through which a non-test build enables volatile sync."""
    enabled = [spec.get("package", name)
               for table in production_tables(document) for name, spec in table.items()
               if isinstance(spec, dict) and VOLATILE_SYNC in spec.get("features", [])]
    package = document.get("package", {}).get("name")
    for feature in document.get("features", {}).get("default", []):
        owner, _, enables = feature.rpartition("/")
        if enables == VOLATILE_SYNC:
            enabled.append(owner.rstrip("?") or package)
    return enabled


def main() -> int:
    violations: list[str] = []
    manifests = [WORKSPACE / "Cargo.toml"]
    manifests.extend(sorted(CRATES.glob("*/Cargo.toml")))
    manifests.extend(sorted((WORKSPACE / "tools").glob("*/Cargo.toml")))
    for manifest in manifests:
        with manifest.open("rb") as source:
            document = tomllib.load(source)
        name = document.get("package", {}).get("name", "")
        for owner in production_volatile_sync(document):
            violations.append(
                f"{manifest.relative_to(ROOT)} enables {owner}'s {VOLATILE_SYNC} "
                "outside dev-dependencies"
            )
        if certification_role(name):
            continue
        for dependency in production_certification_edges(document):
            violations.append(
                f"{manifest.relative_to(ROOT)} reaches certification authority through {dependency}"
            )
        for owner in production_test_support(document):
            violations.append(
                f"{manifest.relative_to(ROOT)} enables {owner}'s {LIMIT_OWNERS[owner]} "
                "in a production build"
            )

    if violations:
        print("Store integrity dependency violations:", file=sys.stderr)
        for violation in violations:
            print(f"- {violation}", file=sys.stderr)
        return 1

    print(
        "Store production builds exclude certification authority and volatile sync."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
