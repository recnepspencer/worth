#!/usr/bin/env python3
"""Guard tracked Markdown docs against stale facade imports and ban duplicated
tick-conversion helpers outside `worth-home/src/occurrence.rs`.

Checks:
  1. Application and role facade imports in tracked Markdown, including
     grouped imports, resolve against the corresponding public exports.
     The application guide uses only the worth crate.
  2. `fn try_tick_of` and `fn timestamp_of` have exactly one definition in
     `crates/worth-home/src/occurrence.rs` and zero definitions in any other
     crate (especially edge crates `worth-http`, `worth-jobs`, `worth-net`,
     `worth-sso`, `worth-devtools`).

Usage:
  python3 -B tools/docs_api_guard.py [--root PATH]
"""
from __future__ import annotations

import argparse
import pathlib
import re
import subprocess
import sys

TOOLS_DIR = pathlib.Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

from v2_guard_syntax import line_of, matching, sanitize  # noqa: E402

ROOT = TOOLS_DIR.parent
FACADE_CRATES: dict[str, str] = {
    "worth": "crates/worth/src/lib.rs",
    "worth::prelude": "crates/worth/src/prelude.rs",
    "worth::worker": "crates/worth-jobs/src/lib.rs",
    "worth::http": "crates/worth-http/src/lib.rs",
    "worth::open": "crates/worth-query-open/src/lib.rs",
    "worth::ops": "crates/worth-query-ops/src/lib.rs",
    "worth_query_decl": "crates/worth-query-decl/src/lib.rs",
    "worth_query_host": "crates/worth-query-host/src/lib.rs",
    "worth_query_open": "crates/worth-query-open/src/lib.rs",
    "worth_query_ops": "crates/worth-query-ops/src/lib.rs",
}
EDGE_CRATES = frozenset(
    {"worth-http", "worth-jobs", "worth-net", "worth-sso", "worth-devtools"}
)
CANONICAL_TICK_FILE = "crates/worth-home/src/occurrence.rs"
SINGLE_DEF_HELPERS = ("try_tick_of", "timestamp_of")

PUB_ITEM_RE = re.compile(
    r"\bpub\s+(?:(?:async|const|unsafe)\s+)*"
    r"(?:mod|struct|enum|trait|fn|type|const|static)\s+([A-Za-z_][A-Za-z0-9_]*)\b"
)
PUB_USE_RE = re.compile(r"\bpub\s+use\s+([^;]+);", re.DOTALL)
DOC_PATH_RE = re.compile(
    r"\b(worth_query_(?:host|open|ops|decl)|worth::(?:prelude|open|ops|worker|http|platform|testing)|worth)::(?:([A-Za-z_][A-Za-z0-9_]*)|(\{))"
)
FN_DEF_RE = re.compile(r"\bfn\s+(try_tick_of|timestamp_of)\b")
IDENT_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


def _split_top_level_commas(text: str) -> list[str]:
    parts: list[str] = []
    depth = 0
    start = 0
    for idx, ch in enumerate(text):
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth = max(0, depth - 1)
        elif ch == "," and depth == 0:
            parts.append(text[start:idx])
            start = idx + 1
    parts.append(text[start:])
    return parts


def _collect_use_exports(tree: str, out: set[str]) -> None:
    tree = tree.strip()
    if not tree:
        return
    if "{" in tree:
        open_idx = tree.index("{")
        close_idx = matching(tree, open_idx, "{", "}")
        inner = tree[open_idx + 1 : close_idx]
        for part in _split_top_level_commas(inner):
            _collect_use_exports(part, out)
        return
    if " as " in tree:
        alias = tree.rsplit(" as ", 1)[1].strip()
        if alias and alias != "_" and IDENT_RE.match(alias):
            out.add(alias)
        return
    ident = tree.rsplit("::", 1)[-1].strip()
    if ident and ident not in ("self", "*") and IDENT_RE.match(ident):
        out.add(ident)


