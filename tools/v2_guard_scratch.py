"""The v2_guard self-test's scratch tree, and the guard runs over it.

Each self-test process copies the checkout and plants one violation at a time.
It runs the guard in process, so a run after a plant rescans only the files
whose text changed (`per_file` in v2_guard_tree.py), and asks Cargo for its
graph again only when a manifest, the lock file or the set of files changed.
The guard's CLI runs over the same tree, and must print what the in-process
guard prints. The full suite splits the cases across processes, one per core.
"""
from __future__ import annotations

import contextlib
import io
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
VERDICTS = ("KILLED ", "SURVIVED ", "HELD ", "FLAGGED ")


class Scratch:
    """A copy of the checkout, with the guard imported from the copy, so the
    guard's ROOT is the scratch tree."""

    def __init__(self) -> None:
        self.dir = tempfile.TemporaryDirectory(prefix="v2-guard-")
        self.root = pathlib.Path(self.dir.name)
        for part in ("crates", "packages", "tools", "proofs", "courts"):
            shutil.copytree(ROOT / part, self.root / part, ignore=shutil.ignore_patterns("target", ".lake"))
        for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
            shutil.copy(ROOT / file, self.root / file)
        assert "v2_guard" not in sys.modules, "the guard must be imported from the scratch tree"
        sys.path.insert(0, str(self.root / "tools"))
        import v2_guard
        assert pathlib.Path(v2_guard.__file__).parent == self.root / "tools"
        self.guard = v2_guard
        self.graphs: dict[tuple, subprocess.CompletedProcess[str]] = {}

    def cli(self, *argv: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run([sys.executable, "-B", str(self.root / "tools/v2_guard.py"), *argv],
                              capture_output=True, text=True)

    def run(self, *argv: str) -> str:
        """What the guard CLI prints for `argv` over the tree as it is now."""
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.guard.main(list(argv), self.guard.Guard(self.cargo_tree))
        return out.getvalue()

    def cargo_tree(self, *select: str) -> subprocess.CompletedProcess[str]:
        """Cargo's answer for the tree as it is now. It reads the manifests
        and the lock file, and which files exist (a package needs its targets),
        never what a source file says."""
        files, manifests = [], []
        for folder, dirs, names in os.walk(self.root):
            dirs[:] = sorted(d for d in dirs if d not in ("target", ".lake", "__pycache__"))
            files += (os.path.join(folder, name) for name in sorted(names))
            for name in {"Cargo.toml", "Cargo.lock"} & set(names):
                with open(os.path.join(folder, name), "rb") as manifest:
                    manifests.append(manifest.read())
        key = (select, tuple(files), tuple(manifests))
        if key not in self.graphs:
            self.graphs[key] = self.guard.cargo_tree(*select)
        return self.graphs[key]


def fan_out(script: str, expected: int) -> int:
    """Run the suite as one `--shard` process per core and gather its
    verdicts: every case and control must report exactly once."""
    count = min(os.cpu_count() or 1, expected)
    logs = [tempfile.TemporaryFile("w+") for _ in range(count)]
    shards = [subprocess.Popen([sys.executable, "-B", script, "--shard", str(i), str(count)], stdout=log, text=True)
              for i, log in enumerate(logs)]
    failed = [i for i, shard in enumerate(shards) if shard.wait()]
    lines = []
    for log in logs:
        log.seek(0)
        lines += log.read().splitlines()
    bases = {line for line in lines if line.startswith("base:")}
    verdicts = [line for line in lines if line.startswith(VERDICTS)]
    print(*sorted(bases), sep="\n")
    print(*(line for line in lines if not line.startswith(("base:", "survivors:"))), sep="\n")
    survivors = sum(line.startswith(("SURVIVED ", "FLAGGED ")) for line in verdicts)
    print("survivors:", survivors)
    if len(bases) != 1 or len(verdicts) != expected:
        print(f"{len(verdicts)} verdicts from {count} shards over {len(bases)} base outputs; expected {expected} over one")
    if failed:
        print("failed shards:", *failed)
    return 1 if survivors or failed or len(bases) != 1 or len(verdicts) != expected else 0
