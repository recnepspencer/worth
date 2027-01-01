#!/usr/bin/env python3
"""Enforce the WORTH v2 core shape: package DAG and banned tokens.

Usage:
  python3 tools/v2_guard.py            # check; exit 1 on any error
  python3 tools/v2_guard.py --table    # also print the prod LOC table as Markdown
  python3 tools/v2_guard.py --blast-radius  # also print rebuild blast radius and critical path

Blast LOC of a package is its prod LOC plus that of every package depending on
it, transitively, through the dependencies its Cargo.toml actually declares:
the code an edit to it can force to rebuild. The critical path is the deepest
chain of dependencies, measured in packages and in prod LOC.

Core packages live in crates/<name>. Tier-2 courts live in courts/ and are
outside the core; no core package may depend on one. Token rules run on source
with comments and string literals blanked, so prose may name what code may not
use. Markers are ordinary comments directly above the item they excuse:

  // v2-guard: plain-data   a pub struct whose pub fields are its whole contract
  // v2-guard: law-trait    a pub trait that states a type law (codec, monoid,
                            type-state), not a seam an environment implements

Manifest rules resolve each dependency to its real package name (`package =`
in the entry or in the inherited workspace entry), so an alias such as
`store = { package = "worth-store", .. }` is checked as worth-store.

Rules over every crates/*/src/** file, beside the per-package ones:
  - hash collections (HashMap, HashSet, hash_map, hash_set, hashbrown,
    RandomState) are banned in every package, not only in deterministic packages;
  - OS time and sleep (`SystemTime::now`, `Instant::now`, `thread::sleep`,
    and `.elapsed()` on a time value, by the heuristic at TIME_TOKEN) appear
    only in the OS clock adapter, inside its SystemClock impl, at the count
    pinned in OS_CLOCK_ADAPTER;
  - no global mutable state: a `static` (or `thread_local!` static) holding a
    lock, cell, once-cell or `AtomicPtr`, `static mut` and `lazy_static!` are
    banned; Atomic integer id counters and `LazyLock` of plain data are not;
  - each package's top-level modules form a DAG: `crate::m` and `super::`
    paths that reach another top-level module are edges, and so is
    `crate::Name` for a name the crate root binds with a `use` from module m
    (`pub use m::Name`, grouped, renamed or glob), save the one documented
    `Error` exception at ERROR_EDGE_EXEMPT; every cycle is reported with one
    source location per edge;
  - no `allow`/`expect`/`warn` attribute names a workspace-denied clippy lint
    (or a group holding one), except the no-op
    `cfg_attr(verus_keep_ghost, allow(clippy::as_conversions))`;
  - structs named `*StageSpec`/`*GateSpec` join the sealed structs (no `..` in
    their literals or patterns) and never implement `Default`;
  - every relational or Home re-export has a production consumer in
    the next layer (Home or host for relational, host for Home), or is
    listed in DEAD_EXPORT_ALLOW with the reason it stays public; a listed
    name that gains a host caller or stops being exported is reported too,
    so the list cannot go stale.
The Verus shim at VERUS_SHIM, which every Verus kernel mounts by `#[path]`,
is checked as source of deterministic packages.
The root Cargo.toml must deny every lint in CLIPPY_DENY, and every core
Cargo.toml must inherit them with `[lints] workspace = true`.

Every run also enforces tools/choke_audit/chokepoints.json, exactly as
`tools/choke_audit.py --check` does; a file whose text is unchanged since
an earlier run in the same process is not scanned again.
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tomllib
from collections.abc import Callable

import docs_api_guard
import v2_guard_boundaries
import v2_guard_doors
import v2_guard_ownership

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent / "choke_audit"))
import check as choke_check  # noqa: E402
import workspace as choke_workspace  # noqa: E402

from v2_guard_authority import check_host_shadow_state, check_rows_and_capabilities
from v2_guard_modules import check_dead_exports
from v2_guard_rules import (CORE, DETERMINISTIC, PROC_MACRO, ROOT, USERLAND_FACADE,
                            check_package_lints, check_unit_locks, check_userland_courts, check_workspace_lints)
from v2_guard_sources import SourceChecks
from v2_guard_syntax import line_of, sanitize
from v2_guard_tree import Tree

EDGE_SHELLS = {"worth", "worth-http", "worth-net", "worth-sso", "worth-jobs"}
TEST_ONLY_FACADE_DEV = {
    "worth-query-open": frozenset({"worth-query-ops"}),
    "worth-http": frozenset({"worth-query-open", "worth-query-ops"}),
    "worth-net": frozenset({"worth-query-open"}),
}
RUNTIMES = {"mio", "httparse", "rustls", "aws-lc-rs"}
FORBIDDEN = {"tokio", "hyper", "hyper-util", "h2", "tokio-rustls", "axum", "axum-core", "tower", "tower-http", "tower-service",
              "multer", "actix-web", "warp", "tonic", "prost", "ring", "toml", "toml_edit"}
# Configuration codecs no core package ships. Dev-only test tooling (trybuild,
# proptest's optional lock edges) may still reach them, so these are checked
# on each package's production graph, not on the dev-inclusive one.
DEV_TOLERATED = {"toml", "toml_edit"}


def cargo_tree(*select: str) -> subprocess.CompletedProcess[str]:
    """Cargo's active dependency graph of `select`, on every target and feature."""
    return subprocess.run(["cargo", "tree", "--locked", *select, "--target", "all", "--all-features",
                           "--prefix", "none"], cwd=ROOT, text=True, capture_output=True)


