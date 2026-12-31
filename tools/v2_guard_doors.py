"""v2_guard rules F and G: one read door, one write door, one disclosure
authority.

Rule F: the front door reads the spine through one door, `Core::open_view`
(and `Core::posture`) in `home/fenced.rs`, so every view and the posture it
was disclosed under come from one root, and opens an authenticated
transaction through one door, `Core::open_tx` in `home/mod.rs`.

Rule G: a `DisclosedField` is made only by worth-authz's disclosure; every
other crate matches on one, never builds one.

`tools/v2_guard.py` calls `check_doors` with its own guard and helpers.
"""

from __future__ import annotations

import pathlib
import re
from typing import Callable

RUNTIME = "crates/worth-query-runtime/src"
FENCED_READ_FILE = "core/fenced.rs"
DIRECT_SPINE_READ = re.compile(r"\brel\s*\.\s*(?:view|posture)\s*\(")
WRITE_DOOR_FILE = "core/mod.rs"
AUTHENTICATED_BEGIN = re.compile(r"\brel\s*\.\s*begin\s*\([^;]*?\bSome\s*\(")
DISCLOSED_VARIANT = re.compile(r"\bDisclosedField\s*::\s*(?:Value|Withheld|Redacted|Revealable)\b")
DISCLOSURE_OWNER = "worth-authz"


def check_doors(guard, root: pathlib.Path, sanitize: Callable[[str], str],
                line_of: Callable[[str, int], int]) -> None:
    runtime = root / RUNTIME
    front_doors = (
        runtime,
        root / "crates/worth-query-settle/src",
        root / "crates/worth-query-host/src",
        root / "crates/worth-query-open/src",
        root / "crates/worth-query-ops/src",
    )
    for src in front_doors:
        if not src.is_dir():
            continue
        for path in guard.tree.rust(src):
            inner = path.relative_to(runtime).as_posix() if path.is_relative_to(runtime) else None
            if inner == FENCED_READ_FILE:
                continue
            code = sanitize(guard.tree.read(path))
            for m in DIRECT_SPINE_READ.finditer(code):
                guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                            "reads a spine view or posture outside `Core::open_view`; take the view and the "
                            "posture it was disclosed under from the one choke point in core/fenced.rs")
            if inner == WRITE_DOOR_FILE:
                continue
            for m in AUTHENTICATED_BEGIN.finditer(code):
                guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                            "opens an authenticated spine transaction outside `Core::open_tx`; writes take the "
                            "one write door in core/mod.rs")
    crates = sorted(c for c in (root / "crates").iterdir() if c.name != DISCLOSURE_OWNER)
    for path in (p for crate in crates for p in guard.tree.rust(crate / "src")):
        code = sanitize(guard.tree.read(path))
        for m in DISCLOSED_VARIANT.finditer(code):
            if not matched_not_built(code, m.end()):
                guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                            "builds a `DisclosedField` outside worth-authz; take it from the one disclosure "
                            "(`RowDisclosure`, `DisclosedOptional::into_field`), never decide a field here")


def matched_not_built(code: str, end: int) -> bool:
    """Whether the `DisclosedField` variant ending at `end` is a pattern: it
    is followed (past its own fields and closing brackets) by a match arm,
    an alternative, a guard or a `let` binding, or preceded on its line by a
    `let` or `matches!`."""
    start = code.rfind("\n", 0, end) + 1
    if re.search(r"\blet\b|\bmatches!\s*\(", code[start:end]):
        return True
    i, n = end, len(code)
    if i < n and code[i] == "(":
        depth = 0
        while i < n:
            depth += {"(": 1, ")": -1}.get(code[i], 0)
            i += 1
            if depth == 0:
                break
    while i < n and code[i] in " \t\n),":
        i += 1
    rest = code[i:i + 3]
    return rest.startswith(("=>", "|", "if ")) or (rest.startswith("=") and not rest.startswith("=="))
