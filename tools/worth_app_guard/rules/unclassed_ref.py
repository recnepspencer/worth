"""Flag each EntityRef field lacking a link, class owner or weak posture."""
from __future__ import annotations

import re

from v2_guard_syntax import matching, split_top
from worth_app_guard.app import App
from worth_app_guard.source import ATTRIBUTE, Finding

DERIVE = re.compile(r"#\s*\[\s*derive\s*\(([^)]*)\)\s*\]")
STRUCT = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(\w+)[^{;(]*\{")
VIA = re.compile(r"\bvia\s*=\s*(\w+)")
PATH = r"(?:::)?\w+(?:\s*::\s*\w+)*"
OWNER = re.compile(r"\bdisclosed_with\s*=\s*(" + PATH + ")")
PART = re.compile(r"\bpart_of\s*=\s*(" + PATH + ")")
SUBJECT = re.compile(r"\banswers\s*=")
DIRECT = re.compile(r"(?:(?:\w+)?::)*EntityRef\s*<\s*(" + PATH + r")\s*>")
FIELD = re.compile(r"(?s)^((?:#\s*\[.*?\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?(\w+)\s*:\s*(.*)$")


def check(app: App):
    entity_ref = app.names("EntityRef")
    schema = app.names("WorthEntity", "WorthRelation")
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
            header = s.code[block:open_]
            owner, via = OWNER.search(header), VIA.search(header)
            part, subject = PART.search(header), bool(SUBJECT.search(header))
            offset = open_ + 1
            for field in split_top(s.code[open_ + 1:matching(s.code, open_)]):
                at = s.code.index(field, offset)
                offset = at + len(field)
                parts = FIELD.match(field)
                if not parts or not any(entity_ref.finditer(s, r"\s*<", at + parts.start(3), offset)):
                    continue
                attrs, name, ty = parts.groups()
                if re.search(r"\b(?:link|weak_ref)\s*=|\bfk\s*\(", attrs):
                    continue
                # WorthSchema supplies the posture for the bare answer
                # subject and the one direct reference to a part's answer.
                direct = DIRECT.fullmatch(ty)
                if direct and subject and not re.search(r"\b(?:answer|evidence)\b", attrs):
                    subject = False
                    continue
                if direct and part and "".join(direct[1].split()) == "".join(part[1].split()):
                    part = None
                    continue
                if owner and (name == via[1] if via else
                              direct and "".join(direct[1].split()) == "".join(owner[1].split())):
                    continue
                yield Finding(s.path, s.line(at + parts.start(2)),
                              f"`{item.group(1)}.{parts.group(2)}: {' '.join(parts.group(3).split())}` "
                              "needs a relation link, disclosure owner or justified weak_ref", "advisory")