def parse_root_exports(lib_rs: pathlib.Path, module_name: str | None = None) -> set[str]:
    """Return every identifier publicly exported from a crate root `lib.rs`."""
    code = sanitize(lib_rs.read_text())
    if module_name is not None:
        module = re.search(rf"\bpub\s+mod\s+{module_name}\s*\{{", code)
        if not module:
            return set()
        code = code[module.end():matching(code, module.end() - 1, "{", "}")]
    # A pub use inside a module does not make the item a root export.
    for module in reversed(list(re.finditer(r"\bmod\s+\w+\s*\{", code))):
        start = module.end() - 1
        end = matching(code, start, "{", "}")
        code = code[:start] + " " * (end - start + 1) + code[end + 1:]
    exports: set[str] = set()
    for m in PUB_ITEM_RE.finditer(code):
        exports.add(m.group(1))
    for m in PUB_USE_RE.finditer(code):
        _collect_use_exports(m.group(1), exports)
    return exports


def load_facade_exports(root: pathlib.Path) -> dict[str, set[str]]:
    exports: dict[str, set[str]] = {}
    for crate, rel in FACADE_CRATES.items():
        path = root / rel
        if path.is_file():
            exports[crate] = parse_root_exports(path)
            if crate == "worth":
                for submodule in ("testing", "platform"):
                    exports[f"worth::{submodule}"] = parse_root_exports(path, submodule)
    return exports


