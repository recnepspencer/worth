"""Reject semantic changes to gate membership at the general theorem."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
source = (HERE / "StandingGate.lean").read_text()
changes = [
    ("changed only", "rows.filter posted", "rows.filter (fun p => posted p && p.changed)"),
    ("missing choose", "p.state != .live", "p.state != .live && p.state != .choose"),
    ("all blocks", "g == k", "true"),
    ("unsafe clear", "p.state == .unresolved", "false"),
]
with tempfile.TemporaryDirectory() as work:
    target = Path(work) / "StandingGate.lean"
    for label, old, new in changes:
        assert source.count(old) == 1
        target.write_text(source.replace(old, new))
        run = subprocess.run(["lean", str(target)], cwd=HERE, text=True, capture_output=True)
        if not run.returncode or "unsolved goals" not in run.stdout:
            raise SystemExit(f"{label} did not fail semantically {run.stdout} {run.stderr}")
        print(f"rejected {label}")
