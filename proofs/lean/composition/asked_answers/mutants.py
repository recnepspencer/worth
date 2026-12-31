"""Each seam defect must break the reopened release theorem."""
import pathlib
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MUTANTS = (
    ("stale fold", "⟨prior, current, true, true, false⟩", "⟨prior, prior, true, true, false⟩"),
    ("reopen opening summary", "digest (changes.foldl Reduction.Tree.write tree).summary", "digest tree.summary"),
    ("reopen opening fold", "digest (next root), false", "digest (old root), false"),
    ("reopen opening component", "Components.repair before after seeds member", "Components.label before member"),
    ("trust evicted answers", "false, false, false⟩\n  | .fold", "false, true, false⟩\n  | .fold"),
    ("wrong layout", "row.layout == 8", "true"),
    ("orphan parent", "decide (row.childBatch ≤ row.parentBatch)", "true"),
    ("stale child grants", "row.direct && row.current", "row.direct"),
    ("deadline equality", "now < row.deadline))", "now ≤ row.deadline))"),
)
with tempfile.TemporaryDirectory() as tmp:
    project = pathlib.Path(tmp) / HERE.name
    shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
    config = project / "lakefile.toml"
    host = "../../HostSoundness"
    for source in (host, "../../relational"):
        config.write_text(config.read_text().replace(source, (HERE / source).resolve().as_posix()))
    subprocess.run(["lake", "build"], cwd=project, check=True)
    path = project / "AskedAnswers.lean"
    source = path.read_text()
    for label, anchor, defect in MUTANTS:
        if source.count(anchor) != 1:
            raise SystemExit(f"stale anchor: {label}")
        path.write_text(source.replace(anchor, defect))
        result = subprocess.run(["lake", "build"], cwd=project, capture_output=True, text=True)
        if not result.returncode or "error: AskedAnswers.lean:" not in result.stdout + result.stderr:
            raise SystemExit(f"survived: {label}")
        if label.startswith(("reopen opening", "trust evicted")):
            line = source[:source.index("refine ⟨?_, by decide⟩")].count("\n") + 1
            failure = (result.stdout + result.stderr).partition(f"error: AskedAnswers.lean:{line}:")[2]
            if "Tactic `decide` proved" not in failure or "is false" not in failure:
                raise SystemExit(f"{label} did not change the mixed recipe answer")
        print("killed:", label)
    print(f"{len(MUTANTS)}/{len(MUTANTS)} killed")
