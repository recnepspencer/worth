"""A whole-table memo reading says why it reads whole tables.

`Reading::of(..)` and `Reading::whole_tables(..)` depend on every row of
the producer's tables, so any write to them invalidates the memo. Without a
`// worth-whole-table: <reason>` comment on its line or the line above, such
a reading is an advisory. Narrowing one with `.rows(..)` anywhere along its
builder chain (`Reading::of(..).seed(..).rows(..)`) is always an error:
name the rows with `Reading::for_rows` instead.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching
from worth_app_guard.app import App
from worth_app_guard.source import Finding

JUSTIFIED = re.compile(r"//\s*worth-whole-table:\s*\S")
# One link of a builder chain: `?` then `.method(` or `.method::<T>(`.
LINK = re.compile(r"\s*(?:\?\s*)*\.\s*(\w+)\s*(?:::\s*<[^()]*>\s*)?\(")


def chain(code: str, close: int) -> list[str]:
    """The methods called in the builder chain after the paren at `close`."""
    methods = []
    while link := LINK.match(code, close + 1):
        methods.append(link.group(1))
        close = matching(code, link.end() - 1, "(", ")")
    return methods


def check(app: App):
    reading = app.names("Reading")
    for s in app.sources:
        for m in reading.finditer(s, r"\s*::\s*(?P<ctor>of|whole_tables)\s*\("):
            line, ctor = s.line(m.start()), m.group("ctor")
            if "rows" in chain(s.code, matching(s.code, m.end() - 1, "(", ")")):
                yield Finding(s.path, line, f"`.rows(..)` on whole-table `Reading::{ctor}`; "
                                            "use `Reading::for_rows(inputs, rows)`")
            elif not any(s.comment_marker(n, JUSTIFIED) for n in (line, line - 1) if n > 0):
                yield Finding(s.path, line, f"`Reading::{ctor}` reads whole tables; say why in a "
                                            "`// worth-whole-table: <reason>` comment", "advisory")
