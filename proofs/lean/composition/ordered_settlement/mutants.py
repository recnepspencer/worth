"""A mutation must falsify the executable condition vector."""
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
MUTANTS = [
    ("reads catch and forget", "failed || !(allowed.contains x)", "failed"),
    ("reads omit index source", "[key, 15]", "[key]"),
    ("reads reverse incoming", "op == 3 then 3", "op == 3 then 2"),
    ("reads omit WorthReadSet", "latched (direct ++ included) false trace", "latched direct false trace"),
    ("release omits WorthReadSet", "(direct ++ included).foldl", "direct.foldl"),
    ("release allows a secret", "gate < 2 &&", "gate <= 2 &&"),
    ("release gated existence", "(!emits || gate == 0)", "true"),
    ("completion names", "names == 0", "true"),
    ("completion withdrawal", "withdrawals == 0", "true"),
    ("completion writer", "writers == 0", "true"),
    ("exact output row stamp", "if saved.selector then observedStamp else exactStamp", "exactStamp"),
    ("keep stale operands on scalar cutoff", "let operand := fresh.operand",
     "let operand := if ran then fresh.operand else old.operand"),
    ("hydrate the edge as exact", "restore (persist ⟨ex, ob, ob, true⟩)",
     "restore (persist ⟨ex, ob, ob, false⟩)"),
    ("suppress row materialization", "if changed then fresh.rows", "if ran then fresh.rows"),
]


def build(project):
    return subprocess.run([str(Path.home() / ".elan/bin/lake"), "build"], cwd=project,
                          text=True, capture_output=True)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
        config = project / "lakefile.toml"
        config.write_text(config.read_text()
                          .replace("../../", HERE.parents[1].as_posix() + "/")
                          .replace("../relational_signal", (HERE.parent / "relational_signal").as_posix()))
        clean = build(project)
        if clean.returncode:
            raise SystemExit(clean.stdout + clean.stderr)
        file = project / "OrderedSettlement.lean"
        original = file.read_text()
        for label, rule, mutant in MUTANTS:
            if original.count(rule) != 1:
                raise SystemExit(f"stale rule: {label}")
            file.write_text(original.replace(rule, mutant))
            result = build(project)
            output = result.stdout + result.stderr
            goal = {"reads": "declared_reads_vector", "completion": "completion_vector", "release": "release_vector"}.get(label.split()[0], "condition_vector")
            start = original[:original.index("theorem " + goal)].count("\n") + 1
            lines = re.findall(r"error: OrderedSettlement[.]lean:(\d+):\d+: Tactic `decide` proved that the proposition", output)
            if not result.returncode or not any(start <= int(n) <= start + 4 for n in lines) or "is false" not in output:
                raise SystemExit(f"{label}: no counterexample\n{output}")
            print(label, "killed by", goal)
        print(f"{len(MUTANTS)}/{len(MUTANTS)} killed")


if __name__ == "__main__":
    main()
