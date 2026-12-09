#!/usr/bin/env python3
"""Kill the relational Lean models' mutants.

Usage: python3 proofs/lean/relational/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str, str]] = [
    ("fence: summary drops the newest stamp", "CommitExactness.lean",
     "((slice s lo hi).length, newest (slice s lo hi))", "((slice s lo hi).length, 0)"),
    ("fence: a put reuses the current stamp", "CommitExactness.lean",
     "| .put k => ⟨⟨k, s.clock + 1⟩ ::", "| .put k => ⟨⟨k, s.clock⟩ ::"),
    ("fence: a delete leaves its row", "CommitExactness.lean",
     "| .delete k => ⟨s.rows.filter (fun r => r.key != k), s.clock + 1⟩", "| .delete k => ⟨s.rows, s.clock + 1⟩"),
    ("naming: an accepted order need not run sources first", "PersistentNaming.lean",
     "sourced : ∀ pre op post, order = pre ++ op :: post → ∀ step ∈ batch[op]?, ∀ j ∈ step.sources, j ∈ pre",
     "sourced : True"),
    ("naming: a minted input reads the wrong part", "PersistentNaming.lean",
     "(out op).bind fun names => names[part]?", "(out op).bind fun names => names[0]?"),
    ("naming: split children share one name", "PersistentNaming.lean",
     "(List.range parts).map (.split parent)", "(List.range parts).map (fun _ => .split parent 0)"),
    ("naming: the order check skips the sources", "PersistentNaming.lean",
     "(batch[op]?.all fun step => step.sources.all (pre.contains ·)) && sourcedFrom", "sourcedFrom"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "relational"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / name).write_text(source.replace(production, mutant))
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [m[0] for m in MUTANTS if not kill(*m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
