"""Name-level reference indexes shared by the `--discover` analyses.

Everything here is by name: a function named `sync` is "called" wherever a
call of something named `sync` is written. The analyses therefore skip names
defined more than once in a crate and names std also uses (`TRIVIAL`), and
treat every result as a lead to read, never a proof.
"""

from __future__ import annotations

from rust_ast import Fn
from workspace import Unit, Workspace

# Names too generic to attribute: std trait methods and collection/std verbs.
TRIVIAL = frozenset("""
new default from into try_from try_into clone clone_from fmt eq ne cmp partial_cmp hash as_ref
as_mut borrow deref deref_mut drop len is_empty get get_mut insert remove push pop append extend
iter iter_mut into_iter next map and_then ok_or ok_or_else unwrap_or unwrap_or_else contains
entry take replace lock read write collect to_string to_owned as_str as_slice with_capacity
first last keys values filter find any all min max sum count fold rev zip chain copied cloned
build run open close index name id kind value values new_with join split parse display error
from_str source description sort sort_by dedup retain truncate clear range is_some is_none
""".split())
LOWER = ("worth-ptree", "worth-signal", "worth-merge", "worth-expr", "worth-store", "worth-relational")
CONSUMER = ("worth-query-host", "worth-query-settle", "worth-query-decl")


def ident_sites(unit: Unit) -> dict[str, int]:
    """Each identifier of a file's production code, with its first line."""
    out: dict[str, int] = {}
    src = unit.src
    for i, (kind, text, line) in enumerate(src.tokens):
        if kind == "id" and text not in out and src.live(i):
            out[text] = line
    return out


class Index:
    """Per-crate definitions and per-file identifier sites, built once."""

    def __init__(self, ws: Workspace):
        self.ws = ws
        self.sites = {u.rel: ident_sites(u) for u in ws.units}
        self.defs: dict[tuple[str, str], int] = {}   # (crate, name) -> definition count
        for u, f in ws.fns():
            self.defs[(u.crate, f.name)] = self.defs.get((u.crate, f.name), 0) + 1
        for u, t in ws.types():
            self.defs[(u.crate, t.name)] = self.defs.get((u.crate, t.name), 0) + 1
        self.fns_named: dict[tuple[str, str], list[Fn]] = {}
        for u, f in ws.fns():
            self.fns_named.setdefault((u.crate, f.name), []).append(f)
        self.calls: dict[tuple[str, str], list[tuple[Unit, Fn, int]]] = {}
        for u, f in ws.fns():
            for c in f.calls:
                if c.kind != "macro":
                    self.calls.setdefault((u.crate, c.name), []).append((u, f, c.line))

    def unique(self, crate: str, name: str) -> bool:
        return self.defs.get((crate, name), 0) == 1 and name not in TRIVIAL

    def users(self, crate: str, name: str, skip: str) -> list[tuple[Unit, int]]:
        """The other files of `crate` naming `name`, with the first line."""
        return [(u, self.sites[u.rel][name]) for u in self.ws.crate_units(crate)
                if u.rel != skip and name in self.sites[u.rel]]


def lca(modules: list[tuple[str, ...]]) -> tuple[str, ...]:
    out = modules[0]
    for m in modules[1:]:
        n = 0
        while n < min(len(out), len(m)) and out[n] == m[n]:
            n += 1
        out = out[:n]
    return out


def tighter(own: tuple[str, ...], users: list[tuple[str, ...]]) -> str | None:
    """The narrowest visibility that still reaches every user module, or
    `None` when only `pub(crate)` does."""
    common = lca([own] + users)
    if common == own:
        return "private"
    if common == own[:-1] and common:
        return "pub(super)"
    if not common:
        return None
    return f"pub(in crate::{'::'.join(common)})"


def module_name(module: tuple[str, ...]) -> str:
    return "crate::" + "::".join(module) if module else "crate"
