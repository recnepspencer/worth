"""Catch cache probes and outer reads in inline memo callbacks."""
import re

from v2_guard_syntax import matching
from worth_app_guard.source import Finding

CALL = re.compile(r"\.\s*produce(?:_persisted)?\s*(?:::\s*<[^()]*>)?\s*\(")
# The reader, then the work of the request demanding it.
CALLBACK = re.compile(r",\s*(?:move\s+)?\|\s*(\w+)\s*,\s*\w+\s*\|")
PROBE = re.compile(r"\bErr\s*\([^;]*\bNotExecuted\b")
# Target bare local values. Constants and literal booleans are pure inputs.
PUT = re.compile(r"Ok\s*\(\s*(?!true\b|false\b)[a-z_]\w*\s*\)")
OUTER = re.compile(r"\b(pin|snapshot|session|home)\b")


def check(app):
    for source in app.sources:
        code = source.code
        for call in CALL.finditer(code):
            end = matching(code, call.end() - 1, "(", ")")
            callback = CALLBACK.search(code, call.end(), end)
            if not callback:
                continue
            body = code[callback.end():end].strip().rstrip(",").strip()
            if body.startswith("{") and body.endswith("}"):
                body = body[1:-1].strip()
            line = source.line(call.start())
            if callback[1] == "_" and (PROBE.match(body) or PUT.fullmatch(body)):
                yield Finding(source.path, line, "compute inside the memo callback, without a probe or put")
            if any(m[1] != callback[1] for m in OUTER.finditer(body)):
                yield Finding(source.path, line, "read through Confined inside the memo callback", "advisory")
