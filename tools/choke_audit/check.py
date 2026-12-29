"""`--check`: the hard gate over `chokepoints.json`.

Two rule families, both exact over the token stream (so prose, strings and
`#[cfg(test)]` items never count):

  confine   a protected primitive (a method call, a path, a construction,
            an import or a trait impl) appears only where an `allow` entry
            says it may: a crate, a directory, a file, or one function of
            a file. Every `allow` entry must still match something, so the
            manifest cannot go stale silently. A rule naming `files` looks
            only there: a `catch_all` rule keeps an exhaustive table free
            of `_`, of `..` (a rest pattern or a struct update) and of an
            arm binding whatever is left.
  seal      a choke point's own visibility stays at most `max`; `rustc`
            then proves nobody outside that scope reaches it, which is the
            real compile-time guarantee this gate keeps from eroding.

Paths match however they are qualified (`crate::a::Type::f`, a turbofish);
a one-segment rule skips `Type::f`, an associated item of another type.
A `use .. as` rename can still hide a path from a `path` rule: pair the
rule with a `use` rule where that matters.

This proves where code is written, not which function a call resolves to:
a resolved cross-trait call graph is a rust-analyzer or dylint job.
"""

from __future__ import annotations

import json
import pathlib
from collections.abc import Callable

from lexer import angle_end, matching
from patterns import in_pattern, pattern_context
from rust_ast import split_args
from workspace import Unit, Workspace, read_utf8, rust_files, unit as source_unit

VIS_RANK = {"private": 0, "restricted": 1, "pub(crate)": 2, "pub": 3}


def vis_rank(vis: str) -> int:
    """`pub(super)`, `pub(in ..)` and every other restricted form rank together."""
    return VIS_RANK.get(vis, VIS_RANK["restricted"])


def call_paren(tokens, k: int) -> bool:
    """Whether a call's `(` opens at `k`, past an optional turbofish `::<..>`."""
    if k + 1 < len(tokens) and tokens[k][1] == "::" and tokens[k + 1][1] == "<":
        k = angle_end(tokens, k + 1) + 1
    return k < len(tokens) and tokens[k][1] == "("


def qualified_by_type(tokens, i: int) -> bool:
    """Whether the name at `i` is written `Type::name` or `<T as X>::name`:
    an associated item, never the free function a one-segment rule names."""
    return i >= 2 and tokens[i - 1][1] == "::" and (
        tokens[i - 2][1][:1].isupper() or tokens[i - 2][1] == ">")


def path_at(tokens, i: int, segs: list[str]) -> int:
    """The index of the last of `segs` written as a `::` path starting at `i`, or -1."""
    for n, seg in enumerate(segs):
        k = i + 2 * n
        if k >= len(tokens) or tokens[k][1] != seg or tokens[k][0] != "id":
            return -1
        if n + 1 < len(segs) and (k + 1 >= len(tokens) or tokens[k + 1][1] != "::"):
            return -1
    return i + 2 * len(segs) - 2


# Lower-case words that are never a binding: keywords and path roots.
NOT_BINDINGS = frozenset({
    "ref", "mut", "box", "true", "false", "self", "crate", "super", "let", "for", "fn", "pub",
    "const", "impl", "use", "as", "where", "struct", "enum", "type", "mod", "static", "dyn",
    "if", "else", "match", "in", "move", "return", "while", "loop"})


def catch_all_at(tokens, i: int) -> bool:
    """Whether token `i` lets a table row go undecided: a `_`, a `..` or
    `..=`, or a binding (`other`, `_other`, guarded or parenthesized) in a
    match arm's or a `matches!` pattern. A `let` or `for` binding, a field
    label and a qualified path are not one."""
    kind, text, _ = tokens[i]
    if text in ("_", "..", "..="):
        return True
    if kind != "id" or not (text[:1].islower() or text[:1] == "_") or text in NOT_BINDINGS:
        return False
    if i > 0 and tokens[i - 1][1] in ("::", "."):
        return False
    if i + 1 < len(tokens) and tokens[i + 1][1] in ("::", ":", "(", "!"):
        return False
    return pattern_context(tokens, i, i + 1) == "arm"


def starts(m: dict) -> set[str]:
    """The identifiers a match of `m` can begin at; no other token can."""
    if m["kind"] == "path":
        return {segs[0] for segs in m["paths"]} | set(m.get("crate_paths", ()))
    return {m["type"]} if m["kind"] == "construct" else set(m["names"])


def needs(m: dict) -> set[str] | None:
    """Words a file's text must contain for `m` to match in it, or None when
    any file can match. Every token is a slice of the text, so a file lacking
    all of them is decided without parsing it."""
    kind = m["kind"]
    if kind == "catch_all":
        return None
    if kind == "use":
        return {m["path"][0]}
    return {m["trait"]} if kind == "trait_impl" else starts(m)


