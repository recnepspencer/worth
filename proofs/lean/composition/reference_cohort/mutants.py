#!/usr/bin/env python3
"""Mutate the reference seams in isolation. Require a named theorem failure."""
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
MUTANTS = [
    ("CohortSignal", "settle base next (judged next.changes next.roles)", "settle base next []", "warm_equals_cold"),
    ("CohortSignal", "(warm base next).image = raw", "(warm base next).image = next", "restore_sound"),
    ("CohortNames", "reserve old key (offer p mint)", "offer p mint", "lineage_moves_names_not_ids"),
    ("CohortNames", "| .renewal id | .keeper id => id", "| .renewal id | .keeper id => mint", "lineage"),
    ("CohortDisclosure", "e.opening && e.candidate", "e.candidate", "diagnostics"),
    ("CohortDisclosure", "e.opening && e.candidate", "e.opening", "diagnostics"),
    ("CohortDisclosure", "least (failures es)", "(failures es).head?", "twin_worlds_agree"),
    ("CohortDisclosure", "(es.filter visible).length", "es.length", "twin_worlds_agree"),
    ("StandingGate", "rows.filter posted", "rows.filter (fun p => posted p && p.changed)", "every_broken_pick_is_judged"),
    ("StandingGate", "p.state != .live", "p.state != .live && p.state != .choose", "every_broken_pick_is_judged"),
    ("StandingGate", "g == k", "true", "every_broken_pick_is_judged"),
    ("StandingGate", "p.state == .unresolved", "false", "every_broken_pick_is_judged"),
]


def build(root):
    return subprocess.run(["lake", "build"], cwd=root, capture_output=True, text=True)


def check():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp) / "composition" / HERE.name
        shutil.copytree(HERE, root, ignore=shutil.ignore_patterns(".lake"))
        (Path(temp) / "relational").mkdir()
        shutil.copy(HERE.parents[1] / "relational/ReferenceCohort.lean", Path(temp) / "relational")
        build(root).check_returncode()
        for module, original, mutation, theorem in MUTANTS:
            file = root / (module + ".lean")
            text = file.read_text()
            if text.count(original) != 1:
                raise SystemExit("stale mutation " + original)
            changed = text.replace(original, mutation)
            file.write_text(changed)
            result = build(root)
            file.write_text(text)
            failures = re.findall(r"error: " + module + r"\.lean:(\d+):\d+: (.*)",
                                  result.stdout + result.stderr)
            if not result.returncode or not any(
                next((s for s in reversed(changed.splitlines()[:int(n)]) if s.startswith(
                    ("def ", "theorem "))), "").startswith("theorem " + theorem + " ")
                and message.startswith(("Type mismatch", "Tactic", "unsolved goals", "Application type mismatch"))
                for n, message in failures
            ):
                raise SystemExit(f"survived {mutation}: {failures}")
            print(f"killed {original} -> {mutation} by {theorem}")


if __name__ == "__main__":
    check()
