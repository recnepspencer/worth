"""Flag Draft appearing inside any Fn, FnMut, FnOnce, or fn(...) type (error).

Phase 7.2: passing Draft inside higher-order closures or function pointers
smuggles mutable transaction authority past installed actions and obscures
transaction boundaries.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching
from worth_app_guard.app import App
from worth_app_guard.source import Finding

FN_TRAIT = re.compile(r"\b(?:Fn(?:Mut|Once)?|fn)\s*\(")
ARROW = re.compile(r"\s*->\s*")


def return_end(code: str, start: int) -> int:
    """End of a `-> RetType` clause up to the enclosing delimiter."""
    depth_angle = depth_paren = depth_bracket = 0
    i = start
    n = len(code)
    while i < n:
        c = code[i]
        if c == "<":
            depth_angle += 1
        elif c == ">":
            if depth_angle == 0:
                return i
            depth_angle -= 1
        elif c == "(":
            depth_paren += 1
        elif c == ")":
            if depth_paren == 0:
                return i
            depth_paren -= 1
        elif c == "[":
            depth_bracket += 1
        elif c == "]":
            if depth_bracket == 0:
                return i
            depth_bracket -= 1
        elif depth_angle == depth_paren == depth_bracket == 0:
            if c in ",;+{":
                return i
            if code.startswith("where", i) and (i == 0 or not code[i - 1].isalnum()):
                return i
        i += 1
    return n


def check(app: App):
    draft = app.names("Draft")
    for s in app.sources:
        code = s.code
        for m in FN_TRAIT.finditer(code):
            open_paren = m.end() - 1
            close_paren = matching(code, open_paren, "(", ")")
            span_end = close_paren + 1
            if ret := ARROW.match(code, span_end):
                span_end = return_end(code, ret.end())
            if draft.any(s, open_paren, span_end):
                yield Finding(
                    s.path,
                    s.line(m.start()),
                    "Draft inside Fn/FnMut/FnOnce or fn(...) type; pass &mut Draft directly to a concrete helper instead",
                    "error",
                )
