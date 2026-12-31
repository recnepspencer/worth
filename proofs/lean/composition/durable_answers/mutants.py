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


LINE_MUTANTS = (
    ("compare endpoints only", "steps.any differs",
     "steps.getLast?.map Step.old != steps.head?.map Step.new"),
    ("drop Area", "| .area => s.old != s.new", "| .area => false"),
    ("follow second parent blindly", "if !restamp && logged then", "if true then"),
    ("restamp imports evidence", "if !restamp && logged then", "if logged then"),
    ("accept missing history", "| none => .foreignLine", "| none => .current"),
    ("checked place hides newer changes", "prior || retired newer", "prior"),
)


COMPOSITION_MUTANTS = (
    ("drop an empty probe from the selection", "empty with probed := true", "empty with probed := false"),
    ("record a different field", ".fields (· == i)", ".fields (· == i + 1)"),
    ("forget a recorded column", "q.cells.find?", "q.cells.tail.find?"),
    ("compare merge to target only", "edge q (head issued s) w", "edge q (head issued t) w"),
    ("skip the asking edge", ".edit (edge q (head issued p) w)", ".edit (edge q w w)"),
    ("collapse absence into zero", "| some n => n + 1", "| some n => n"),
    ("omit area history", "| .region => .area", "| .region => .other"),
)


CASE_MUTANTS = (
    ("ignore changed output", "b.producer, b.diameter,", "b.producer, 0,"),
    ("include branch head", "b.producer, b.diameter,", "b.producer + b.head, b.diameter,"),
    ("preview answers only", "answers.all (current now)", "true"),
    ("permit deadline equality", "&& now < b.deadline", "&& now ≤ b.deadline"),
    ("count duplicate signer", "then signers.eraseDups", "then signers"),
)


def build(project):
    return subprocess.run(["lake", "build"], cwd=project, capture_output=True, text=True)


with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / HERE.name
    shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
    config = project / "lakefile.toml"
    source = "../../HostSoundness"
    config.write_text(config.read_text().replace(source, (HERE / source).resolve().as_posix()))
    clean = build(project)
    if clean.returncode:
        raise SystemExit(clean.stdout + clean.stderr)
    for module, witness, mutants in (
        ("FrozenClass", "write_vector", MUTANTS),
        ("AnswerLine", "line_vector", LINE_MUTANTS),
        ("AnswerComposition", "composition_vector", COMPOSITION_MUTANTS),
        ("ApprovedCase", "case_vector", CASE_MUTANTS),
    ):
        file = project / f"{module}.lean"
        original = file.read_text()
        line = original[:original.index(f"theorem {witness}")].count("\n") + 1
        for label, anchor, replacement in mutants:
            if original.count(anchor) != 1:
                raise SystemExit(f"stale anchor for {label}")
            file.write_text(original.replace(anchor, replacement))
            result = build(project)
            log = result.stdout + result.stderr
            failure = log.partition(f"error: {module}.lean:{line}:")[2]
            if not (result.returncode and "Tactic `decide` proved" in failure and "is false" in failure):
                raise SystemExit(f"{label} lacked a vector counterexample\n{log}")
            print(f"killed: {label}")
        file.write_text(original)
    total = len(MUTANTS) + len(LINE_MUTANTS) + len(COMPOSITION_MUTANTS) + len(CASE_MUTANTS)
    print(f"{total}/{total} killed by counterexamples")
