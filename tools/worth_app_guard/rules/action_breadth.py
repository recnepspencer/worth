"""Suggest review of actions writing eight or more distinct rows."""
import re

from v2_guard_syntax import split_top
from worth_app_guard.source import Finding


def check(app):
    for source in app.sources:
        for writes in re.finditer(r"#\s*\[\s*worth\s*\([^\]]*?\bwrites\s*\(([^()]*)\)", source.code):
            rows = {entry.split("::")[0].strip() for entry in split_top(writes[1]) if entry}
            if len(rows) >= 8:
                yield Finding(source.path, source.line(writes.start()),
                              f"writes {len(rows)} row types; review the action's authority", "advisory")
