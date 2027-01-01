"""Flag outer `pin` used inside a `.act(...)` closure (advisory).

Reading a pre-transaction `pin` inside `.act(` / `.try_act(` / `.act_checked(`
creates an untracked read-before-write dependency; read through the draft or
rely on a durable answer instead.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching
from worth_app_guard.app import App
from worth_app_guard.source import Finding

ACT_CALL = re.compile(r"\.\s*(?:try_)?act(?:_checked)?\s*(?:::\s*<[^()]*>)?\s*\(")
OUTER_PIN = re.compile(r"(?<!\.)\bpin\b(?!\s*:)")
LOCAL_PIN = re.compile(r"\blet\s+(?:mut\s+)?pin\b")
PARAM_IDENT = re.compile(r"\b(\w+)\b")


def find_top_level_closure(text: str) -> tuple[str, str] | None:
    """Return `(params, body)` for a top-level `|params| body` argument."""
    depth = 0
    i = 0
    n = len(text)
    while i < n:
        c = text[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth = max(0, depth - 1)
        elif depth == 0 and c == "|":
            if i + 1 < n and text[i + 1] == "|":
                return "", text[i + 2:]
            end = text.find("|", i + 1)
            if end != -1:
                return text[i + 1:end], text[end + 1:]
        i += 1
    return None


def check(app: App):
    for s in app.sources:
        code = s.code
        for call in ACT_CALL.finditer(code):
            open_paren = call.end() - 1
            close_paren = matching(code, open_paren, "(", ")")
            found = find_top_level_closure(code[open_paren + 1:close_paren])
            if found is None:
                continue
            params_src, body = found
            params = set(PARAM_IDENT.findall(params_src))
            if "pin" in params or LOCAL_PIN.search(body):
                continue
            if OUTER_PIN.search(body):
                yield Finding(
                    s.path,
                    s.line(call.start()),
                    "outer `pin` used inside `.act(` closure; read through the draft or `read_answer` instead",
                    "advisory",
                )
