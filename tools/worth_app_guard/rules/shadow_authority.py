"""Only the composition root may build a second authority over a home.

Outside the manifest's `composition_root`, refused: a struct (braced, tuple,
generic or multiline) that keeps a shared `Home` handle (`Arc<..Home..>` or
`Weak<..Home..>`, any path, alias or rename) beside a `PinnedSnapshot` or
`Session`, and an `impl Deref` whose `Target` is one of those views. Either
lets code reach the home's authority around the session it was handed.
"""
from __future__ import annotations

import re

from v2_guard_syntax import angle_end, impl_ranges, matching
from worth_app_guard.app import App, alternation
from worth_app_guard.source import Finding

SHARED = re.compile(r"\b(?:Weak|Arc)\s*<")
TYPE_ALIAS = re.compile(r"\btype\s+(\w+)\b[^=;]*=([^;]*);")
STRUCT = re.compile(r"\bstruct\s+(\w+)\s*")
DEREF = re.compile(r"\bimpl\b[^{;]*?\bDeref\s+for\b[^{;]*\{")
TARGET = re.compile(r"\btype\s+Target\s*=([^;]*);")


class Names:
    def __init__(self, app: App):
        self.home = re.compile(rf"\b{alternation(app.names('Home'))}\b")
        self.view = app.names("PinnedSnapshot") | app.names("Session")
        self.shared: set[str] = set()
        aliases = []
        for s in app.sources:
            impls = impl_ranges(s.code, r"\w+")  # associated types such as `Target` are not aliases
            aliases += [m.groups() for m in TYPE_ALIAS.finditer(s.code)
                        if not any(a <= m.start() <= b for a, b in impls)]
        while True:
            shared = {n for n, rhs in aliases if self.holds_home(rhs)}
            view = {n for n, rhs in aliases if self.holds_view(rhs)}
            if shared <= self.shared and view <= self.view:
                return
            self.shared |= shared
            self.view |= view

    def holds_home(self, text: str) -> bool:
        if self.shared and re.search(rf"\b{alternation(frozenset(self.shared))}\b", text):
            return True
        return any(self.home.search(text, m.end(), angle_end(text, m.end() - 1))
                   for m in SHARED.finditer(text))

    def holds_view(self, text: str) -> bool:
        return bool(re.search(rf"\b{alternation(frozenset(self.view))}\b", text))


def struct_body(code: str, m: re.Match[str]) -> str:
    k = m.end()
    if code.startswith("<", k):
        k = angle_end(code, k) + 1
    while k < len(code) and code[k].isspace():
        k += 1
    if code.startswith("(", k):
        return code[k:matching(code, k, "(", ")") + 1]
    brace, semi = code.find("{", k), code.find(";", k)
    if brace < 0 or 0 <= semi < brace:
        return ""
    return code[brace:matching(code, brace) + 1]


def check(app: App):
    names = Names(app)
    for s in app.sources:
        if app.policy.in_composition_root(s.path):
            continue
        for m in STRUCT.finditer(s.code):
            body = struct_body(s.code, m)
            if names.holds_home(body) and names.holds_view(body):
                yield Finding(s.path, s.line(m.start()),
                              f"`{m.group(1)}` keeps a shared Home beside a PinnedSnapshot/Session; "
                              "hold the session you were handed, or move it to the composition root")
        for m in DEREF.finditer(s.code):
            body = s.code[m.end() - 1:matching(s.code, m.end() - 1) + 1]
            target = TARGET.search(body)
            if target and names.holds_view(target.group(1)):
                yield Finding(s.path, s.line(m.start()),
                              "`Deref` to a PinnedSnapshot/Session outside the composition root")
