"""Each bad preview must break a proof, independently of the example vector."""
from pathlib import Path
import re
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


IDENTITY = [
    ("omit accompanying action from digest", "c.choices, c.action, c.rows", "c.choices, c.rows"),
    ("silently rebase on moved head", "∧ current = staged.basis then", "then"),
]

REFERENCES = [
    ("carry stale life", "a.life = b.life ∧", ""),
    ("carry hidden input", "left && right && decide", "left && decide"),
    ("ignore imported key", "if i.requested = i.address ∧", "if"),
    ("lose import inverse", "i.fresh = true ∧ i.inverse = some i.source)) then", "i.fresh = true)) then"),
    ("land the source life", "then some (rows.map Import.target)", "then some (rows.map Import.source)"),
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
    (f"ignore {field}", f"old.{field} = now.{field}", "True")
    for field in ("branches.1", "bases", "identity", "target", "source")
] + [
    ("reverse carried precedence", "then some side else none",
     "then some (if now.identity.1 == .derived then !side else side) else none"),
    ("ignore source ancestry", "descends = true", "True"),
    ("leak withheld ancestry", "readable = true", "True"),
    ("require same source", "(readable = true ∧ descends = true)", "False"),
    ("install target instead of source", "then q.source.map", "then q.target.map"),
    ("drop receiver prerequisite", "some own => some own", "some _ => none"),
    ("prefer prior over receiver", "some own => some own",
     "some own => some (((prior.lookup e.key).map Prod.snd).getD own)"),
    ("copy hidden prerequisite", "if a e.key then some",
     "if a e.key || e.prerequisite.isSome then some"),
    ("reopen hidden conflict", "resolve s.readable s.descends s.prior e) else none",
     "resolve s.readable s.descends s.prior e) else some (e.key, e.question.identity.1, none)"),
]


REFRESH = [
    ("refresh drops earlier round", "carry a {s with receiving := earlier} ++ ", ""),
    ("refresh keeps changed question", "carry a {s with receiving := active}",
     "active.map fun e => (e.key, e.question.identity.1, (s.prior.lookup e.key).map Prod.snd)"),
]


def main():
    base = (ROOT / "MergeCandidate.lean").read_text(encoding="utf8")
    head, body = base.split("def preview", 1)
    preview, proofs = body.split("def readRows", 1)
    (ROOT / ".lake").mkdir(exist_ok=True)
    proofs = proofs.split("-- Workshop quantity", 1)[0] + "end MergeCandidate\n"
    with tempfile.TemporaryDirectory(dir=ROOT / ".lake") as scratch:
        test = Path(scratch) / "Mutant.lean"
        for name, before, after in MUTANTS + DIRECTED + CARRY + REFRESH + IDENTITY + REFERENCES:
            if (name, before, after) in CARRY + REFRESH:
                section = base.split("def transfer", 1)[1].split("def approved", 1)[0]
                if (name, before, after) in REFRESH:
                    section = base.split("def refresh ", 1)[1].split("theorem refresh_lands", 1)[0]
                    changed = base.replace(before, after, 1)
                else:
                    # A vector failure alone must never kill a carry mutant.
                    changed = base.split("-- Host fixture:", 1)[0].replace(before, after, 1)
                    changed += "end MergeCandidate\n"
            elif (name, before, after) in IDENTITY:
                # Require the universal law to fail even without its example vector.
                section = base.split("def sealCandidate", 1)[1].split(
                    "theorem candidate_inspect_vote_land_identity", 1)[0]
                changed = base.split("def sampleCandidate", 1)[0].replace(before, after, 1)
                changed += "end MergeCandidate\n"
            elif (name, before, after) in REFERENCES:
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
            if (name, before, after) in CARRY + REFRESH:
                proof = {
                    "require same source": "unchanged_fork_transfers",
                    "leak withheld ancestry": "carry_projection",
                    "reopen hidden conflict": "carry_projection",
                    "drop receiver prerequisite": "receiver_keeps_prerequisite",
                    "prefer prior over receiver": "receiver_keeps_prerequisite",
                    "copy hidden prerequisite": "carry_projection",
                }.get(name, "carry_installs_approved_outcome")
                if (name, before, after) in REFRESH:
                    proof = "refresh_lands_shown_choices"
                start = changed.index(f"theorem {proof} ")
                end = changed.index("\n\n", start)
                lines = range(changed.count("\n", 0, start) + 1, changed.count("\n", 0, end) + 2)
                errors = re.findall(r"Mutant.lean:(\d+):\d+: error:", run.stdout)
                if (name, before, after) in REFRESH:
                    vectors = changed.index("theorem carry_vectors")
                    if not any(int(line) > changed.count("\n", 0, vectors) for line in errors):
                        raise RuntimeError(f"{name} survived carry_vectors")
                if not any(int(line) in lines for line in errors):
                    raise RuntimeError(f"{name} did not break {proof}")
            if (name, before, after) in IDENTITY:
                proof = "candidate_inspect_vote_land_identity"
                first = changed.split(f"theorem {proof}", 1)[0].count("\n") + 1
                errors = re.findall(r"Mutant.lean:(\d+):\d+: error:", run.stdout)
                if not errors or min(map(int, errors)) < first:
                    raise RuntimeError(f"{name} did not break {proof}")
            if run.returncode == 0 or not any(
                failure in run.stdout for failure in
                ("`grind` failed", "made no progress", "is false", "unsolved goals", "Type mismatch", "Tactic `rfl` failed", "failed to close the goal", "Application type mismatch", "Tactic `apply` failed")
            ):
                raise RuntimeError(f"{name} did not break the expected proof")


if __name__ == "__main__":
    main()
