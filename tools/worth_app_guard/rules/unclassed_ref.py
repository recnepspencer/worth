"""A schema row that references another entity says how it is disclosed.

Advisory: a `#[derive(WorthSchema)]` struct with an `EntityRef<..>` field
and no `disclosed_with = Owner` lets the referenced row be disclosed on its
own. It never fails a run unless `--strict-advisories` is passed.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching, split_top
from worth_app_guard.app import App
from worth_app_guard.source import ATTRIBUTE, Finding

DERIVE = re.compile(r"#\s*\[\s*derive\s*\(([^)]*)\)\s*\]")
STRUCT = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(\w+)[^{;(]*\{")
DISCLOSED_WITH = re.compile(r"#\s*\[\s*worth\s*\([^\]]*\bdisclosed_with\b")
FIELD = re.compile(r"(?s)^((?:#\s*\[.*?\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?(\w+)\s*:\s*(.*)$")


def check(app: App):
    entity_ref, schema = app.names("EntityRef"), app.names("WorthSchema")
    for s in app.sources:
        for d in DERIVE.finditer(s.code):
            if not any(re.match(r"\s*(?:,|$)", d.group(1)[m.end() - d.start(1):])
                       for m in schema.finditer(s, "", d.start(1), d.end(1))):
                continue
            k = d.end()
            while a := ATTRIBUTE.match(s.code, k):
                k = matching(s.code, a.end() - 1, "[", "]") + 1
            item = STRUCT.match(s.code, k)
            if not item:
                continue
            open_ = item.end() - 1
            block = max(s.code.rfind(c, 0, d.start()) for c in ";{}") + 1
            if DISCLOSED_WITH.search(s.code, block, open_):
                continue
            offset = open_ + 1
            for field in split_top(s.code[open_ + 1:matching(s.code, open_)]):
                at = s.code.index(field, offset)
                offset = at + len(field)
                parts = FIELD.match(field)
                if not parts or not any(entity_ref.finditer(s, r"\s*<", at + parts.start(3), offset)):
                    continue
                yield Finding(s.path, s.line(at + parts.start(2)),
                              f"`{item.group(1)}.{parts.group(2)}: {' '.join(parts.group(3).split())}` "
                              "has no `disclosed_with`: its row is disclosed on its own", "advisory")
