"""Rank alone must never suffice to return a positive answer."""
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent


def build(project):
    return subprocess.run([str(Path.home() / ".elan/bin/lake"), "build"], cwd=project,
                          text=True, capture_output=True)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
        config = project / "lakefile.toml"
        config.write_text(config.read_text().replace("../../", HERE.parents[1].as_posix() + "/"))
        clean = build(project)
        if clean.returncode:
            raise SystemExit(clean.stdout + clean.stderr)
        file = project / "RankedReach.lean"
        old = "walk (prune g r t) s t fuel"
        source = file.read_text()
        if source.count(old) != 1:
            raise SystemExit("stale reach mutant")
        file.write_text(source.replace(old, "some (decide (r s < r t))"))
        result = build(project)
        output = result.stdout + result.stderr
        start = source[:source.index("theorem settled_reach_eq_graph")].count("\n") + 1
        end = source[:source.index("def mixed")].count("\n") + 1
        diagnostics = re.findall(r"error: RankedReach.lean:(\d+):", output)
        if not result.returncode or not any(start <= int(n) < end for n in diagnostics):
            raise SystemExit("rank as proof survived\n" + output)
        print("rank as proof killed by settled_reach_eq_graph")


if __name__ == "__main__":
    main()
