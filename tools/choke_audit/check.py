"""`--check`: the hard gate over `chokepoints.json`.

Two rule families, both exact over the token stream (so prose, strings and
`#[cfg(test)]` items never count):

  confine   a protected primitive (a method call, a path, a construction,
            an import or a trait impl) appears only where an `allow` entry
            says it may: a crate, a directory, a file, or one function of
            a file. Every `allow` entry must still match something, so the
            manifest cannot go stale silently.
  seal      a choke point's own visibility stays at most `max`; `rustc`
            then proves nobody outside that scope reaches it, which is the
            real compile-time guarantee this gate keeps from eroding.

This proves where code is written, not which function a call resolves to:
a resolved cross-trait call graph is a rust-analyzer or dylint job.
"""

from __future__ import annotations

import json
import pathlib

from lexer import matching
from rust_ast import split_args
from workspace import Unit, Workspace

VIS_RANK = {"private": 0, "restricted": 1, "pub(crate)": 2, "pub": 3}
PATTERN_TOKENS = frozenset({",", "|", "_", "..", "..=", "@", "&", "::", "(", ")", "[", "]", "ref", "mut"})
PATTERN_ENDS = frozenset({"=>", "=", "if", "in"})


def vis_rank(vis: str) -> int:
    """`pub(super)`, `pub(in ..)` and every other restricted form rank together."""
    return VIS_RANK.get(vis, VIS_RANK["restricted"])


def openers(tokens, start: int) -> list[str]:
    """The brackets enclosing `start`, innermost first, up to its statement."""
    out, depth = [], 0
    for k in range(start - 1, -1, -1):
        text = tokens[k][1]
        if text in (")", "]", "}"):
            depth += 1
        elif text in ("(", "[", "{"):
            if depth == 0:
                out.append(text)
                if text == "{":
                    return out
            else:
                depth -= 1
        elif text == ";" and depth == 0:
            return out
    return out


def in_pattern(tokens, start: int, end: int) -> bool:
    """Whether the path `tokens[start:end]` sits in a pattern (a match arm,
    `let`/`if let`, an alternative or `matches!`), where it is matched, not
    built. Forward, the pattern's own tokens run on to `=>`, `=`, a guard
    `if` or a `for .. in`, crossing a `,` only inside a tuple or slice;
    backward, an enclosing `matches!(x, ..)` counts."""
    encl = openers(tokens, start)
    i, level = end, 0
    while i < len(tokens):
        kind, text, _ = tokens[i]
        if text in PATTERN_ENDS:
            return True
        if kind == "p" and text in ("(", "["):
            i = matching(tokens, i) + 1
            continue
        if kind == "p" and text in (")", "]"):
            level += 1
        elif kind == "p" and text == ",":
            if level >= len(encl) or encl[level] == "{":
                break
        elif not (kind in ("id", "num", "str", "chr", "lt") or text in PATTERN_TOKENS):
            break
        i += 1
    if encl and encl[0] == "(":
        k = start - 1
        depth, commas = 0, 0
        while k >= 0:
            text = tokens[k][1]
            if text in (")", "]", "}"):
                depth += 1
            elif text in ("(", "[", "{"):
                if depth == 0:
                    break
                depth -= 1
            elif text == "," and depth == 0:
                commas += 1
            k -= 1
        return commas > 0 and k >= 2 and [t[1] for t in tokens[k - 2:k]] == ["matches", "!"]
    return False


def path_at(tokens, i: int, segs: list[str]) -> int:
    """The index of the last of `segs` written as a `::` path starting at `i`, or -1."""
    for n, seg in enumerate(segs):
        k = i + 2 * n
        if k >= len(tokens) or tokens[k][1] != seg or tokens[k][0] != "id":
            return -1
        if n + 1 < len(segs) and (k + 1 >= len(tokens) or tokens[k + 1][1] != "::"):
            return -1
    return i + 2 * len(segs) - 2


