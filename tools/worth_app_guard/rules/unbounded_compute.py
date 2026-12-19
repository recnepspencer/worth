"""Every computation an app starts is bounded and stoppable.

Refused: a budget with no work ceiling (`ExecutionBudget::new(None, ..)`,
`::UNLIMITED`, `::default()`), a token nothing can cancel
(`CancellationToken::never()`, `::default()`), and a `compute_job` run whose
closure never meters or polls its job (`.work()`, `.check_stop`, `.charge`)
directly or through a function of the same file it calls.
"""
from __future__ import annotations

import re

from v2_guard_syntax import Fn, matching
from worth_app_guard.app import App, alternation
from worth_app_guard.source import Finding

COMPUTE_JOB = re.compile(r"\.\s*compute_job\s*\(")
RUN = r"\s*\.\s*run\s*\("
METERED = re.compile(r"\.\s*(?:work\s*\(|check_stop\b|charge\b)")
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
    onto it, or on the `let` binding it initializes."""
    end = statement_end(code, call.start())
    head = code[statement_start(code, call.start()):call.start()]
    chained = re.compile(RUN).search(code, matching(code, call.end() - 1, "(", ")"), end)
    if chained:
        yield chained.end() - 1
    elif bound := LET.search(head):
        for m in re.finditer(rf"\b{bound.group(1)}{RUN}", code[end:]):
            yield end + m.end() - 1


def metered(body: str, fns: dict[str, str]) -> bool:
    bodies = [body] + [fns[m.group(1)] for m in CALLED.finditer(body) if m.group(1) in fns]
    return any(METERED.search(b) for b in bodies)


def check(app: App):
    budget = alternation(app.names("ExecutionBudget"))
    token = alternation(app.names("CancellationToken"))
    unbounded = [
        (re.compile(rf"\b{budget}\s*::\s*new\s*\(\s*None\b"), "a budget with no work ceiling"),
        (re.compile(rf"\b{budget}\s*::\s*UNLIMITED\b"), "an unlimited budget"),
        (re.compile(rf"\b{budget}\s*::\s*default\s*\(\s*\)"), "an unlimited (default) budget"),
        (re.compile(rf"\b{token}\s*::\s*(?:never|default)\s*\(\s*\)"), "a token nothing can cancel"),
    ]
    for s in app.sources:
        for pattern, what in unbounded:
            for m in pattern.finditer(s.code):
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
                                                         "call `.work()`, `.check_stop()` or `.charge(..)`")
