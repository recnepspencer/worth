"""Each seam defect must break the reopened release theorem."""
import pathlib
import shutil
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
MUTANTS = (
    ("stale fold", "⟨prior, current, true, true, false⟩", "⟨prior, prior, true, true, false⟩"),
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
        config.write_text(config.read_text().replace(source, str((HERE / source).resolve())))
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
        print("killed:", label)
    print(f"{len(MUTANTS)}/{len(MUTANTS)} killed")
