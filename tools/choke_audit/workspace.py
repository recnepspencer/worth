"""The production Rust of `crates/*/src`, parsed once and indexed by crate.

A unit is one source file: its crate, its path under the repository root,
its module path inside the crate (`src/a/mod.rs` and `src/a.rs` are `a`,
`src/a/b.rs` is `a::b`) and its parsed items. Crate dependencies come from
each crate's `Cargo.toml`, with `package =` aliases resolved, so a name is
only ever looked up in crates its user can actually see.
"""

from __future__ import annotations

import pathlib
import tomllib
from dataclasses import dataclass, field

from rust_ast import Fn, SourceFile, TypeDef, parse


@dataclass
class Unit:
    crate: str
    rel: str                       # path under the repository root
    module: tuple[str, ...]
    src: SourceFile

    def where(self, line: int) -> str:
        return f"{self.rel}:{line}"


@dataclass
class Workspace:
    root: pathlib.Path
    units: list[Unit] = field(default_factory=list)
    deps: dict[str, frozenset[str]] = field(default_factory=dict)

    def crate_units(self, crate: str) -> list[Unit]:
        return [u for u in self.units if u.crate == crate]

    def fns(self):
        for u in self.units:
            for f in u.src.fns:
                yield u, f

    def types(self):
        for u in self.units:
            for t in u.src.types:
                yield u, t

    def visible(self, crate: str) -> frozenset[str]:
        """The crates whose items `crate` can name: itself and its dependencies."""
        return self.deps.get(crate, frozenset()) | {crate}

    def callees(self) -> dict[str, list[tuple[Unit, Fn]]]:
        """Every function, by name (a name defined more than once maps to all)."""
        out: dict[str, list[tuple[Unit, Fn]]] = {}
        for u, f in self.fns():
            out.setdefault(f.name, []).append((u, f))
        return out

    def type_index(self) -> dict[str, list[tuple[Unit, TypeDef]]]:
        out: dict[str, list[tuple[Unit, TypeDef]]] = {}
        for u, t in self.types():
            out.setdefault(t.name, []).append((u, t))
        return out


def module_of(src_dir: pathlib.Path, path: pathlib.Path) -> tuple[str, ...]:
    parts = path.relative_to(src_dir).with_suffix("").parts
    if parts and parts[-1] == "mod":
        parts = parts[:-1]
    if parts in (("lib",), ("main",)):
        return ()
    return tuple(parts)


def manifest_deps(manifest: pathlib.Path) -> frozenset[str]:
    data = tomllib.loads(manifest.read_text())
    out = set()
    for name, spec in data.get("dependencies", {}).items():
        real = spec.get("package", name) if isinstance(spec, dict) else name
        out.add(real)
    return frozenset(out)


def load(root: pathlib.Path, files: dict[str, str] | None = None) -> Workspace:
    """Parses every `crates/*/src/**/*.rs` under `root`, or, given `files`
    (repository-relative path -> source), exactly those files, with no
    manifests read: dependencies are then every other crate in the set."""
    ws = Workspace(root)
    if files is not None:
        for rel, text in sorted(files.items()):
            parts = pathlib.PurePosixPath(rel).parts
            crate, src_dir = parts[1], pathlib.Path(*parts[:3])
            module = module_of(src_dir, pathlib.Path(rel))
            ws.units.append(Unit(crate, rel, module, parse(text, module)))
        crates = {u.crate for u in ws.units}
        ws.deps = {c: frozenset(crates - {c}) for c in crates}
        return ws
    for crate_dir in sorted((root / "crates").iterdir()):
        src_dir = crate_dir / "src"
        if not src_dir.is_dir():
            continue
        if (crate_dir / "Cargo.toml").is_file():
            ws.deps[crate_dir.name] = manifest_deps(crate_dir / "Cargo.toml")
        for path in sorted(src_dir.rglob("*.rs")):
            module = module_of(src_dir, path)
            unit = Unit(crate_dir.name, path.relative_to(root).as_posix(), module,
                        parse(path.read_text(), module))
            ws.units.append(unit)
    return ws
