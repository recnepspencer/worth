"""Reject publication that keeps a retired writer or drops its peers."""
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / HERE.name
    shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
    config = project / "lakefile.toml"
    config.write_text(config.read_text().replace("../../", HERE.parents[1].as_posix() + "/"))
    file = project / "GroupedSettlement.lean"
    source = file.read_text()
    seam = "settle n removed added owned ++ peers"
    claims = "settle prior gone added claims ++ next"
    for seam, replacement in (
        (seam, seam),
        (seam, "owned ++ peers"),
        (seam, "settle n removed added owned"),
        (claims, "claims ++ next"),
        (claims, "settle prior gone added claims"),
    ):
        if source.count(seam) != 1:
            raise SystemExit("stale publication seam")
        file.write_text(source.replace(seam, replacement))
        result = subprocess.run([str(Path.home() / ".elan/bin/lake"), "build"], cwd=project,
                                capture_output=True, text=True)
        output = result.stdout + result.stderr
        if replacement == seam:
            result.check_returncode()
        elif not result.returncode or "error: GroupedSettlement.lean:" not in output:
            raise SystemExit("publication mutant survived " + output)
        else:
            print("killed", replacement)
