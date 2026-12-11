"""Discovery: deviant guard omissions (Engler-style belief mining).

When at least `MIN_CALLERS` distinct functions call one sink, and at least
`MIN_SUPPORT` of them also call the same guard (`check`, `require`, `admit`,
`verify_*`, ...), the code believes "this sink needs that guard first". The sink must be
defined exactly once among the crates its callers can see, and a guard
counts only when it comes before the caller's first call of the sink. A single
caller that skips it is the deviant worth reading. A guard counts when a
caller makes it directly or one call deep, through a uniquely named helper
of its own crate. A deviant is dropped when the guard is hoisted (every
function that calls the deviant, by name within its crate, calls the guard
itself) and when it is a same-named wrapper of the sink.
"""

from __future__ import annotations

import re

from refs import TRIVIAL, Index

MIN_CALLERS = 5
MIN_SUPPORT = 0.8
GUARD = re.compile(r"^(?:healthy|admit|visible|disclose|require|check|verify|open_view"
                   r"|(?:check|verify|require|admit)_\w+)$")


def deviants(ix: Index) -> list[dict]:
    callers: dict[tuple[str, str], dict] = {}   # (crate, sink) -> caller key -> (unit, fn, line)
    for (crate, name), sites in ix.calls.items():
        if name in TRIVIAL or GUARD.match(name) or not name[:1].islower():
            continue
        if sum(ix.defs.get((c, name), 0) for c in ix.ws.visible(crate)) != 1:
            continue
        group = callers.setdefault((crate, name), {})
        for u, f, line in sites:
            group.setdefault((u.rel, f.qual, f.line), (u, f, line))
    out = []
    for (crate, sink), group in sorted(callers.items()):
        k = len(group)
        if k < MIN_CALLERS:
            continue
        guards_of = {key: guards(ix, u.crate, f, sink) for key, (u, f, _) in group.items()}
        for guard in sorted(set().union(*guards_of.values())):
            holders = [key for key, gs in guards_of.items() if guard in gs]
            missing = [key for key in group if key not in holders]
            if len(missing) != 1 or len(holders) / k < MIN_SUPPORT:
                continue
            u, f, line = group[missing[0]]
            if f.name == sink or hoisted(ix, crate, f.name, guard):
                continue
            out.append({
                "sink": sink, "guard": guard, "crate": crate, "support": f"{len(holders)}/{k}",
                "outlier": f.qual, "at": u.where(line),
                "holders": [group[h][0].where(group[h][2]) for h in sorted(holders)[:3]],
            })
    out.sort(key=lambda r: (-int(r["support"].split("/")[1]), r["sink"], r["guard"]))
    return out


def guards(ix: Index, crate: str, f, sink: str) -> set[str]:
    """The guards `f` calls before its first call of `sink`, directly or one
    call deep through a uniquely named function of its own crate (a helper
    that checks first)."""
    first = min((c.index for c in f.calls if c.name == sink), default=0)
    out = set()
    for c in f.calls:
        if c.index >= first:
            continue
        if GUARD.match(c.name):
            out.add(c.name)
        elif c.kind != "macro" and ix.unique(crate, c.name):
            for g in ix.fns_named.get((crate, c.name), ()):
                out |= {d.name for d in g.calls if GUARD.match(d.name)}
    return out


def hoisted(ix: Index, crate: str, name: str, guard: str) -> bool:
    """Whether every caller of `name` in `crate` calls `guard` itself."""
    sites = ix.calls.get((crate, name), [])
    return bool(sites) and all(any(c.name == guard for c in f.calls) for _, f, _ in sites)