def resolved_dependencies() -> dict[str, set[str]]:
    """Cargo's all-target lock graph, including aliases and build dependencies.

    Keep version-qualified edges distinct. Cargo.lock includes dev dependencies
    (notably trybuild -> serde_json), so check the JSON production graph
    separately, starting only at non-dev manifest edges.
    """
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]
    graph = {}
    for pkg in packages:
        name = pkg["name"]
        versioned = f"{name} {pkg['version']}"
        source = f"{versioned} ({pkg['source']})" if "source" in pkg else versioned
        deps = set(pkg.get("dependencies", []))
        if name == "rustls-webpki":
            # Cargo locks ring?/alloc even on AWS-LC builds. Guard.run checks
            # actual activation on this edge across all targets and features.
            deps = {d for d in deps if d.split()[0] != "ring"}
        for key in (name, versioned, source):
            graph.setdefault(key, set()).update(deps)
    return graph


class Guard(SourceChecks):
    def __init__(self, cargo_tree=cargo_tree) -> None:
        super().__init__()
        self.tree = Tree()
        self.cargo_tree = cargo_tree
        self.loc: dict[str, int] = {}
        # Core packages each package declares as a prod dependency.
        self.deps: dict[str, set[str]] = {}
        self.cycles: set[str] = set()
        # [workspace.dependencies], for entries a package inherits.
        self.workspace_deps: dict[str, object] = {}
        self.resolved = resolved_dependencies()

    def check_edge(self, name: str, where: str, prod: dict, every: dict) -> None:
        banned = (FORBIDDEN if name in EDGE_SHELLS else FORBIDDEN | RUNTIMES) - DEV_TOLERATED
        if name == "worth-devtools":
            # Offline Ed25519 verification only. Transport remains forbidden.
            banned = banned - {"aws-lc-rs"}
        seen = set()
        todo = list(self.resolved.get(name, set()) | set(every))
        while todo:
            key = todo.pop()
            if key in seen:
                continue
            seen.add(key)
            dep = key.split()[0]
            if dep in banned:
                self.error(where, f"{dep} is forbidden in the resolved dependencies of {name}")
            todo.extend(self.resolved.get(key, ()))
        # Each package checks its own external production edges.
        todo = [k for k in prod if k not in CORE]
        seen.clear()
        while todo:
            key = todo.pop()
            if key not in seen:
                seen.add(key)
                dep = key.split()[0]
                if dep in FORBIDDEN & DEV_TOLERATED:
                    self.error(where, f"{dep} is forbidden in the production dependencies of {name}")
                elif dep == "serde_json" and name not in EDGE_SHELLS:
                    self.error(where, "serde_json is banned in the engine production graph")
                todo.extend(self.resolved.get(key, ()))

    # -- manifests -----------------------------------------------------------
    def dependencies(self, manifest: dict, kinds: tuple[str, ...]) -> dict[str, dict]:
        """Declared dependencies keyed by real package name, not by their TOML key."""
        deps: dict[str, dict] = {}
        for table in [manifest, *manifest.get("target", {}).values()]:
            for kind in kinds:
                for key, spec in table.get(kind, {}).items():
                    package, resolved = self.resolve_dependency(key, spec)
                    deps[package] = resolved
        return deps

    def resolve_dependency(self, key: str, spec: object) -> tuple[str, dict]:
        """The package a dependency entry names, and its entry merged with the
        workspace entry it inherits."""
        entry = dict(spec) if isinstance(spec, dict) else {"version": spec}
        if entry.get("workspace") is True:
            inherited = self.workspace_deps.get(key, {})
            inherited = dict(inherited) if isinstance(inherited, dict) else {"version": inherited}
            features = [*inherited.get("features", []), *entry.get("features", [])]
            entry = {**inherited, **entry, "features": features}
        return str(entry.get("package", key)), entry

    def check_settlement(self, where: str, every: dict) -> None:
        """Follow all root edges, then normal and build edges on every target.

        Use declared edges for local packages (even inactive optional features).
        External adapters use Cargo's version-qualified lock graph.
        """
        root = "worth-query-settle"
        forbidden = {"worth-home", "worth-query-runtime", "worth-query-host",
                     "worth-query-open", "worth-query-ops", "worth-http", "worth-net",
                     "worth-sso", "worth-jobs", "worth-devtools"}
        spine_only = {"worth-store", "worth-merge", "worth-signal"}
        for dep in every.keys() - CORE[root]:
            self.error(where, f"{dep} is not an allowed dependency of {root}")
        todo = [(dep, False) for dep in every]
        seen = set()
        while todo:
            key, spine = todo.pop()
            if (key, spine) in seen:
                continue
            seen.add((key, spine))
            dep = key.split()[0]
            if dep in forbidden or (not spine and dep in spine_only):
                self.error(where, f"{root} reaches forbidden dependency {dep}")
                continue
            if dep in CORE:
                path = ROOT / "crates" / dep / "Cargo.toml"
                children = self.dependencies(tomllib.loads(path.read_text()),
                                             ("dependencies", "build-dependencies"))
            else:
                children = self.resolved.get(key, ())
            todo.extend((child, spine or dep == "worth-relational") for child in children)

    def check_manifest(self, name: str, crate: pathlib.Path, courts: set[str]) -> None:
        where = f"crates/{name}/Cargo.toml"
        manifest = tomllib.loads((crate / "Cargo.toml").read_text())
        allowed = CORE[name]
        prod = self.dependencies(manifest, ("dependencies", "build-dependencies"))
        every = self.dependencies(manifest, ("dependencies", "build-dependencies", "dev-dependencies"))
        self.deps[name] = {dep for dep in prod if dep in CORE}
        self.check_edge(name, where, prod, every)
        if name == "worth-query-settle":
            self.check_settlement(where, every)
        for dep in prod:
            if name == "worth-net" and dep not in allowed | {"mio", "rustls", "aws-lc-rs", "zeroize"}:
                self.error(where, f"{dep} is not an allowed dependency of worth-net")
            if (dep == "worth" or dep.startswith("worth-")) and dep not in allowed:
                self.error(where, f"{dep} is not an allowed dependency of {name} (allowed: {sorted(allowed) or 'none'})")
        upstream = self.closure(name)
        allowed_dev = upstream | TEST_ONLY_FACADE_DEV.get(name, frozenset())
        for dep, spec in every.items():
            path = str(spec.get("path", ""))
            if dep in courts or "courts/" in path:
                self.error(where, f"core package depends on Tier-2 court {dep}")
            elif (dep == "worth" or dep.startswith("worth-")) and dep not in allowed_dev:
                self.error(where, f"dev-dependency {dep} is not upstream of {name}")
            features = spec.get("features", [])
            if name != "worth-http" and "serde_json" in dep:
                self.error(where, "serde_json is banned in the core")
            if name in DETERMINISTIC and ("serde" in dep or any("serde" in f for f in features)):
                self.error(where, f"serde ({dep}) is banned in deterministic packages")
            if dep in ("getrandom", "rand", "rand_core") and dep in prod and not self.has_kms(crate):
                self.error(where, f"{dep} is only allowed beside LocalKmsProvider")
        is_proc = bool(manifest.get("lib", {}).get("proc-macro"))
        if (name == PROC_MACRO) != is_proc:
            self.error(where, "only worth-macros is a proc-macro crate, and it must be one")
        check_package_lints(self, where, manifest)

    def check_userland(self, member: str) -> None:
        """A userland package imports only the consumer facades, never the core beneath them."""
        where = f"{member}/Cargo.toml"
        manifest = tomllib.loads((ROOT / member / "Cargo.toml").read_text())
        every = self.dependencies(manifest, ("dependencies", "build-dependencies", "dev-dependencies"))
        for dep in every:
            if "serde_json" in dep:
                self.error(where, "serde_json is banned behind the consumer facade")
            elif dep.startswith("worth-") and dep not in USERLAND_FACADE:
                self.error(where, f"userland package depends on {dep}; import only {sorted(USERLAND_FACADE)}")
        internal = {dep.replace("-", "_") for dep in CORE.keys() - USERLAND_FACADE}
        forbidden = re.compile(r"\b(" + "|".join(sorted(internal | {"__private"})) + r")\b")
        for path in self.tree.rust(ROOT / member):
            code = sanitize(self.tree.read(path))
            if found := forbidden.search(code):
                self.error(self.rel(path), f"userland names {found[0]}; import worth::prelude instead")
            if path.is_relative_to(ROOT / member / "src"):
                check_unit_locks(self, self.rel(path), code)

    def closure(self, name: str) -> set[str]:
        seen: set[str] = set()
        todo = list(CORE[name])
        while todo:
            dep = todo.pop()
            if dep not in seen:
                seen.add(dep)
                todo.extend(CORE.get(dep, frozenset()))
        return seen

    def has_kms(self, crate: pathlib.Path) -> bool:
        return any("LocalKmsProvider" in self.tree.read(p) for p in self.tree.rust(crate / "src"))

    def run(self) -> int:
        root = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
        workspace = root["members"]
        self.workspace_deps = root.get("dependencies", {})
        check_workspace_lints(self, root)
        # WebPKI records its optional ring backend in Cargo.lock even when
        # disabled. Inspect Cargo's active feature graph on every target.
        tree = self.cargo_tree("--workspace")
        if tree.returncode:
            self.error("Cargo.lock", "cannot resolve TLS providers: " + tree.stderr.strip())
        elif re.search(r"(?m)^ring v", tree.stdout):
            self.error("Cargo.lock", "ring is forbidden; use AWS-LC")
        if "crates/worth-net" in workspace:
            net = self.cargo_tree("-p", "worth-net")
            if net.returncode:
                self.error("Cargo.lock", "cannot resolve worth-net dependencies: " + net.stderr.strip())
            elif re.search(r"(?m)^serde_json v", net.stdout):
                self.error("crates/worth-net/Cargo.toml", "serde_json is banned in the binary transport")
        courts = {pathlib.Path(m).name for m in workspace if m.startswith("courts/")}
        for member in workspace:
            self.check_member_contracts(member)
            # Only the owning facade and the derive expansion can introduce
            # admission evidence. Include aliases, tests and court code.
            if member != "crates/worth-macros":
                for path in self.tree.rust(ROOT / member):
                    if path.is_relative_to(ROOT / "crates/worth-query-decl/src"):
                        continue
                    source = self.tree.read(path)
                    if "__" in source:
                        if re.search(r"\b(?:__Derived\w+|__derived_(?:profile|output)|__KeyRecord|__Emission)\b", sanitize(source)):
                            self.error(self.rel(path), "storage admission markers are derive-only")
            name = pathlib.Path(member).name
            if member.startswith("courts/"):
                continue
            if member == f"packages/{name}":
                self.check_userland(member)
                continue
            if member != f"crates/{name}" or name not in CORE:
                self.error(member, "workspace member is neither a core package in crates/, a userland package in packages/ nor a court in courts/")
        check_userland_courts(self)
        v2_guard_boundaries.check(self, ROOT, workspace)
        for crate in sorted((ROOT / "crates").iterdir()):
            if not (crate / "Cargo.toml").exists():
                continue
            if crate.name not in CORE:
                self.error(self.rel(crate), "not a core package")
                continue
            if f"crates/{crate.name}" not in workspace:
                self.error(self.rel(crate), "core package is not a workspace member")
            self.check_manifest(crate.name, crate, courts)
            self.check_crate(crate.name, crate)
        self.check_verus_shim()
        self.check_mirrors()
        check_dead_exports(self)
        for line in self.errors:
            print(f"error: {line}")
        print(f"v2_guard: {len(self.loc)} core packages, {sum(self.loc.values())} prod LOC, "
              f"{len(self.errors)} errors")
        return 1 if self.errors else 0

    def table(self) -> None:
        print("| # | package | prod LOC | Blast LOC |\n|---|---|---:|---:|")
        for index, name in enumerate(CORE, 1):
            if name in self.loc:
                print(f"| {index} | {name} | {self.loc[name]:,} | {self.blast(name):,} |")
        print(f"| | **total** | **{sum(self.loc.values()):,}** | |")

    # -- rebuild cost --------------------------------------------------------
    def dependents(self, name: str) -> set[str]:
        """Every present package that depends on `name`, transitively."""
        seen: set[str] = set()
        todo = [name]
        while todo:
            upstream = todo.pop()
            for package, deps in self.deps.items():
                if upstream in deps and package not in seen:
                    seen.add(package)
                    todo.append(package)
        return seen

    def blast(self, name: str) -> int:
        return self.loc.get(name, 0) + sum(self.loc.get(package, 0) for package in self.dependents(name))

    def critical_path(self) -> tuple[list[str], list[str]]:
        """The deepest dependency chain by package count, and by prod LOC.
        A dependency cycle (already refused by the DAG check) is reported
        and cut where it closes, so the walk always ends."""
        deepest: dict[str, list[str]] = {}
        heaviest: dict[str, list[str]] = {}

        def walk(name: str, best: dict[str, list[str]], weight, active: set[str]) -> list[str]:
            if name in active:
                self.cycles.add(name)
                return []
            if name not in best:
                active.add(name)
                below = [walk(dep, best, weight, active) for dep in sorted(self.deps.get(name, ())) if dep in self.loc]
                active.discard(name)
                best[name] = max(below, key=weight, default=[]) + [name]
            return best[name]

        loc = lambda path: sum(self.loc[package] for package in path)
        by_depth = max((walk(name, deepest, len, set()) for name in self.loc), key=len, default=[])
        by_loc = max((walk(name, heaviest, loc, set()) for name in self.loc), key=loc, default=[])
        return by_depth, by_loc

    def blast_radius(self) -> int:
        print("| package | prod LOC | dependents | Blast LOC |\n|---|---:|---:|---:|")
        for name in CORE:
            if name in self.loc:
                print(f"| {name} | {self.loc[name]:,} | {len(self.dependents(name))} | {self.blast(name):,} |")
        by_depth, by_loc = self.critical_path()
        heaviest = sum(self.loc[package] for package in by_loc)
        print(f"critical path (depth): {' -> '.join(by_depth)} ({len(by_depth)} packages)")
        print(f"critical path (LOC): {' -> '.join(by_loc)} ({heaviest:,} prod LOC)")
        for name in sorted(self.cycles):
            print(f"error: dependency cycle through {name}")
        return 1 if self.cycles else 0


