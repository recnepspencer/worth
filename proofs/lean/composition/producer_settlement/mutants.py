#!/usr/bin/env python3
"""Kill the producer settlement's seam mutants.

Usage: python3 proofs/lean/composition/producer_settlement/mutants.py

Each mutant copies this project to a temporary directory, changes one modelled
rule there, and requires a proof of this file to fail for it. The checkout is
never edited.
"""

from __future__ import annotations

import concurrent.futures
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"
MODEL = "ProducerSettlement.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("take up a bill of other inputs",
     "if k.generation == now && fits k.bill.asked balance then",
     "if fits k.bill.asked balance then"),
    ("take up a bill by what it spent, not by what it asked for",
     "fits k.bill.asked balance then some k.bill",
     "fits k.bill.spent balance then some k.bill"),
    ("take up a bill without spending it",
     "  | some bill => settle balance bill\n",
     "  | some bill => ((settle balance bill).1, (0,0))\n"),
    ("keep a piece that ran ahead past what is left",
     "  | none => choose balance (t.callback, t.ahead)\n",
     "  | none => settle (add balance t.ahead) (meter (add balance t.ahead) (0,0) (0,0) t.callback)\n"),
    ("settle a refused charge as the producer's own refusal",
     "  | 1 | 2 => .stopped .budget\n", "  | 1 | 2 => .refused 1\n"),
    ("publish beside a failure",
     "  | some failure => ⟨old, [], some failure⟩\n",
     "  | some failure => ⟨proposed, [], some failure⟩\n"),
    ("go on settling after a stop",
     "    | .stopped stop => ([.stopped stop], paid)\n",
     "    | .stopped stop => (.stopped stop :: (settleAll turn cap paid rest).1, "
     "(settleAll turn cap paid rest).2)\n"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, production: str, mutant: str) -> bool:
    source = (HERE / MODEL).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    changed = source.replace(production, mutant)
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        config = project / "lakefile.toml"
        config.write_text(config.read_text()
                          .replace('"../../', f'"{HERE.parents[1].as_posix()}/')
                          .replace('"../', f'"{HERE.parent.as_posix()}/'))
        (project / MODEL).write_text(changed)
        result = build(project)
    # A malformed model proves nothing: every error must be a failed proof.
    log = result.stdout + result.stderr
    diagnostics = re.findall(r"error: ProducerSettlement\.lean:(\d+):\d+: (.*)", log)
    lines = changed.splitlines()

    def proof(line: str, message: str) -> str:
        declaration = next((s for s in reversed(lines[:int(line)]) if s and not s[0].isspace()), "")
        failed = message.startswith(("unsolved goals", "Tactic", "Type mismatch", "`simp` made",
                                     "Application type mismatch", "failed to synthesize"))
        return declaration.split()[1] if failed and declaration.startswith("theorem ") else ""

    proofs = [proof(*diagnostic) for diagnostic in diagnostics]
    killed = result.returncode != 0 and bool(proofs) and all(proofs)
    if not killed:
        print(diagnostics or log, file=sys.stderr)
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {', '.join(sorted(set(proofs)))} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Failed proofs |\n|---|---|---|")
    # Each build has its own copy, so they run side by side.
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        killed = list(pool.map(lambda mutant: kill(*mutant), MUTANTS))
    survivors = [mutant[0] for mutant, dead in zip(MUTANTS, killed) if not dead]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
