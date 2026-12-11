"""Discovery: visibility-tightening candidates and module-level sink fan-in.

Visibility tightening: a `pub(crate)` item named in at most one other module
of its crate can be narrowed to the lowest visibility still reaching its
users (`private`, `pub(super)` or `pub(in crate::..)`), so `rustc` proves no
other module can ever reach it: a free, compile-checked choke point.

Sink fan-in: a crate-internal function called from three or more modules
is wiring split across the crate; its lowest common module is where one
choke point for it would live.
"""

from __future__ import annotations

from check import vis_rank
from refs import Index, lca, module_name, tighter

MIN_FAN_IN = 3
# Accessors and error constructors fan in everywhere by design; a sink is non-trivial.
MIN_BODY_LINES = 5


def tightening(ix: Index) -> list[dict]:
    out = []
    items = [(u, f.module, f.vis, f.name, f.qual, "fn", f.line) for u, f in ix.ws.fns() if f.trait is None]
    items += [(u, t.module, t.vis, t.name, t.name, t.kind, t.line) for u, t in ix.ws.types()]
    for unit, module, vis, name, qual, kind, line in items:
        if vis != "pub(crate)" or not ix.unique(unit.crate, name):
            continue
        users = ix.users(unit.crate, name, unit.rel)
        if len(users) > 1:
            continue
        # An item of an inline `mod` may be used by the rest of its own file.
        own_file = [unit.module] if module != unit.module else []
        to = tighter(module, own_file + [u.module for u, _ in users])
        if to is None:
            continue
        out.append({
            "item": qual, "kind": kind, "at": unit.where(line), "crate": unit.crate,
            "from": vis, "to": to, "other_modules": len(users),
            "users": [u.where(n) for u, n in users],
            "blocked_by": [] if kind == "fn" else blockers(ix, name, to, [unit] + [u for u, _ in users]),
        })
    out.sort(key=lambda r: (bool(r["blocked_by"]), r["other_modules"], r["to"] != "private",
                            r["crate"], r["at"]))
    return out


def blockers(ix: Index, name: str, to: str, units) -> list[str]:
    """Wider items whose signature or field names the type: narrowing the
    type alone would trip `private_interfaces`, so they tighten together."""
    rank = vis_rank(to)
    out = []
    for u in units:
        out += [f"{f.qual} ({f.vis})" for f in u.src.fns
                if name in f.sig and f.trait is None and vis_rank(f.vis) > rank]
        out += [f"{t.name}.{fld} ({fvis})" for t in u.src.types if t.name != name
                for fld, fvis, ty in t.fields
                if name in ty.split() and vis_rank(fvis) > rank and vis_rank(t.vis) > rank]
    return sorted(set(out))


def fan_in(ix: Index) -> list[dict]:
    out = []
    for unit, f in ix.ws.fns():
        if f.trait is not None or f.vis == "pub" or not ix.unique(unit.crate, f.name):
            continue
        if f.end_line - f.line < MIN_BODY_LINES or (f.owner or "").endswith("Error"):
            continue
        sites = [(u, g, line) for u, g, line in ix.calls.get((unit.crate, f.name), [])
                 if not (u.rel == unit.rel and g.name == f.name)]
        modules = sorted({u.rel for u, _, _ in sites} - {unit.rel})
        if len(modules) < MIN_FAN_IN:
            continue
        common = lca([f.module] + [u.module for u, _, _ in sites])
        firsts = {}
        for u, g, line in sites:
            firsts.setdefault(u.rel, f"{u.where(line)} ({g.qual})")
        out.append({
            "sink": f.qual, "at": unit.where(f.line), "crate": unit.crate, "vis": f.vis,
            "call_sites": len(sites), "modules": len(modules), "lcd": module_name(common),
            "callers": [firsts[m] for m in modules],
        })
    out.sort(key=lambda r: (-r["modules"], -r["call_sites"], r["sink"]))
    return out