def hits(unit: Unit, m: dict) -> list[int]:
    """The token indexes (or, for imports and impls, lines) where `m` matches."""
    t, src, kind = unit.src.tokens, unit.src, m["kind"]
    out: list[int] = []
    if kind == "use":
        want = m["path"]
        return [u.line for u in src.uses
                if any(list(u.path[k:k + len(want)]) == want for k in range(len(u.path)))]
    if kind == "trait_impl":
        return [i.line for i in src.impls if i.trait == m["trait"]]
    for i, (tk, text, line) in enumerate(t):
        if tk != "id" or not src.live(i):
            continue
        if kind == "method" and text in m["names"] and i > 0 and t[i - 1][1] == ".":
            if "receivers" in m and not (i >= 2 and t[i - 2][1] in m["receivers"]):
                continue
            if i + 1 >= len(t) or t[i + 1][1] != "(":
                continue
            if "arg_starts" in m:
                args = split_args(t, i + 1, matching(t, i + 1))
                if not any(a and a[0] in m["arg_starts"] for a in args):
                    continue
            out.append(i)
        elif kind == "path":
            if i > 0 and t[i - 1][1] in ("::", ".", "fn"):
                continue
            for segs in m["paths"]:
                end = path_at(t, i, segs)
                if end >= 0 and (not m.get("call") or end + 1 < len(t) and t[end + 1][1] == "("):
                    out.append(i)
                    break
        elif kind == "ident" and text in m["names"]:
            out.append(i)
        elif kind == "construct" and text == m["type"]:
            if i + 2 < len(t) and t[i + 1][1] == "::" and t[i + 2][1] in m["variants"]:
                if not in_pattern(t, i, i + 3):
                    out.append(i)
    return out


def allowed(entry: dict, unit: Unit, fn_qual: str | None) -> bool:
    if "crate" in entry and unit.crate != entry["crate"]:
        return False
    if "dir" in entry and not unit.rel.startswith(entry["dir"].rstrip("/") + "/"):
        return False
    if "file" in entry and unit.rel != entry["file"]:
        return False
    return "fn" not in entry or fn_qual == entry["fn"]


def check_confine(ws: Workspace, rule: dict, errors: list[str]) -> None:
    crates = rule.get("crates")
    used = [0] * len(rule["allow"])
    for unit in ws.units:
        if crates and unit.crate not in crates:
            continue
        line_kinds = rule["match"]["kind"] in ("use", "trait_impl")
        for h in hits(unit, rule["match"]):
            line = h if line_kinds else unit.src.tokens[h][2]
            fn = None if line_kinds else unit.src.enclosing(h)
            qual = fn.qual if fn else None
            ok = [n for n, e in enumerate(rule["allow"]) if allowed(e, unit, qual)]
            for n in ok:
                used[n] += 1
            if not ok:
                inside = f" (in `{qual}`)" if qual else ""
                errors.append(f"{unit.where(line)}: [{rule['id']}]{inside} {rule['why']}")
    for n, count in enumerate(used):
        if count == 0:
            errors.append(f"tools/choke_audit/chokepoints.json: [{rule['id']}] allow entry "
                          f"{json.dumps(rule['allow'][n])} matches nothing; the manifest is stale")


def seal_vis(unit: Unit, item: str) -> tuple[str, int] | None:
    """The declared visibility and line of `Type`, `Type.field`, `Type::fn` or `fn`."""
    if "." in item:
        owner, fld = item.split(".", 1)
        for td in unit.src.types:
            if td.name == owner:
                for name, vis, _ in td.fields:
                    if name == fld:
                        return vis, td.line
        return None
    owner, _, name = item.rpartition("::")
    for f in unit.src.fns:
        if f.name == name and (f.owner or "") == owner:
            return f.vis, f.line
    if not owner:
        for td in unit.src.types:
            if td.name == name:
                return td.vis, td.line
    return None


def check_seal(ws: Workspace, seal: dict, errors: list[str]) -> None:
    unit = next((u for u in ws.units if u.rel == seal["file"]), None)
    found = seal_vis(unit, seal["item"]) if unit else None
    if found is None:
        errors.append(f"{seal['file']}: [{seal['id']}] sealed item `{seal['item']}` no longer exists; "
                      "update tools/choke_audit/chokepoints.json")
        return
    vis, line = found
    if vis_rank(vis) > vis_rank(seal["max"]):
        errors.append(f"{seal['file']}:{line}: [{seal['id']}] `{seal['item']}` is `{vis}`, wider than its "
                      f"seal `{seal['max']}`: {seal['why']}")


def run(ws: Workspace, manifest: dict) -> list[str]:
    errors: list[str] = []
    for rule in manifest["confine"]:
        check_confine(ws, rule, errors)
    for seal in manifest["seals"]:
        check_seal(ws, seal, errors)
    return errors


def load_manifest(path: pathlib.Path) -> dict:
    return json.loads(path.read_text())
