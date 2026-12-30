"""A release mutant must fail a theorem in the composition itself."""
import pathlib
import re
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MODEL = "ReducedDisclosure.lean"
MUTANTS = [
    ("count before deciding", "if allowed w.rights then",
     "if allowed w.rights || w.members.entries.isEmpty then"),
    ("charge for hidden operands", "else (none, 0)", "else (none, w.members.entries.length)"),
    ("ignore owner", "r.owner && r.fields.all id", "r.fields.all id"),
    ("skip a denied field", "r.fields.all id", "r.fields.any id"),
]


def main():
    subprocess.run(["lake", "build"], cwd=HERE, check=True)
    source = (HERE / MODEL).read_text()
    with tempfile.TemporaryDirectory() as temp:
        project = pathlib.Path(temp) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
        config = project / "lakefile.toml"
        config.write_text(config.read_text().replace("../../relational", str((HERE / "../../relational").resolve())))
        for label, old, new in MUTANTS:
            if source.count(old) != 1:
                raise SystemExit(f"stale mutant {label}")
            (project / MODEL).write_text(source.replace(old, new))
            run = subprocess.run(["lake", "build"], cwd=project, capture_output=True, text=True)
            errors = re.findall(r"error: ReducedDisclosure\.lean:(\d+):", run.stdout + run.stderr)
            start = source[:source.index("theorem undisclosed")].count("\n") + 1
            if not run.returncode or not any(int(line) >= start for line in errors):
                raise SystemExit(f"survived {label}\n{run.stdout}{run.stderr}")
            print(f"killed {label}")


if __name__ == "__main__":
    main()
