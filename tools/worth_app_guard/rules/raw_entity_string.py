"""Refuse direct BoundedString fields on #[derive(WorthEntity)] structs.

Use Label<N> for human prose or #[derive(WorthScalar)] for validated domain
strings. SecretField<BoundedString<N>> and BlobField<...> stay allowed.
"""
from __future__ import annotations

import re

from v2_guard_syntax import matching, split_top
from worth_app_guard.app import App
from worth_app_guard.source import ATTRIBUTE, Finding

DERIVE = re.compile(r"#\s*\[\s*derive\s*\(([^)]*)\)\s*\]")
STRUCT = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(\w+)[^{;(]*\{")
FIELD = re.compile(r"(?s)^((?:#\s*\[.*?\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?(\w+)\s*:\s*(.*)$")
OPTION = re.compile(r"^(?:(?:\w+\s*::\s*)*)Option\s*<\s*(.*)\s*>$", re.S)
PATH_HEAD = re.compile(r"^(?:(?:\w+\s*::\s*)*)(\w+)(?:\s*<.*>)?$", re.S)


def unwrap_option(ty: str) -> str:
    text = ty.strip()
    while m := OPTION.fullmatch(text):
        text = m.group(1).strip()
    return text


def check(app: App):
    bounded = app.names("BoundedString")
    entities = app.names("WorthEntity")
    for s in app.sources:
        for d in DERIVE.finditer(s.code):
            if not any(
                re.match(r"\s*(?:,|$)", d.group(1)[m.end() - d.start(1):])
                for m in entities.finditer(s, "", d.start(1), d.end(1))
            ):
                continue
            k = d.end()
            while a := ATTRIBUTE.match(s.code, k):
                k = matching(s.code, a.end() - 1, "[", "]") + 1
            item = STRUCT.match(s.code, k)
            if not item:
                continue
            open_ = item.end() - 1
            offset = open_ + 1
            for field in split_top(s.code[open_ + 1:matching(s.code, open_)]):
                at = s.code.index(field, offset)
                offset = at + len(field)
                parts = FIELD.match(field)
                if not parts:
                    continue
                inner = unwrap_option(parts.group(3))
                head = PATH_HEAD.fullmatch(inner)
                if not head:
                    continue
                ty_name = head.group(1)
                name_offset = at + parts.start(3) + parts.group(3).find(ty_name)
                if bounded.visible(s, ty_name, name_offset):
                    yield Finding(
                        s.path,
                        s.line(at + parts.start(2)),
                        f"`{item.group(1)}.{parts.group(2)}: {' '.join(parts.group(3).split())}` "
                        "uses raw BoundedString directly on WorthEntity; use Label<N> for human "
                        "prose or #[derive(WorthScalar)] for a validated domain string",
                    )
