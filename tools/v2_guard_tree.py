"""One guard run's view of the tree, and the findings its rules report.

Several rules read the same source, so a run reads each file and walks each
directory once. A rule that looks at one file alone is marked `per_file`: what
it reports follows from its arguments, so a process that runs the guard again
on an edited tree (the self-test) scans only the files whose text changed.
"""
from __future__ import annotations

import functools
import os
import pathlib


class Tree:
    """Files and directories as one run first saw them. Never outlives it."""

    def __init__(self) -> None:
        self.texts: dict[pathlib.Path, str] = {}
        self.walks: dict[pathlib.Path, list[pathlib.Path]] = {}

    def read(self, path: pathlib.Path) -> str:
        if path not in self.texts:
            self.texts[path] = path.read_text(encoding="utf-8")  # Rust source is UTF-8 on every host
        return self.texts[path]

    def rust(self, directory: pathlib.Path) -> list[pathlib.Path]:
        """Every .rs file under a directory, in path order."""
        if directory not in self.walks:
            self.walks[directory] = sorted(directory.rglob("*.rs"))
        return self.walks[directory]


def relative(path: pathlib.Path, base: pathlib.Path) -> str:
    """`path.relative_to(base).as_posix()`, by string when `path` was made
    from `base`; pathlib's general case costs a run more than its rules do."""
    head, full = str(base), str(path)
    if full.startswith(head) and full[len(head):len(head) + 1] == os.sep and len(full) > len(head) + 1:
        return full[len(head) + 1:].replace(os.sep, "/")
    return path.relative_to(base).as_posix()


class Findings:
    def __init__(self) -> None:
        self.errors: list[str] = []
        self.warnings: list[str] = []

    def error(self, where: str, msg: str) -> None:
        self.errors.append(f"{where}: {msg}")

    def warn(self, where: str, msg: str) -> None:
        self.warnings.append(f"{where}: {msg}")


def per_file(rule):
    """Cache `rule(found, *args)`, which reads nothing but its arguments, and
    repeat its findings into each guard it is called with."""
    @functools.cache
    def scan(*args):
        found = Findings()
        return rule(found, *args), found

    @functools.wraps(rule)
    def report(guard: Findings, *args):
        result, found = scan(*args)
        guard.errors += found.errors
        guard.warnings += found.warnings
        return result
    return report
