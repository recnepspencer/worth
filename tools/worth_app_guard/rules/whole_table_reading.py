"""A whole-table memo reading says why it reads whole tables.

`Reading::of(..)` and `Reading::whole_tables(..)` depend on every row of
the producer's tables, so any write to them invalidates the memo. Without a
`// worth-whole-table: <reason>` comment on its line or the line above, such
a reading is an advisory. Narrowing one with `.rows(..)` is always an error:
name the rows with `Reading::for_rows` instead.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching
from worth_app_guard.app import App, alternation
from worth_app_guard.source import Finding

JUSTIFIED = re.compile(r"//\s*worth-whole-table:\s*\S")
ROWS = re.compile(r"\s*\.\s*rows\s*\(")


def check(app: App):
    reading = alternation(app.names("Reading"))
    call = re.compile(rf"\b{reading}\s*::\s*(of|whole_tables)\s*\(")
    for s in app.sources:
        for m in call.finditer(s.code):
            line, ctor = s.line(m.start()), m.group(1)
            if ROWS.match(s.code, matching(s.code, m.end() - 1, "(", ")") + 1):
                yield Finding(s.path, line, f"`.rows(..)` on whole-table `Reading::{ctor}`; "
                                            "use `Reading::for_rows(inputs, rows)`")
            elif not any(s.comment_marker(n, JUSTIFIED) for n in (line, line - 1) if n > 0):
                yield Finding(s.path, line, f"`Reading::{ctor}` reads whole tables; say why in a "
                                            "`// worth-whole-table: <reason>` comment", "advisory")
