"""Only the composition root may build a second authority over a home.

Outside the manifest's `composition_root`, refused: a struct (braced, tuple,
generic or multiline) that keeps a shared `Home` handle (`Arc<..Home..>` or
`Weak<..Home..>`, through any path, rename of `Arc`, `Weak` or `Home`, or
alias of the handle) beside a `PinnedSnapshot` or `Session`, and an
`impl Deref` whose `Target` is one of those views. Either lets code reach
the home's authority around the session it was handed.
"""
from __future__ import annotations

import re

from v2_guard_syntax import angle_end, matching
from worth_app_guard.app import App
from worth_app_guard.names import Names, resolve
from worth_app_guard.source import Finding, Source

STRUCT = re.compile(r"\bstruct\s+(\w+)\s*")
DEREF = re.compile(r"\bimpl\b[^{;]*?\bDeref\s+for\b[^{;]*\{")
TARGET = re.compile(r"\btype\s+Target\s*=([^;]*);")


class Handles:
    """Names in scope for a shared home handle and for a session or snapshot."""

    def __init__(self, app: App):
        self.pointer, self.home = app.names("Arc", "Weak"), app.names("Home")
        self.view = resolve(app.sources, frozenset({"PinnedSnapshot", "Session"}),
                            lambda names, s, a, b: names.any(s, a, b))
        self.shared = resolve(app.sources, frozenset(), self.shares_home)

    def shares_home(self, shared: Names, s: Source, start: int, end: int) -> bool:
        if shared.any(s, start, end):
            return True
        for m in self.pointer.finditer(s, r"\s*<", start, end):
            if self.home.any(s, m.end(), angle_end(s.code, m.end() - 1)):
                return True
        return False


def struct_body(code: str, m: re.Match[str]) -> tuple[int, int]:
    k = m.end()
    if code.startswith("<", k):
        k = angle_end(code, k) + 1
    while k < len(code) and code[k].isspace():
        k += 1
    if code.startswith("(", k):
        return k, matching(code, k, "(", ")") + 1
    brace, semi = code.find("{", k), code.find(";", k)
    if brace < 0 or 0 <= semi < brace:
        return k, k
    return brace, matching(code, brace) + 1


def check(app: App):
    handles = Handles(app)
    for s in app.sources:
        if app.policy.in_composition_root(s.path):
            continue
        for m in STRUCT.finditer(s.code):
            a, b = struct_body(s.code, m)
            if handles.shares_home(handles.shared, s, a, b) and handles.view.any(s, a, b):
                yield Finding(s.path, s.line(m.start()),
                              f"`{m.group(1)}` keeps a shared Home beside a PinnedSnapshot/Session; "
                              "hold the session you were handed, or move it to the composition root")
        for m in DEREF.finditer(s.code):
            target = TARGET.search(s.code, m.end() - 1, matching(s.code, m.end() - 1) + 1)
            if target and handles.view.any(s, target.start(1), target.end(1)):
                yield Finding(s.path, s.line(m.start()),
                              "`Deref` to a PinnedSnapshot/Session outside the composition root")