def tracked_markdown_files(root: pathlib.Path) -> list[pathlib.Path]:
    """Return tracked `.md` files under `docs/`, `README.md`, `AGENT_CONTEXT.md`."""
    if (root / ".git").exists():
        proc = subprocess.run(
            ["git", "ls-files", "--", "README.md", "AGENT_CONTEXT.md", "docs"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if proc.returncode == 0:
            files = [
                root / line
                for line in proc.stdout.splitlines()
                if line.endswith(".md") and (root / line).is_file()
            ]
            return sorted(files)
    found: list[pathlib.Path] = []
    for name in ("README.md", "AGENT_CONTEXT.md"):
        p = root / name
        if p.is_file():
            found.append(p)
    docs_dir = root / "docs"
    if docs_dir.is_dir():
        found.extend(sorted(docs_dir.rglob("*.md")))
    return found


def _extract_group_roots(group_body: str) -> list[str]:
    """Extract the root-level identifiers imported in a `crate::{ ... }` group."""
    idents: list[str] = []
    for raw in _split_top_level_commas(group_body):
        entry = raw.strip()
        if not entry:
            continue
        if entry.startswith("{") and entry.endswith("}"):
            idents.extend(_extract_group_roots(entry[1:-1]))
            continue
        # Strip inline `//` comments if a multiline doc snippet had one.
        entry = re.sub(r"//[^\n]*", "", entry).strip()
        if not entry:
            continue
        head = entry.split("::", 1)[0].split(" as ", 1)[0].strip()
        if head and head != "self" and IDENT_RE.match(head):
            idents.append(head)
    return idents


def check_doc_imports(
    root: pathlib.Path, *, require_docs: bool = True
) -> tuple[list[str], int, int]:
    """Verify every application and role facade reference in docs resolves."""
    exports = load_facade_exports(root)
    errors: list[str] = []
    missing_crates = [c for c in FACADE_CRATES if c not in exports]
    if missing_crates:
        errors.append(
            f"docs_api_guard: missing facade lib.rs for {', '.join(sorted(missing_crates))}"
        )
        return errors, 0, 0

    md_files = tracked_markdown_files(root)
    if require_docs and not md_files:
        errors.append("docs_api_guard: no tracked markdown files found")
        return errors, 0, 0

    checked_refs = 0
    for md in md_files:
        text = md.read_text()
        rel = md.relative_to(root).as_posix()
        if rel == "docs/build-an-application.md":
            for old in re.finditer(r"\bworth[-_](?:query|http|jobs|sso|macros|devtools)\b|\bworth_query_\w+|\bworth::__private", text):
                errors.append(f"{rel}:{line_of(text, old.start())}: use the worth application facade")
        # Count names actually used from the prelude in Markdown code.
        # The executable guide checks resolution of unqualified Rust paths.
        if "use worth::prelude::*;" in text:
            for snippet in re.findall(r"`([^`]+)`", text):
                checked_refs += sum(
                    name in exports["worth::prelude"] for name in re.findall(r"\b\w+\b", snippet)
                )
        for m in DOC_PATH_RE.finditer(text):
            crate = m.group(1)
            single = m.group(2)
            line = line_of(text, m.start())
            valid = exports[crate]
            if single is not None:
                checked_refs += 1
                if single not in valid:
                    errors.append(
                        f"{rel}:{line}: stale doc import `{crate}::{single}` "
                        f"(not exported at `{crate}` root)"
                    )
            else:
                open_brace = m.end() - 1
                close_brace = matching(text, open_brace, "{", "}")
                if close_brace >= len(text) or text[close_brace] != "}":
                    continue
                body = text[open_brace + 1 : close_brace]
                for ident in _extract_group_roots(body):
                    checked_refs += 1
                    if ident not in valid:
                        errors.append(
                            f"{rel}:{line}: stale doc import `{crate}::{ident}` "
                            f"(not exported at `{crate}` root)"
                        )
    return errors, len(md_files), checked_refs


def check_tick_helpers(root: pathlib.Path) -> list[str]:
    """Verify `try_tick_of` and `timestamp_of` have exactly one definition in
    `crates/worth-home/src/occurrence.rs` and zero copies in edge crates."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return ["docs_api_guard: missing crates/ directory"]

    hits: dict[str, list[tuple[str, int, str]]] = {name: [] for name in SINGLE_DEF_HELPERS}
    for crate_dir in sorted(crates_dir.iterdir()):
        src_dir = crate_dir / "src"
        if not src_dir.is_dir():
            continue
        crate_name = crate_dir.name
        for rs in sorted(src_dir.rglob("*.rs")):
            text = rs.read_text()
            code = sanitize(text)
            rel = rs.relative_to(root).as_posix()
            for m in FN_DEF_RE.finditer(code):
                fn_name = m.group(1)
                hits[fn_name].append((rel, line_of(text, m.start()), crate_name))

    errors: list[str] = []
    for fn_name in SINGLE_DEF_HELPERS:
        defs = hits[fn_name]
        canonical = [d for d in defs if d[0] == CANONICAL_TICK_FILE]
        if len(canonical) != 1:
            errors.append(
                f"{CANONICAL_TICK_FILE}: expected exactly 1 definition of `fn {fn_name}`, "
                f"found {len(canonical)}"
            )
        for rel, line, crate_name in defs:
            if rel != CANONICAL_TICK_FILE:
                kind = "edge crate" if crate_name in EDGE_CRATES else "non-canonical crate"
                errors.append(
                    f"{rel}:{line}: duplicated `fn {fn_name}` in {kind} `{crate_name}` "
                    f"(single authority is `{CANONICAL_TICK_FILE}`)"
                )
    return errors


def check_into_guard(guard, root: pathlib.Path) -> None:
    """Hook for `tools/v2_guard.py`. Skips missing docs in scratch copies."""
    has_docs = (root / "docs").is_dir() or (root / "README.md").is_file()
    if has_docs:
        doc_errors, _, _ = check_doc_imports(root, require_docs=False)
        guard.errors.extend(doc_errors)
    tick_errors = check_tick_helpers(root)
    guard.errors.extend(tick_errors)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=pathlib.Path, default=ROOT)
    args = parser.parse_args(argv)
    root = args.root.resolve()

    doc_errors, file_count, ref_count = check_doc_imports(root, require_docs=True)
    tick_errors = check_tick_helpers(root)
    all_errors = [*doc_errors, *tick_errors]
    for err in all_errors:
        print(f"error: {err}")
    print(
        f"docs_api_guard: {file_count} markdown files, {ref_count} facade refs, "
        f"{len(SINGLE_DEF_HELPERS)} single-def helpers, {len(all_errors)} errors"
    )
    return 1 if all_errors else 0


if __name__ == "__main__":
    sys.exit(main())
