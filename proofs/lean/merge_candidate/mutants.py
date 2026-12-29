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


DIRECTED = [
    ("omit signed action", "(readRows (preview p) fs).map action", "readRows (preview p) fs"),
    ("swap selected and parent", "reconcile (r.selected k) (r.current k) (r.before k)",
     "reconcile (r.before k) (r.current k) (r.selected k)"),
    ("copy parent bundle", "else some (r.current k)", "else some (r.before k)"),
    ("merge instead of revert", "r.selected, image, true", "r.selected, image, false"),
    ("ignore delivery", "&& !s.sent &&", "&&"),
]


CARRY = [
    ("match by field name alone", "sameQuestion old r.current then",
     "old.coordinate = r.current.coordinate then"),
    ("ignore changed base", "old.bases = now.bases ∧", ""),
    ("list withheld conflict as reopened", "let shown := rs.filter Repair.visible", "let shown := rs"),
    ("carry half a lifecycle bundle", "old.target = now.target ∧",
     "(if old.family = .lifecycle then old.target.take 1 = now.target.take 1 else old.target = now.target) ∧"),
    ("omit derived family from Reopened", "pending .lifecycle, pending .derived", "pending .lifecycle, []"),
]


def main():
    base = (ROOT / "MergeCandidate.lean").read_text(encoding="utf8")
    head, body = base.split("def preview", 1)
    preview, proofs = body.split("def readRows", 1)
    (ROOT / ".lake").mkdir(exist_ok=True)
    proofs = proofs.split("-- Workshop quantity", 1)[0] + "end MergeCandidate\n"
    with tempfile.TemporaryDirectory(dir=ROOT / ".lake") as scratch:
        test = Path(scratch) / "Mutant.lean"
        for name, before, after in MUTANTS + DIRECTED + CARRY:
            if (name, before, after) in CARRY:
                section = base
                changed = base.replace(before, after, 1)
            elif (name, before, after) in DIRECTED:
                # Mutate only the implementation, leaving the law intact.
                section = base.split("theorem revert_applies_only_selected_change", 1)[0]
                guards = base.split("def mayLand", 1)[1].split("def Preserved", 1)[0]
                section += guards + base.split("def signedPreview", 1)[1]
                changed = base.replace(before, after, 1)
            else:
                section = preview
                changed = head + "def preview" + preview.replace(before, after) + "def readRows" + proofs
            if section.count(before) != 1:
                raise RuntimeError(f"{name} no longer has a unique anchor")
            test.write_text(changed, encoding="utf8")
            run = subprocess.run(["lake", "env", "lean", str(test)], cwd=ROOT,
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 encoding="utf8", check=False)
            print(name, run.stdout, flush=True)
            if run.returncode == 0 or not any(
                failure in run.stdout for failure in
                ("made no progress", "is false", "unsolved goals", "Type mismatch", "Tactic `rfl` failed", "failed to close the goal")
            ):
                raise RuntimeError(f"{name} did not break the expected proof")


if __name__ == "__main__":
    main()
