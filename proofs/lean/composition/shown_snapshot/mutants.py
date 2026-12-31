"""Only a counterexample reduced by Lean counts. A build error alone never does."""
from pathlib import Path
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
DISPLAY = "ShownSnapshot.lean"
JOB = "DisplayQuestion.lean"
MUTANTS = [
    ("carry across a changed read", DISPLAY,
     "observe old.inputs subject = observe next.inputs requested then", "True then"),
    ("compare head before replay", DISPLAY, "match receipt with",
     "if reviewed != live then .moved else match receipt with"),
    ("ignore changed request", DISPLAY, "if saved = request then .replayed else .conflict\n  | none",
     "if true then .replayed else .conflict\n  | none"),
    ("accept stale review", DISPLAY, "if reviewed = live then .executed", "if true then .executed"),
    ("arm at equality", DISPLAY, "decide (now < t) then", "decide (now ≤ t) then"),
    ("collect a hidden deadline", DISPLAY, "if shown && decide", "if true && decide"),
    ("forget earlier sibling", DISPLAY, "min t (later.getD t)", "t"),
    ("judge only the draft", DISPLAY, "max draft wall < deadline)", "draft < deadline)"),
    ("trust rolled back clock", DISPLAY, "floor ≤ wall ∧ max draft wall < authority", "True ∧ max draft wall < authority"),
    ("suppress empty row diffs", DISPLAY, "debt a es > 0 ||",
     "(debt a es > 0 && decide (base.inputs.rows ≠ current.inputs.rows)) ||"),
    ("omit rows", DISPLAY, "rowWake a.table b.table ||", "false ||"),
    *((f"omit {field}", DISPLAY,
       f"observes ({rule} a.hidden) ({rule} b.hidden) a.{field} b.{field}", "false")
      for field, rule in (("edges", "edgeVisible"), ("coverage", "readable"), ("names", "disclosedAt"))),
    ("ignore the before side", DISPLAY, "(was || now)", "now"),
    ("ignore the edge identity", DISPLAY, "e.identity.all (visible h)", "true"),
    ("ignore a retired name", DISPLAY, "  | .retired x => (x.owner.map (fun o => [o]) |>.getD x.entities).all (visible h)",
     "  | .retired _ => false"),
    ("sample head after pin", DISPLAY, "r.publish result.stored = r.reply.view",
     "r.publish result.stored = r.atInstall"),
    ("ignore hidden rows", DISPLAY, "a.rows.filter (readable a.hidden)", "a.rows"),
    ("include retired group members", DISPLAY, "m.1 && liveHolder h m.2", "liveHolder h m.2"),
    ("accept against raw head", DISPLAY, "decide (pin.rights = current.rights)",
     "decide (pin.rights = current.rights ∧ pin.commit = current.commit)"),
    ("skip acceptance deadline", DISPLAY, "&& !expired now deadline", "&& true"),
    ("ignore disclosure at acceptance", DISPLAY, "decide (pin.rights = current.rights)", "true"),
    ("detach published outputs", DISPLAY, "r.publish result.stored = r.reply.view", "True"),
    ("commit without generation", DISPLAY, "r.publish result.stored = r.reply.view",
     "r.publish result.stored = {r.reply.view with version := 0}"),
    ("advance on poll", DISPLAY, "if e.failed then .failed else .held",
     "if e.failed then .failed else .told"),
    ("reset on disclosure change", DISPLAY, "then .withdrawn", "then .reset"),
    ("ignore accepted deadline", DISPLAY, "|| expired now deadline", "|| false"),
    *((f"ignore job {field}", JOB, f"reply.{field} = wanted.{field}", "True")
      for field in ("launch", "view", "question")),
]


def build(project):
    return subprocess.run([str(Path.home() / ".elan/bin/lake"), "build"], cwd=project,
                          capture_output=True, text=True)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake"))
        config = project / "lakefile.toml"
        text = config.read_text()
        for src in ("../../live_footprint", "../stopped_attempt"):
            text = text.replace(src, (HERE / src).resolve().as_posix())
        config.write_text(text)
        clean = build(project)
        if clean.returncode:
            raise SystemExit(clean.stdout + clean.stderr)
        failures = []
        for label, module, anchor, replacement in MUTANTS:
            file = project / module
            original = file.read_text()
            if original.count(anchor) != 1:
                raise SystemExit(f"stale anchor for {label}")
            file.write_text(original.replace(anchor, replacement))
            result = build(project)
            file.write_text(original)
            output = result.stdout + result.stderr
            killed = (result.returncode and "Tactic `decide` proved that the proposition" in output
                      and "is false" in output)
            print(label, "counterexample" if killed else "FAILED")
            if not killed:
                failures.append(label)
                print(output)
        print(f"{len(MUTANTS) - len(failures)}/{len(MUTANTS)} killed by counterexamples")
        return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
