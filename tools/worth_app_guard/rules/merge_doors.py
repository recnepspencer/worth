"""Disclosed field dispatch and the application's named merge publication doors."""
import re
from itertools import chain

from worth_app_guard.app import App
from worth_app_guard.source import Finding, enclosing_block

FIELDS = r"\bfield_conflicts\s*\(\s*\)"
VALUE = r'(?:\b(?:\w+\s*::\s*)*ROW_NAME\b|(?:r#*)?"\s*"#*)'
SELECTED = rf"{FIELDS}\s*(?:\[[^\]]+\]|\.\s*(?:first|last)\(\)\s*\?)"
MEMBER = rf"\b({SELECTED}|\w+)\s*\.\s*(?:row|field)\b"
COMPARE = re.compile(rf"{MEMBER}\s*[!=]=\s*{VALUE}|{VALUE}\s*[!=]=\s*{MEMBER}")
CHOOSER = re.compile(r"\bchoose_field\s*\(")
PUBLICATION = re.compile(r"(?:\b(?:ref_transaction|merge_branch)|\.\s*(?:merge|land))\s*\(")


def conflicts(app, source):
    """Name typed parameters, loop variables, selections and iterator closures."""
    code = source.code
    for m in app.names("FieldConflict").finditer(source):
        prefix = re.search(r"(\w+)\s*:\s*(?:&\s*(?:'\w+\s*)?(?:mut\s+)?)?(?:\w+::)*$", code[:m.start()])
        if prefix:
            yield prefix[1], m.end()
    for m in re.finditer(rf"\blet\s+(?:Some\s*\(|\[)\s*&?(\w+)\s*[)\]]\s*=\s*[^;{{}}]*?\.{FIELDS}", code):
        yield m[1], m.end()
    for group in re.finditer(rf"\blet\s+(\w+)\s*=\s*&?\w+\.{FIELDS}\s*;", code):
        end = (enclosing_block(code, group.start()) or (0, len(code)))[1]
        rows = rf"\b{re.escape(group[1])}\b"
        for m in re.compile(rf"\bfor\s+&?(\w+)\s+in\s+&?{rows}").finditer(code, group.end(), end):
            yield m[1], m.end()
        for m in re.compile(rf"{rows}\s*\.iter\(\)[^;{{}}]*?\|\s*&*(\w+)\s*\|").finditer(code, group.end(), end):
            yield m[1], m.end()
    for m in re.finditer(rf"\b(?:for|let)\s+&?(\w+)\s*(?:in\b|=)[^;{{}}]*?\.{FIELDS}", code):
        yield m[1], m.end()
    for m in re.finditer(rf"{FIELDS}[^;{{}}]*?\|\s*&*(\w+)\s*\|", code):
        yield m[1], m.end()


def conflict_ladder(app: App):
    for source in app.sources:
        code = source.code
        for m in CHOOSER.finditer(code):
            yield Finding(source.path, source.line(m.start()), "choose a disclosed conflict through its review")
        bindings = list(conflicts(app, source))
        for m in COMPARE.finditer(code):
            name = m[1] or m[2]
            if re.fullmatch(SELECTED, name) or any(var == name and start <= m.start()
                   and not re.search(r"\bfn\s+\w+", code[start:m.start()])
                   and (enclosing_block(code, start) or (0, len(code)))[1] >= m.start()
                   for var, start in bindings):
                yield Finding(source.path, source.line(m.start()), "match FieldConflict with .is(field)")


def landing_door(app: App):
    transactions = app.names("RefTransaction", "SessionBranches", "Intakes")
    for source in app.sources:
        if source.path in app.policy.landing_doors:
            continue
        associated = transactions.finditer(source, r"\s*::\s*(?:merge|land)\s*\(")
        for m in chain(PUBLICATION.finditer(source.code), associated):
            yield Finding(source.path, source.line(m.start()), "publish only in a declared landing_doors file")


RULES = {"conflict-ladder": conflict_ladder, "landing-door": landing_door}
