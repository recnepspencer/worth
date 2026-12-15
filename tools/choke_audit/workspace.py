"""The production Rust of `crates/*/src`, parsed once and indexed by crate.

A unit is one source file: its crate, its path under the repository root,
its module path inside the crate (`src/a/mod.rs` and `src/a.rs` are `a`,
`src/a/b.rs` is `a::b`) and its parsed items, parsed on first use and never
changed once read:
its identifier and import indexes are built once, on first use, and the same
text at the same path is the same unit in every load. Crate dependencies come from
each crate's `Cargo.toml`, with `package =` aliases resolved, so a name is
only ever looked up in crates its user can actually see.
"""

from __future__ import annotations

import functools
import pathlib
import tomllib
from collections.abc import Callable
from dataclasses import dataclass, field
from functools import cached_property

from rust_ast import Fn, SourceFile, TypeDef, flatten_use, parse


@dataclass(eq=False)              # one read of one file: compared and hashed by identity
class Unit:
    crate: str
    rel: str                       # path under the repository root
    module: tuple[str, ...]
    text: str                      # the source as read; parsed only when first needed

    @cached_property
    def src(self) -> SourceFile:
        return parse(self.text, self.module)

    def where(self, line: int) -> str:
        return f"{self.rel}:{line}"

    @cached_property
    def live_idents(self) -> dict[str, list[int]]:
        """Where production code writes each identifier: ascending token indexes."""
        out: dict[str, list[int]] = {}
        for i, (kind, text, _) in enumerate(self.src.tokens):
            if kind == "id" and self.src.live(i):
                out.setdefault(text, []).append(i)
        return out

    @cached_property
    def live_imports(self) -> list[tuple[int, list[tuple[str, ...]]]]:
        """Every production `use`, block-local ones included: its token index
        and its grouped and renamed paths, flattened."""
        tokens, out = self.src.tokens, []
        for i in self.live_idents.get("use", ()):
            end = next((j for j in range(i + 1, len(tokens)) if tokens[j][1] == ";"), len(tokens))
            out.append((i, flatten_use([text for _, text, _ in tokens[i + 1:end]])))
        return out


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


@functools.cache
def module_of(src_dir: pathlib.Path, path: pathlib.Path) -> tuple[str, ...]:
    parts = path.relative_to(src_dir).with_suffix("").parts
    if parts and parts[-1] == "mod":
        parts = parts[:-1]
    if parts in (("lib",), ("main",)):
        return ()
    return tuple(parts)


@functools.cache
def manifest_deps(text: str) -> frozenset[str]:
    data = tomllib.loads(text)
    out = set()
    for name, spec in data.get("dependencies", {}).items():
        real = spec.get("package", name) if isinstance(spec, dict) else name
        out.add(real)
    return frozenset(out)


@functools.cache
def unit(crate: str, rel: str, module: tuple[str, ...], text: str) -> Unit:
    return Unit(crate, rel, module, text)


def read_utf8(path: pathlib.Path) -> str:
    return path.read_text(encoding="utf-8")  # Rust source is UTF-8 on every host


def rust_files(directory: pathlib.Path) -> list[pathlib.Path]:
    return sorted(directory.rglob("*.rs"))


@functools.cache
def rel_of(root: pathlib.Path, path: pathlib.Path) -> str:
    return path.relative_to(root).as_posix()


def load(root: pathlib.Path, files: dict[str, str] | None = None,
         read: Callable[[pathlib.Path], str] = read_utf8,
         walk: Callable[[pathlib.Path], list[pathlib.Path]] = rust_files) -> Workspace:
    """Parses every `crates/*/src/**/*.rs` under `root`, each listed by `walk`
    and read by `read`, or, given `files` (repository-relative path -> source), exactly those
    files, with no manifests read: dependencies are then every other crate in
    the set."""
    ws = Workspace(root)
    if files is not None:
        for rel, text in sorted(files.items()):
            parts = pathlib.PurePosixPath(rel).parts
            crate, src_dir = parts[1], pathlib.Path(*parts[:3])
            module = module_of(src_dir, pathlib.Path(rel))
            ws.units.append(unit(crate, rel, module, text))
        crates = {u.crate for u in ws.units}
        ws.deps = {c: frozenset(crates - {c}) for c in crates}
        return ws
    for crate_dir in sorted((root / "crates").iterdir()):
        src_dir = crate_dir / "src"
        if not src_dir.is_dir():
            continue
        if (crate_dir / "Cargo.toml").is_file():
            ws.deps[crate_dir.name] = manifest_deps(read(crate_dir / "Cargo.toml"))
        for path in walk(src_dir):
            module = module_of(src_dir, path)
            ws.units.append(unit(crate_dir.name, rel_of(root, path), module, read(path)))
    return ws
