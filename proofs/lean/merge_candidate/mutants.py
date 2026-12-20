"""Each bad preview must break a proof, independently of the example vector."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
MUTANTS = [
    ("wrong fast-forward", "some f.source", "some f.target"),
    ("wrong current head", "some f.target", "some f.source"),
    ("ignore resolved field", "then f.answer", "then some f.target"),
    ("leak hidden refusal", "some (f.answer.getD f.target)", "f.answer"),
    ("discard hidden target", "getD f.target", "getD f.source"),
]


def main():
    base = (ROOT / "MergeCandidate.lean").read_text(encoding="utf8")
    head, body = base.split("def preview", 1)
    preview, proofs = body.split("def readRows", 1)
    (ROOT / ".lake").mkdir(exist_ok=True)
    proofs = proofs.split("-- Workshop quantity", 1)[0] + "end MergeCandidate\n"
    with tempfile.TemporaryDirectory(dir=ROOT / ".lake") as scratch:
        test = Path(scratch) / "Mutant.lean"
        for name, before, after in MUTANTS:
            if preview.count(before) != 1:
                raise RuntimeError(f"{name} no longer has a unique anchor")
            test.write_text(head + "def preview" + preview.replace(before, after)
                            + "def readRows" + proofs, encoding="utf8")
            run = subprocess.run(["lake", "env", "lean", str(test)], cwd=ROOT,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 encoding="utf8", check=False)
            print(name, run.stdout, flush=True)
            if run.returncode == 0 or not any(
                failure in run.stdout for failure in
                ("made no progress", "unsolved goals", "Type mismatch", "Tactic `rfl` failed", "failed to close the goal")
            ):
                raise RuntimeError(f"{name} did not break the expected proof")


if __name__ == "__main__":
    main()
