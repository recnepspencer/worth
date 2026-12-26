#!/usr/bin/env python3
"""Kill the relational-signal composition model's mutants.

Usage: python3 proofs/lean/composition/relational_signal/mutants.py

Each mutant copies this project to a temporary directory, changes one
modelled rule there, and requires `lake build` to fail: a theorem or a
conformance vector must notice. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
F = "RelationalSignalComposition.lean"
W = "RouteWriteSets.lean"
R = "RegionCrossing.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ('drop edges on closure', 'ReadingMarks.lean', 'key :: seen', 'if seen.isEmpty then [key] else seen'),
    ('first crossing only', 'ReadingMarks.lean', 'xs.foldl mark []', '(xs.take 1).foldl mark []'),
    ('skip flagged nodes', 'ReadingMarks.lean', 'key :: seen', 'if seen.length > 0 then seen else key :: seen'),
    ('clear at old pin', 'ReadingMarks.lean', ':= seen\ndef advance', ':= []\ndef advance'),
    ('reuse undo position', 'ReadingMarks.lean', 'position + 1', 'if _undo then position else position + 1'),
    ('ignore projected height', 'ReadingMarks.lean', 's.height,', '0,'),
    ('sort neighbours', 'ReadingMarks.lean', 's.neighbours.take limit', 's.neighbours.mergeSort.take limit'),
    ('batch identities only', 'ReadingMarks.lean', 's.batches.flatten.take limit', '(s.batches.flatten.take limit).map Prod.fst'),
    ('omit truncation', 'ReadingMarks.lean', 'decide (limit < s.batches.flatten.length)', 'false'),
    ('per-source limit', 'ReadingMarks.lean', 's.batches.flatten.take limit', '(s.batches.map (fun xs => xs.take limit)).flatten'),
    ('omit zero-read child', 'ReadingMarks.lean', 's.children,', '([] : List Nat),'),
    ('cluster-specific table', 'ReadingMarks.lean', 's.table,', '(if s.lane == 0 then s.table else 0),'),
    ('global lane only', 'ReadingMarks.lean', 's.lane)', '0)'),
    ("range: a commit may be stamped no newer than a row it finds", F,
     "def Predates (r : Rows) (s : Nat) : Prop := ∀ k v, r k = some v → v < s",
     "def Predates (r : Rows) (s : Nat) : Prop := ∀ k v, r k = some v → v ≤ s"),
    ("range: the newest stamp skips a key", F,
     "  | n + 1 => maxOpt (newest r lo n) (r (lo + n))",
     "  | n + 1 => newest r lo n"),
    ("range: the count ignores absent rows", F,
     "  | n + 1 => count r lo n + (if (r (lo + n)).isSome then 1 else 0)",
     "  | n + 1 => count r lo n + 1"),
    ("range: a write keeps an older stamp", F,
     "  if c.written k then some c.stamp else if c.removed k then none else r k",
     "  if c.written k then some (c.stamp - 1) else if c.removed k then none else r k"),
    ("range: a vector verdict is flipped", F,
     "  ⟨[], [3], [], 5, 5, false⟩,",
     "  ⟨[], [3], [], 5, 5, true⟩,"),
    ("faults: unwinding restores nothing", F,
     "  | (i, v) :: rest, o => unwind rest (set o i v)",
     "  | (i, v) :: rest, o => unwind rest o"),
    ("faults: the journal keeps the new output", F,
     "    | .ok v => settle st f rest (set o i (f v)) ((i, o i) :: j)",
     "    | .ok v => settle st f rest (set o i (f v)) ((i, f v) :: j)"),
    ("faults: a failed read is taken for an absent row", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => settle st f rest (set o i (f 0)) ((i, o i) :: j)"),
    ("faults: a failed read is parked and skipped", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => settle st f rest o j"),
    ("faults: a refusal keeps what it settled", F,
     "    | .failed => (false, unwind j o)",
     "    | .failed => (false, o)"),
    ("faults: a vector output is wrong", F,
     "  ⟨[(100, 4), (300, 6)], [200], true, [9, 3, 13, 3]⟩,",
     "  ⟨[(100, 4), (300, 6)], [200], true, [9, 3, 3, 3]⟩,"),
    ("fork: a shared page is written in place", F,
     "  if names a pages (b p) then",
     "  if false then"),
    ("fork: the sharing check misses the last page", F,
     "  if names a pages (b p) then",
     "  if names a (pages - 1) (b p) then"),
    ("fork: the copy lands on a live page", F,
     "    (⟨fun id => if id = h.next then copy else h.page id, h.next + 1⟩,",
     "    (⟨fun id => if id = b p then copy else h.page id, h.next + 1⟩,"),
    ("fork: a vector read is wrong", F,
     "    [0, 1, 2, 3, 10, 11, 99, 13, 20, 21, 22, 23, 30, 31, 32, 33]⟩,",
     "    [0, 1, 2, 3, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33]⟩,"),
    ("routes: a route reports all but its first write", W,
     "def report (writes : Writes) : List Nat := writes.map (·.1)",
     "def report (writes : Writes) : List Nat := (writes.drop 1).map (·.1)"),
    ("routes: a three-way route visits only the keys its target changed", W,
     "(keys.filter fun k => target k != base k || source k != base k)",
     "(keys.filter fun k => target k != base k)"),
    ("routes: a target is revisited only for written inputs", W,
     "  | .node i => decide (i < j) && (new i).value != (old i).value",
     "  | .node _ => false"),
    ("routes: a reread target keeps its recorded output", W,
     "    else run (p.nodes j) (envAt inputs memos j)",
     "    else old j"),
    ("routes: state kept for another head is used", W,
     "  entry.bind fun e => if e.head = head then some e.memos else none",
     "  entry.bind fun e => some e.memos"),
    ("routes: a cold head settles from nothing", W,
     "  | none => scratch p after",
     "  | none => settle p (fun _ => blank) after (report writes)"),
    ("routes: the recorded replacement keeps the new output twice", W,
     "  if before j = after j then none else some (before j, after j)",
     "  if before j = after j then none else some (after j, after j)"),
    ("routes: a move past a commit with no record keeps the state", W,
     "    | some memos, some d => some ⟨head, change d memos⟩",
     "    | some memos, some d => some ⟨head, change d memos⟩\n    | some memos, none => some ⟨head, memos⟩"),
    ("routes: redo moves the state backward", W,
     "        h.point b (some (moveBy br to node.delta forward))",
     "        h.point b (some (moveBy br to node.delta backward))"),
    ("routes: redo lands on any commit", W,
     "      if to < h.next ∧ node.parent = br.head then",
     "      if to < h.next then"),
    ("routes: the fence skips what a settled target read", W,
     "      holds (envAt (apply head writes) result j) (own j).trace",
     "      true"),
    ("routes: the fence skips the targets a write newly reaches", W,
     "    else !touched (report writes) kept result j",
     "    else true"),
    ("routes: a fast-forward takes the state of any head", W,
     "        h.point b (some ⟨to, (entryAt from_.entry to).map fun memos => ⟨to, memos⟩⟩)",
     "        h.point b (some ⟨to, from_.entry.map fun e => ⟨to, e.memos⟩⟩)"),
    ("routes: a vector output is wrong", W,
     "  3, 0, 11, 0, 12, 3, 30,",
     "  3, 0, 11, 0, 12, 6, 60,"),
    ("regions: record no region for an empty probe", R,
     "(_answer : List Nat) (region : Region) : Option Region := some region",
     "(answer : List Nat) (region : Region) : Option Region := if answer.isEmpty then none else some region"),
    ("regions: compare only the new image", R,
     "  let old := held region change.before\n", "  let old := held region []\n"),
    ("regions: post no image in the whole index", R,
     "  [(.owner p.owner, position r p), (.whole, position r p)]",
     "  [(.owner p.owner, position r p)]"),
    ("regions: drop the row ID from a first key's tie", R,
     "p.key * width + r\n", "p.key * width + r - r\n"),
    ("proposals: reuse whatever was found empty", R,
     "  | some p => !crossed (evidence p.before p.after) memo",
     "  | some p => memo.answer.isEmpty || !crossed (evidence p.before p.after) memo"),
    ("proposals: bind the proof to a stamp", R,
     "decide (c.token = receiver.token)", "decide (c.stamp = receiver.stamp)"),
    ("proposals: test only the last phase", R,
     "  if outside.all (quiet memo) then", "  if (outside.drop (outside.length - 1)).all (quiet memo) then"),
    ("proposals: a missing phase is clear", R,
     "  | none => false\n  | some p => !crossed", "  | none => true\n  | some p => !crossed"),
    ("proposals: trust the receiver's recompute flag", R,
     "  if stands receiver clear then", "  if stands receiver clear || !receiver.recompute then"),
    ("reopen: drop region edges on export", R,
     "  | .region ⟨.owner o, low, high, ordered⟩ => some (.region 0 o low high ordered)",
     "  | .region ⟨.owner _, _, _, _⟩ => none"),
    ("reopen: number regions among regions only", R,
     "def restored (deps : List Dep) : List (Nat × Region) := deps.zipIdx.filterMap edge",
     "def restored (deps : List Dep) : List (Nat × Region) :=\n"
     "  (deps.filter fun d => (edge (d, 0)).isSome).zipIdx.filterMap edge"),
    ("reopen: swap the lane tags", R,
     "if tag = 0 then .owner o else .whole", "if tag = 0 then .whole else .owner o"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True, encoding="utf-8")


def kill(label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "relational_signal"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py", "theorems.json"))
        (project / name).write_text(source.replace(production, mutant), encoding="utf-8")
        result = build(project)
    errors = (result.stdout + result.stderr).count("error:")
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    survivors = [m[0] for m in MUTANTS if not kill(*m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
