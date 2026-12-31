"""Every computation an app starts is bounded and stoppable.

Refused: a budget with no work ceiling (`ExecutionBudget::new(None, ..)`,
`::UNLIMITED`, `::default()`), a token nothing can cancel
(`CancellationToken::never()`, `::default()`), and a `compute_job` run whose
closure never meters or polls its job (`.ask(..)`, `.work()`, `.check_stop`, `.charge`)
directly or through a function of the same file it calls.
"""
from __future__ import annotations

import re

from v2_guard_syntax import Fn, matching
from worth_app_guard.app import App
from worth_app_guard.source import Finding, enclosing_block

COMPUTE_JOB = re.compile(r"\.\s*compute_job\s*\(")
RUN = r"\s*\.\s*run\s*\("
METERED = re.compile(r"\.\s*(?:work\s*\(|ask\s*(?:::\s*<[^>]*>)?\s*\(|check_stop\b|charge\b)")
CLOSURE = re.compile(r"\s*(?:move\s*)?\|")
CALLED = re.compile(r"\b(\w+)\s*\(")
FN = re.compile(r"\bfn\s+(?P<name>\w+)")
LET = re.compile(r"\blet\s+(?:mut\s+)?(\w+)\b[^=;]*=[^;]*$")


def statement_start(code: str, k: int) -> int:
    return max(code.rfind(c, 0, k) for c in ";{}") + 1


def statement_end(code: str, k: int) -> int:
    depth = 0
    while k < len(code):
        if code[k] in "([{":
            depth += 1
        elif code[k] in ")]}":
            depth -= 1
            if depth < 0:
                return k
        elif code[k] == ";" and depth == 0:
            return k
        k += 1
    return k


def runs(code: str, call: re.Match[str]):
    """Offsets of the `(` of every `.run(` the job `call` makes: chained
    onto it, or on the `let` binding it initializes, within the block that
    binding lives in and outside any later rebinding's block."""
    end = statement_end(code, call.start())
    head = code[statement_start(code, call.start()):call.start()]
    chained = re.compile(RUN).search(code, matching(code, call.end() - 1, "(", ")"), end)
    if chained:
        yield chained.end() - 1
    elif bound := LET.search(head):
        name = re.escape(bound.group(1))
        block = enclosing_block(code, call.start())
        last = block[1] if block else len(code)
        rebinds = [(r.start(), enclosing_block(code, r.start()))
                   for r in re.compile(rf"\blet\s+(?:mut\s+)?{name}\b").finditer(code, end, last)]
        for m in re.compile(rf"\b{name}{RUN}").finditer(code, end, last):
            if not any(r < m.start() and (inner is None or inner[0] < m.start() < inner[1])
                       for r, inner in rebinds):  # a rebinding shadows to the end of its own block
                yield m.end() - 1


def metered(body: str, fns: dict[str, str]) -> bool:
    bodies = [body] + [fns[m.group(1)] for m in CALLED.finditer(body) if m.group(1) in fns]
    return any(METERED.search(b) for b in bodies)


def check(app: App):
    budget, token = app.names("ExecutionBudget"), app.names("CancellationToken")
    unbounded = [
        (budget, r"\s*::\s*new\s*\(\s*None\b", "a budget with no work ceiling"),
        (budget, r"\s*::\s*UNLIMITED\b", "an unlimited budget"),
        (budget, r"\s*::\s*default\s*\(\s*\)", "an unlimited (default) budget"),
        (token, r"\s*::\s*(?:never|default)\s*\(\s*\)", "a token nothing can cancel"),
    ]
    for s in app.sources:
        for names, suffix, what in unbounded:
            for m in names.finditer(s, suffix):
                yield Finding(s.path, s.line(m.start()), f"{what}; bound it and pass the caller's cancellation")
        fns = {}
        for m in FN.finditer(s.code):
            try:
                f = Fn(s.code, m)
            except ValueError:  # no parameter list: not a function item
                continue
            if f.body:
                fns[f.name] = s.code[f.body[0]:f.body[1]]
        for call in COMPUTE_JOB.finditer(s.code):
            for open_ in runs(s.code, call):
                arg = s.code[open_ + 1:matching(s.code, open_, "(", ")")]
                body = arg if CLOSURE.match(arg) else fns.get(arg.strip())
                if body is not None and not metered(body, fns):
                    yield Finding(s.path, s.line(open_), "`compute_job` run never meters or polls its job; "
                                                         "call `.ask(..)`, `.work()`, `.check_stop()` or `.charge(..)`")