def hits(unit: Unit, m: dict) -> list[int]:
    """The token indexes (or, for imports and impls, lines) where `m` matches."""
    t, src, kind = unit.src.tokens, unit.src, m["kind"]
    out: list[int] = []
    if kind == "catch_all":
        return [i for i in range(len(t)) if src.live(i) and catch_all_at(t, i)]
    if kind == "use":
        want = tuple(m["path"])
        return [t[i][2] for i, paths in unit.live_imports
                if any(p[k:k + len(want)] == want for p in paths for k in range(len(p)))]
    if kind == "trait_impl":
        return [i.line for i in src.impls if i.trait == m["trait"]]
    roots = m.get("crate_paths", ())
    if roots:
        # Longer paths already match the leading `name::` below.
        out.extend(i for i, paths in unit.live_imports if any(len(p) == 1 and p[0] in roots for p in paths))
    idents = unit.live_idents
    for i in sorted(i for name in starts(m) for i in idents.get(name, ())):
        text = t[i][1]
        if kind == "method" and i > 0 and t[i - 1][1] == ".":
            if "receivers" in m and not (i >= 2 and t[i - 2][1] in m["receivers"]):
                continue
            if not call_paren(t, i + 1):
                continue
            if "unless_arg" in m:
                index, allowed_args = m["unless_arg"]["index"], m["unless_arg"]["equals"]
                paren = i + 1 if t[i + 1][1] == "(" else angle_end(t, i + 2) + 1
                args = split_args(t, paren, matching(t, paren))
                if index < len(args) and "".join(args[index]) in allowed_args:
                    continue
            out.append(i)
        elif kind == "path":
            if i > 0 and t[i - 1][1] in (".", "fn"):
                continue
            if text in roots and ((i + 1 < len(t) and t[i + 1][1] == "::")
                                  or (i >= 2 and t[i - 2][1] == "extern" and t[i - 1][1] == "crate")):
                out.append(i)
                continue
            for segs in m["paths"]:
                if len(segs) == 1 and qualified_by_type(t, i):
                    continue
                end = path_at(t, i, segs)
                if end >= 0 and (not m.get("call") or call_paren(t, end + 1)):
                    out.append(i)
                    break
        # Match method calls, qualified paths and function values alike.
        # The declaration itself is not a reference.
        elif kind == "reference" and (i == 0 or t[i - 1][1] != "fn"):
            if any(i >= 2 * (len(path) - 1) and path_at(t, i - 2 * (len(path) - 1), path) == i
                   for path in m.get("except_paths", ())):
                continue
            if not m.get("call") or call_paren(t, i + 1) or (i and t[i - 1][1] == "::"):
                out.append(i)
        elif kind == "ident":
            out.append(i)
        elif kind == "construct":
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


def confine_unit(unit: Unit, rule: dict) -> tuple[list[str], set[int]]:
    """What `rule` reports in one file, and which `allow` entries it uses.
    Only the file and the rule decide it, never another file."""
    crates, files = rule.get("crates"), rule.get("files")
    errors: list[str] = []
    used: set[int] = set()
    if not rule.get("workspace") and not unit.rel.startswith(f"crates/{unit.crate}/src/"):
        return errors, used
    if crates and unit.crate not in crates or files and unit.rel not in files:
        return errors, used
    words = needs(rule["match"])
    if words is not None and not any(word in unit.text for word in words):
        return errors, used
    line_kinds = rule["match"]["kind"] in ("use", "trait_impl")
    for h in hits(unit, rule["match"]):
        line = h if line_kinds else unit.src.tokens[h][2]
        fn = None if line_kinds else unit.src.enclosing(h)
        qual = fn.qual if fn else None
        ok = [n for n, e in enumerate(rule["allow"]) if allowed(e, unit, qual)]
        used.update(ok)
        if not ok:
            inside = f" (in `{qual}`)" if qual else ""
            errors.append(f"{unit.where(line)}: [{rule['id']}]{inside} {rule['why']}")
    return errors, used


def confine(unit: Unit, rules: list[dict]) -> list[tuple[list[str], set[int]]]:
    """What each rule reports in one file, and which `allow` entries it uses."""
    return [confine_unit(unit, rule) for rule in rules]


def memoized() -> Callable[[Unit, list[dict]], list[tuple[list[str], set[int]]]]:
    """`confine` for one manifest's rules, remembered per parsed file: a
    workspace that differs from an earlier one in a few files is scanned only
    in those, while every rule still aggregates the whole tree."""
    seen: dict[Unit, list[tuple[list[str], set[int]]]] = {}

    def scan(unit: Unit, rules: list[dict]) -> list[tuple[list[str], set[int]]]:
        if unit not in seen:
            seen[unit] = confine(unit, rules)
        return seen[unit]
    return scan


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


def include_consumers(ws: Workspace, manifest: dict, read=read_utf8, walk=rust_files) -> None:
    """Scan consumers once for workspace rules, parsing only candidate files."""
    names = {name for rule in manifest["confine"] if rule.get("workspace")
             for name in starts(rule["match"])}
    for root in ("crates", "packages", "courts"):
        for path in walk(ws.root / root):
            rel = path.relative_to(ws.root)
            if len(rel.parts) < 3 or (root == "crates" and rel.parts[2] == "src"):
                continue
            text = read(path)
            if any(name in text for name in names):
                ws.units.append(source_unit(rel.parts[1], rel.as_posix(), (), text))


def run(ws: Workspace, manifest: dict, scan=confine) -> list[str]:
    """Every error, in manifest and file order. `scan` is `confine`, or a
    `memoized` one for a caller that checks many nearly equal workspaces."""
    rules = manifest["confine"]
    found = [scan(unit, rules) for unit in ws.units]
    errors: list[str] = []
    for n, rule in enumerate(rules):
        used: set[int] = set()
        for per_rule in found:
            reported, spent = per_rule[n]
            errors.extend(reported)
            used |= spent
        errors.extend(f"tools/choke_audit/chokepoints.json: [{rule['id']}] allow entry "
                      f"{json.dumps(entry)} matches nothing; the manifest is stale"
                      for k, entry in enumerate(rule["allow"]) if k not in used)
    for seal in manifest["seals"]:
        check_seal(ws, seal, errors)
    return errors


def load_manifest(path: pathlib.Path) -> dict:
    return json.loads(path.read_text())
