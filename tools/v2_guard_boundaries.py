"""Declared edges, including optional, renamed and target-specific dependencies."""
from __future__ import annotations

import pathlib
import tomllib

from v2_guard_rules import CORE, USERLAND_FACADE

HOST, OPEN, OPS, RUNTIME = (
    "worth-query-" + role for role in ("host", "open", "ops", "runtime")
)
# Hard cuts across normal + build + root-dev edges.
CUTS = {
    HOST: {OPEN, OPS},
    OPS: {OPEN},
}
# Production-only cuts (normal + build); integration tests may use them.
PROD_CUTS = {
    OPEN: {OPS},
    "worth-http": {OPEN, OPS},
    "worth-net": {OPEN},
}
PRODUCTION = ("dependencies", "build-dependencies")
DEFAULT_RUNTIME_CALLERS = frozenset({HOST, OPEN, OPS})


def load_runtime_callers(root: pathlib.Path) -> frozenset[str]:
    allow = root / "tools/host-runtime-callers.txt"
    if not allow.is_file():
        return DEFAULT_RUNTIME_CALLERS
    lines = [
        line.strip()
        for line in allow.read_text().splitlines()
        if line.strip() and not line.strip().startswith("#")
    ]
    return frozenset(lines)


def reachable(graph, root, *, root_dev=True):
    """Traverse the root's dev edges once. Dependencies' own tests are separate."""
    seen = {root}
    todo = [root]
    while todo:
        name = todo.pop()
        prod, dev = graph.get(name, (set(), set()))
        children = prod | dev if root_dev and name == root else prod
        todo.extend(children - seen)
        seen.update(children)
    return seen


def check(guard, root, members):
    # Include local adapters and nested test packages, even when the manifest
    # makes their edge optional or inactive on this machine.
    graph = {}
    paths = [root / member / "Cargo.toml" for member in members]
    visited = set()
    while paths:
        path = paths.pop().resolve()
        if path in visited or not path.is_file():
            continue
        visited.add(path)
        manifest = tomllib.loads(path.read_text())
        name = manifest["package"]["name"]
        prod = guard.dependencies(manifest, PRODUCTION)
        dev = guard.dependencies(manifest, ("dev-dependencies",))
        graph[name] = set(prod), set(dev)
        for dep in [*prod.values(), *dev.values()]:
            if "path" in dep:
                base = root if dep.get("workspace") else path.parent
                paths.append(base / dep["path"] / "Cargo.toml")

    # Stop at the public entry point. A local adapter cannot smuggle in a
    # second platform dependency. CAD also exercises the lower kernel directly.
    public_graph = {**graph, **{name: (set(), set()) for name in USERLAND_FACADE}}
    for member in members:
        if not (member.startswith("packages/") or member == "courts/cad-graph-court"):
            continue
        name = pathlib.Path(member).name
        forbidden = CORE.keys() - USERLAND_FACADE
        if name == "cad-graph-court":
            forbidden = {n for n in forbidden if n.startswith("worth-query-")} | {
                "worth-macros", "worth-http", "worth-jobs", "worth-sso", "worth-net", "worth-devtools"
            }
        for dep in sorted(forbidden & reachable(public_graph, name)):
            guard.error(name, f"application reaches {dep} outside worth")

    runtime_callers = load_runtime_callers(root)
    for name, (prod, dev) in sorted(graph.items()):
        if name != RUNTIME and name not in runtime_callers and RUNTIME in (prod | dev):
            guard.error(
                name,
                f"internal runtime boundary: only {sorted(runtime_callers)} may depend on {RUNTIME}",
            )

    for name, forbidden in CUTS.items():
        for dep in sorted(forbidden & reachable(graph, name)):
            guard.error(
                name,
                f"dependency boundary reaches {dep} through normal/build/root-dev",
            )

    for name, forbidden in PROD_CUTS.items():
        for dep in sorted(forbidden & reachable(graph, name, root_dev=False)):
            guard.error(
                name,
                f"production dependency boundary reaches {dep} (integration tests only)",
            )
