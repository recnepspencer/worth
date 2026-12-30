"""Require Lean to compute a false movement vector for each broken law."""
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
MUTANTS = (
    ("read only the post-commit state", "!(old || new)", "!new"),
    ("skip merges", "| .merge => true", "| .merge => false"),
    ("skip outgoing relations", "| .outgoing _ _ => true", "| .outgoing _ _ => false"),
)


def build(project):
    return subprocess.run(["lake", "build"], cwd=project, capture_output=True, text=True)


with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / HERE.name
    shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
    config = project / "lakefile.toml"
    source = "../../HostSoundness"
    config.write_text(config.read_text().replace(source, str((HERE / source).resolve())))
    clean = build(project)
    if clean.returncode:
        raise SystemExit(clean.stdout + clean.stderr)
    file = project / "FrozenClass.lean"
    original = file.read_text()
    line = original[:original.index("theorem write_vector")].count("\n") + 1
    for label, anchor, replacement in MUTANTS:
        if original.count(anchor) != 1:
            raise SystemExit(f"stale anchor for {label}")
        file.write_text(original.replace(anchor, replacement))
        result = build(project)
        log = result.stdout + result.stderr
        failure = log.partition(f"error: FrozenClass.lean:{line}:")[2]
        if not (result.returncode and "Tactic `decide` proved" in failure and "is false" in failure):
            raise SystemExit(f"{label} lacked a vector counterexample\n{log}")
        print(f"killed: {label}")
    print(f"{len(MUTANTS)}/{len(MUTANTS)} killed by counterexamples")
