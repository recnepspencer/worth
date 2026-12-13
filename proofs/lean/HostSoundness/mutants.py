#!/usr/bin/env python3
"""Kill the host soundness models' mutants.

Usage: python3 proofs/lean/HostSoundness/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import concurrent.futures
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
P = "PostureSoundness.lean"
C = "CacheRefinement.lean"
T = "Tier1Exposure.lean"
W = "WatermarkIdempotency.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("posture: the reach walks memberships from group to member", P,
     "  | group {m g : Nat} : Reach A P m → A.groups m g = true → Reach A P g",
     "  | group {m g : Nat} : Reach A P m → A.groups g m = true → Reach A P g"),
    ("posture: the reach follows a holding's own id, not its parent", P,
     "      Reach A P s → A.grants i t = some h → h.subject = s → h.parent = some x →\n"
     "      A.grants x u = some l → Reach A P l.subject",
     "      Reach A P s → A.grants i t = some h → h.subject = s → h.parent = some x →\n"
     "      A.grants i u = some l → Reach A P l.subject"),
    ("posture: a revocation removes the id's grant on every target", P,
     "    | some _ => { A with grants := fun i u => if i = id ∧ u = t then none else A.grants i u }",
     "    | some _ => { A with grants := fun i u => if i = id then none else A.grants i u }"),
    ("posture: a re-grant forgets the replaced holder's lane", P,
     "    | some old => [laneOf old.subject t, laneOf h.subject t]",
     "    | some old => [laneOf h.subject t]"),
    ("posture: a grant installs no window boundary", P,
     "  | .grant _ t h, ℓ => if ℓ = laneOf h.subject t then windowOf h else []",
     "  | .grant _ _ _, _ => []"),
    ("posture: the branch's protection lane is not folded", P,
     "  | .branch b => b = B\n  | .subject s => Reach A P s",
     "  | .branch _ => False\n  | .subject s => Reach A P s"),
    ("posture: the folded preimage drops the boundaries reached", P,
     "  if Folded A P B ℓ then some ((A.lanes ℓ).changes, reached (A.lanes ℓ) now) else none",
     "  if Folded A P B ℓ then some ((A.lanes ℓ).changes, 0) else none"),
    ("posture: relation binding ignores conflict rules", P,
     "def Policy.relationBound (pol : Policy) : Bool := pol.inherits || pol.withholds",
     "def Policy.relationBound (pol : Policy) : Bool := pol.inherits"),
    ("posture: a grant's expiry is inclusive", P,
     "  (∀ v, h.validFrom = some v → v ≤ now) ∧ (∀ e, h.expiresAt = some e → now < e)",
     "  (∀ v, h.validFrom = some v → v ≤ now) ∧ (∀ e, h.expiresAt = some e → now ≤ e)"),
    ("posture (S8): a membership change also moves the group's lane", P,
     "  | .membership m _ _ => [.subject m]",
     "  | .membership m g _ => [.subject m, .subject g]"),
    ("posture: a relation move keeps the relation epoch", P,
     "  if world h = world s.head then s.epoch else h",
     "  s.epoch"),
    ("posture: every commit is its own relation epoch (a data commit rotates it)", P,
     "  if world h = world s.head then s.epoch else h",
     "  h"),
    ("posture (S8): a subject's grants on every branch fold into each", P,
     "  | .subjectOn s b => Reach A P s ∧ b = B",
     "  | .subjectOn s _ => Reach A P s"),
    ("memo: the key binds the posture without its relation epoch", C,
     "  (recipe, postureOf e s, rows.map (fun r => (r, version e s c r)))",
     "  (recipe, (image s.auth e.P e.B s.now, none), rows.map (fun r => (r, version e s c r)))"),
    ("memo: the key drops the posture", C,
     "  (recipe, postureOf e s, rows.map (fun r => (r, version e s c r)))",
     "  (recipe, (fun _ => none, none), rows.map (fun r => (r, version e s c r)))"),
    ("memo: the key drops the footprint versions", C,
     "  (recipe, postureOf e s, rows.map (fun r => (r, version e s c r)))",
     "  (recipe, postureOf e s, rows.map (fun r => (r, 0)))"),
    ("aggregate: the delta path runs although the posture moved", C,
     "    else if q = postureOf e h.st then",
     "    else if True then"),
    ("aggregate: a head move keeps the tree", C,
     "    if q = postureOf e h.st ∧ at_ = h.st.head then (h, .reread 0)",
     "    if q = postureOf e h.st then (h, .reread 0)"),
    ("aggregate: the delta keeps the changed rows", C,
     "fun r => if r ∈ cs then seen e h.st h.st.head r else tree r) }",
     "fun r => tree r) }"),
    ("cache vector: a change of a hidden row moves its version", C,
     "  then e.ver c r else 0",
     "  then e.ver c r else e.ver c r"),
    ("cache vector: a lookup records nothing", C,
     "    ({ h with memo := (key e h.st recipe c rows, fresh e h.st recipe c rows) :: h.memo },",
     "    (h,"),
    ("cache vector: a refresh under a standing posture rebuilds", C,
     "      match e.changed at_ h.st.head with",
     "      match (none : Option (List Nat)) with"),
    ("cache vector: a row out of the footprint reruns the memo", C,
     "      .answered (find (key e h.st 0 c footprint) h.memo).isSome (lookup e 0 c footprint h).2)",
     "      .answered (find (key e h.st 0 c rows) h.memo).isSome (lookup e 0 c rows h).2)"),
    ("tier one: the fold keeps the laxer policy", T,
     "  if rank right > rank left then right else left",
     "  if rank right < rank left then right else left"),
    ("tier one: a secret read registers", T,
     "  outputPolicy (reads.map Read.field) != .secret && reads.all (fun rd => rd.row == subject)",
     "  reads.all (fun rd => rd.row == subject)"),
    ("tier one: a read of another row registers", T,
     "  outputPolicy (reads.map Read.field) != .secret && reads.all (fun rd => rd.row == subject)",
     "  outputPolicy (reads.map Read.field) != .secret"),
    ("keyed: a retired windowed key re-executes (no watermark check)", W,
     "    if predates L.watermark k.issued then (L, .unknown)",
     "    if false then (L, .unknown)"),
    ("keyed: an unbounded key is issued at the epoch and retired", W,
     "  | .unbounded _ => MAXT\n",
     "  | .unbounded _ => 0\n"),
    ("keyed: a retired receipt's effect ids outlive it", W,
     "    recorded := fun raw => if gone L before raw = true then [] else L.recorded raw }",
     "    recorded := L.recorded }"),
    ("keyed: the watermark may fall", W,
     "  | some m => max m (min before MAXT)",
     "  | some m => min before MAXT"),
    ("keyed: the retirement cutoff is inclusive", W,
     "  | some r => decide (r.issued < mark L before)",
     "  | some r => decide (r.issued ≤ mark L before)"),
    ("effects: StillUncertain returns an in-flight effect to pending", W,
     "  | some _, .stillUncertain => ({ L with effects := upd L.effects id (some .uncertain) }, .recorded)",
     "  | some _, .stillUncertain => ({ L with effects := upd L.effects id (some .pending) }, .recorded)"),
    ("effects: an uncertain effect may be claimed", W,
     "  if L.effects id = some .pending then\n    ({ L with effects := upd L.effects id (some .inflight)",
     "  if L.effects id = some .pending ∨ L.effects id = some .uncertain then\n"
     "    ({ L with effects := upd L.effects id (some .inflight)"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, name: str, production: str, mutant: str) -> tuple[str, bool, int]:
    source = (HERE / name).read_text()
    if source.count(production) != 1:
        return f"| {label} | stale: production text occurs {source.count(production)} times |", False, 0
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "HostSoundness"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py", "__pycache__"))
        (project / name).write_text(source.replace(production, mutant))
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    return f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |", killed, errors


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    jobs = max(1, min(4, os.cpu_count() or 1))
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        results = list(pool.map(lambda m: kill(*m), MUTANTS))
    survivors = []
    for (label, *_), (row, killed, _) in zip(MUTANTS, results):
        print(row)
        if not killed:
            survivors.append(label)
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
