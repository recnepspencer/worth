"""Each removed predicate must break the Lean build in its own project copy."""
import pathlib
import re
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MUTANTS = [
    ("same level", "a.2.2 < b.2.2", "a.2.2 ≤ b.2.2"),
    ("same group", "a.1 < b.1", "a.1 ≤ b.1"),
    ("edge", "edge && decide", "true && decide"),
    ("owner", "decide (r.owner = owner)", "true"),
    ("sibling", "decide (r.root = parent)", "true"),
    ("equal rank", "parent < reader", "parent ≤ reader"),
    ("closed endpoint", "point ≤ r.start + 2", "point < r.start + 2"),
    ("departure", "before && !after", "false"),
    ("arrival", "after && !before", "false"),
]


def check(label, original, replacement):
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "predecessor"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
        path = project / "Predecessor.lean"
        source = path.read_text(encoding="utf-8")
        if source.count(original) != 1:
            raise ValueError(f"stale mutation: {label}")
        path.write_text(source.replace(original, replacement), encoding="utf-8")
        run = subprocess.run(["lake", "build"], cwd=project, capture_output=True, encoding="utf-8")
        output = run.stdout + run.stderr
        target = ("strict_predecessor_descent" if label in ("same level", "same group")
                  else "settle_fresh" if label in ("arrival", "departure") else "scoped_hit")
        def line(needle):
            return source[:source.index(needle)].count("\n") + 1
        start = line("theorem " + target)
        end = next(n for n, text in enumerate(source.splitlines(), 1)
                   if n > start and text.startswith(("theorem ", "def ")))
        diagnostics = re.findall(r"error: Predecessor[.]lean:(\d+):\d+: (.*)", output)
        failed_goal = any(start <= int(n) < end for n, _ in diagnostics)
        false_witness = any(int(n) >= line("theorem strict_cut_examples") and
                            "proved that the proposition" in error for n, error in diagnostics)
        if not run.returncode or not failed_goal or not false_witness:
            raise RuntimeError(f"{label}: {output}")
        print(f"killed {label}: {target} and strict_cut_examples")


if __name__ == "__main__":
    subprocess.run(["lake", "build"], cwd=HERE, check=True)
    for mutant in MUTANTS:
        check(*mutant)
