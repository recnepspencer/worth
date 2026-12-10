#!/usr/bin/env python3
"""Kill the secret envelope binding model's mutants.

Usage: python3 proofs/lean/secret_custody/mutants.py

Each mutant copies this project to a temporary directory, plants one
realistic defect in how `associatedData` frames a binding (a dropped length
prefix, a missing domain separator, cipher suite, version, generation or key
scope, a
narrowed fixed-width field, swapped name framing) or in the theorems'
preconditions, and requires `lake build` to fail: an injectivity theorem, a
refusal witness or the wire vector production must also produce must notice.
The checkout is never edited.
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
S = "SecretEnvelopeRedaction.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("names lose their length framing", S,
     "  littleEndian 8 name.length ++ name",
     "  name"),
    ("the length prefix narrows to one byte", S,
     "  littleEndian 8 name.length ++ name",
     "  littleEndian 1 name.length ++ name"),
    ("the domain separator is omitted", S,
     "  \"worth.secret.envelope.v2\".toUTF8.data.toList ++ [0] ++\n",
     ""),
    ("the domain separator loses its terminator", S,
     "  \"worth.secret.envelope.v2\".toUTF8.data.toList ++ [0] ++\n",
     "  \"worth.secret.envelope.v2\".toUTF8.data.toList ++\n"),
    ("the domain separator names another version", S,
     "  \"worth.secret.envelope.v2\".toUTF8.data.toList ++ [0] ++\n",
     "  \"worth.secret.envelope.v1\".toUTF8.data.toList ++ [0] ++\n"),
    ("the cipher suite is not bound", S,
     "  littleEndian 1 binding.suite.toNat ++\n",
     ""),
    ("the key version is not bound", S,
     "framedName binding.scope ++\n  littleEndian 4 binding.version.toNat",
     "framedName binding.scope"),
    ("the key scope is not bound", S,
     "framedName binding.field ++ framedName binding.scope ++",
     "framedName binding.field ++"),
    ("the generation is not bound", S,
     "  littleEndian 8 binding.slot.toNat ++ littleEndian 4 binding.generation.toNat ++",
     "  littleEndian 8 binding.slot.toNat ++"),
    ("the home is truncated to eight bytes", S,
     "  littleEndian 16 binding.home.toNat ++ littleEndian 4 binding.table.toNat ++",
     "  littleEndian 8 binding.home.toNat ++ littleEndian 4 binding.table.toNat ++"),
    ("aspect and field framing are swapped", S,
     "  framedName binding.aspect ++ framedName binding.field ++",
     "  framedName binding.field ++ framedName binding.aspect ++"),
    ("authentication ignores the requested binding", S,
     "  decide (associatedData sealedAt = associatedData requestedAt)",
     "  decide (associatedData sealedAt = associatedData sealedAt)"),
    ("names need not fit their prefixes", S,
     "  binding.aspect.length < 256 ^ 8 ∧ binding.field.length < 256 ^ 8 ∧\n"
     "    binding.scope.length < 256 ^ 8",
     "  True"),
    ("the wire vector is wrong", S,
     "    1,0,0,0,0,0,0,0,65,1,0,0,0,0,0,0,0,70,1,0,0,0,0,0,0,0,115,2,0,0,0]",
     "    1,0,0,0,0,0,0,0,70,1,0,0,0,0,0,0,0,65,1,0,0,0,0,0,0,0,115,2,0,0,0]"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "secret_custody"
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
