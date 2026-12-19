"""A schema row that references another entity says how it is disclosed.

Advisory: a `#[derive(WorthSchema)]` struct with an `EntityRef<..>` field
and no `disclosed_with = Owner` lets the reference's row be disclosed on
its own. `#[worth(independent_disclosure)]` on the struct or field records
that choice and silences the advisory; it is never required.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching, split_top
from worth_app_guard.app import App, alternation
from worth_app_guard.source import ATTRIBUTE, Finding

DERIVE = re.compile(r"#\s*\[\s*derive\s*\(([^)]*)\)\s*\]")
STRUCT = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(\w+)[^{;(]*\{")
WORTH_ATTR = re.compile(r"#\s*\[\s*worth\s*\(")
FIELD = re.compile(r"(?s)^((?:#\s*\[.*?\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?(\w+)\s*:\s*(.*)$")


def worth_attrs(text: str) -> str:
    """The raw-code text of every `#[worth(..)]` attribute in `text`."""
    return " ".join(text[m.end():matching(text, m.end() - 1, "(", ")")] for m in WORTH_ATTR.finditer(text))


def check(app: App):
    entity_ref = re.compile(rf"\b{alternation(app.names('EntityRef'))}\s*<")
    schema = alternation(app.names("WorthSchema"))
    for s in app.sources:
        for d in DERIVE.finditer(s.code):
            if not re.search(rf"(?:^|[\s,:]){schema}\s*(?:,|$)", d.group(1).strip()):
                continue
            k = d.end()
            while a := ATTRIBUTE.match(s.code, k):
                k = matching(s.code, a.end() - 1, "[", "]") + 1
            item = STRUCT.match(s.code, k)
            if not item:
                continue
            open_ = item.end() - 1
            block = max(s.code.rfind(c, 0, d.start()) for c in ";{}") + 1
            struct_attrs = worth_attrs(s.code[block:open_])
            if re.search(r"\bdisclosed_with\b|\bindependent_disclosure\b", struct_attrs):
                continue
            offset = open_ + 1
            for field in split_top(s.code[open_ + 1:matching(s.code, open_)]):
                at = s.code.index(field, offset)
                offset = at + len(field)
                parts = FIELD.match(field)
                if not parts or not entity_ref.search(parts.group(3)):
                    continue
                if re.search(r"\bindependent_disclosure\b", worth_attrs(parts.group(1))):
                    continue
                yield Finding(s.path, s.line(at + field.index(parts.group(2))),
                              f"`{item.group(1)}.{parts.group(2)}: {' '.join(parts.group(3).split())}` "
                              "has no `disclosed_with`: its row is disclosed on its own", "advisory")