CHOKE_MANIFEST = ROOT / "tools/choke_audit/chokepoints.json"
CHOKE_SCANS: dict[str, Callable] = {}
CHOKE_RUNS: dict[tuple[object, ...], list[str]] = {}


def check_chokepoints(guard: Guard) -> None:
    """`choke_audit.py --check` over the files this run reads. A parsed file
    is shared by every load that sees the same text, so a run after an edit
    (the self-test) scans only the files whose text changed, and a run that
    sees the same units, dependencies and manifest as an earlier one repeats
    its findings without checking again."""
    manifest_text = guard.tree.read(CHOKE_MANIFEST)
    ws = choke_workspace.load(ROOT, read=guard.tree.read, walk=guard.tree.rust)
    manifest = json.loads(manifest_text)
    choke_check.include_consumers(ws, manifest, read=guard.tree.read, walk=guard.tree.rust)
    key = manifest_text, tuple(ws.units), tuple(sorted(ws.deps.items()))
    if key not in CHOKE_RUNS:
        scan = CHOKE_SCANS.setdefault(manifest_text, choke_check.memoized())
        CHOKE_RUNS[key] = choke_check.run(ws, manifest, scan)
    guard.errors.extend(f"choke_audit: {line}" for line in CHOKE_RUNS[key])


def main(argv: list[str], guard: Guard | None = None) -> int:
    guard = guard or Guard()
    check_chokepoints(guard)
    check_rows_and_capabilities(guard)
    check_host_shadow_state(guard)
    v2_guard_doors.check_doors(guard, ROOT, sanitize, line_of)
    docs_api_guard.check_into_guard(guard, ROOT)
    base = argv[argv.index("--ownership-base") + 1] if "--ownership-base" in argv else None
    v2_guard_ownership.check(guard, ROOT, base)
    status = guard.run()
    if "--table" in argv:
        guard.table()
    if "--blast-radius" in argv:
        status |= guard.blast_radius()
    return status



if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
