"""Discovery: host flattening and unwired engine capability.

Unwired capability: a `pub` function of a lower core crate that nothing
reachable from the consumer facade (worth-query-host, worth-query-decl and
the code worth-macros generates) ever names. Reachability is a closure over
names: a function reaches every function whose name appears in its body,
within the crates its crate can see. That over-approximates reach, so an
unreached function is one no facade path can name at all.

Dummy arguments: a call in worth-query-host or worth-relational that hands
a literal `0`, `None` or `&[]` to a multi-argument API of a crate below it,
the shape of a capability flattened to a default at the boundary.

Constant stubs: a body that is nothing but `Ok(true)`, `Ok(false)`, `true`
or `false`: a decision that is never taken.
"""

from __future__ import annotations

from refs import CONSUMER, LOWER, TRIVIAL, Index

DUMMIES = {("0",): "0", ("None",): "None", ("&", "[", "]"): "&[]"}
DUMMY_CALLERS = ("worth-query-host", "worth-query-settle", "worth-relational")
# Calls whose literal argument is the API's meaning, not a flattened default.
DUMMY_ALLOW = frozenset({"with_capacity", "repeat", "resize", "checked_sub", "saturating_sub",
                         "get_or", "unwrap_or", "map_or", "fill", "split_at"})
FACADE_SEEDS = CONSUMER + ("worth-macros",)


def reached(ix: Index) -> set[tuple[str, str]]:
    """Every (crate, function name) the facade can name, transitively."""
    by_name: dict[str, list] = {}
    for u, f in ix.ws.fns():
        by_name.setdefault(f.name, []).append((u, f))
    facade = set(FACADE_SEEDS)
    seen: set[tuple[str, str]] = set()
    todo = [(u, f) for u, f in ix.ws.fns() if u.crate in facade]
    while todo:
        u, f = todo.pop()
        scope = ix.ws.visible(u.crate) | (facade if u.crate == "worth-macros" else set())
        for name in f.idents:
            for v, g in by_name.get(name, ()):
                key = (v.crate, g.name)
                if v.crate in scope and key not in seen:
                    seen.add(key)
                    todo.extend((w, h) for w, h in by_name[name] if w.crate == v.crate)
    return seen


def unwired(ix: Index) -> list[dict]:
    seen = reached(ix)
    out = []
    for u, f in ix.ws.fns():
        if u.crate not in LOWER or f.vis != "pub" or f.name in TRIVIAL or f.trait is not None:
            continue
        if (u.crate, f.name) in seen:
            continue
        named_by = sorted({v.crate for v in ix.ws.units
                           if v.crate != u.crate and f.name in ix.sites[v.rel]})
        out.append({
            "fn": f.qual, "at": u.where(f.line), "crate": u.crate, "lines": f.end_line - f.line + 1,
            "named_outside_crate_by": named_by,
        })
    out.sort(key=lambda r: (bool(r["named_outside_crate_by"]), -r["lines"], r["at"]))
    return out


def dummy_args(ix: Index) -> list[dict]:
    lower_defs: dict[str, set[str]] = {}
    for u, f in ix.ws.fns():
        if f.vis == "pub" or f.trait is not None:
            lower_defs.setdefault(f.name, set()).add(u.crate)
    out = []
    for u, f in ix.ws.fns():
        if u.crate not in DUMMY_CALLERS:
            continue
        below = ix.ws.visible(u.crate) - {u.crate}
        for c in f.calls:
            if c.kind == "macro" or len(c.args) < 2 or c.name in DUMMY_ALLOW or c.name in TRIVIAL:
                continue
            owners = lower_defs.get(c.name, set())
            if not owners or not owners <= below or ix.defs.get((u.crate, c.name)):
                continue
            dummies = [DUMMIES[a] for a in c.args if a in DUMMIES]
            if not dummies:
                continue
            out.append({
                "call": ".".join(c.path) if c.kind == "fn" else f".{c.name}", "at": u.where(c.line),
                "caller": f.qual, "callee_crates": sorted(owners), "dummies": dummies,
                "args": len(c.args),
            })
    out.sort(key=lambda r: (-len(r["dummies"]) / r["args"], r["at"]))
    return out


def stubs(ix: Index) -> list[dict]:
    out = [{"fn": f.qual, "at": u.where(f.line), "returns": f.stub, "trait": f.trait}
           for u, f in ix.ws.fns() if f.stub]
    out.sort(key=lambda r: (r["trait"] is None, r["at"]))
    return out
