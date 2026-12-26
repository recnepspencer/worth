"""Each removed predicate must break the Lean build in its own project copy."""
import pathlib
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MUTANTS = [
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
        errors = [line for line in (run.stdout + run.stderr).splitlines()
                  if "error:" in line and "Predecessor.lean:" in line]
        if not run.returncode or not errors:
            raise RuntimeError(f"{label}: {run.stdout} {run.stderr}")
        print(f"killed {label}: {errors[0]}")


if __name__ == "__main__":
    subprocess.run(["lake", "build"], cwd=HERE, check=True)
    for mutant in MUTANTS:
        check(*mutant)
