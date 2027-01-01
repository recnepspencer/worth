#!/usr/bin/env python3
"""Kill the live footprint model's mutants.

Usage: python3 proofs/lean/live_footprint/mutants.py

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
MODEL = "LiveFootprint.lean"

# (label, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str]] = [
    ("drop posting routes", "(old.toList ++ new.toList).map (Key.posting a)", "[]"),
    ("omit departing posting", "(old.toList ++ new.toList).map (Key.posting a)", "new.toList.map (Key.posting a)"),
    ("omit arriving posting", "(old.toList ++ new.toList).map (Key.posting a)", "old.toList.map (Key.posting a)"),
    ("drop the name record", ".name n :: (old.toList ++ new.toList).map Key.holder",
     "(old.toList ++ new.toList).map Key.holder"),
    ("drop the old holder", "(old.toList ++ new.toList).map Key.holder", "new.toList.map Key.holder"),
    ("drop the new holder", "(old.toList ++ new.toList).map Key.holder", "old.toList.map Key.holder"),
    ("selector suppresses a point", ".row .. | .placement .. | .posting .. => true",
     ".placement .. | .posting .. => true"),
    ("selector suppresses a join", ".row .. | .placement .. | .posting .. => true", ".row .. => true"),
    ("retire old routes before revalidation", "List Key := old ++ next", "List Key := next"),
    ("omit relation and edge keys", "(keys c).any fun k => fp.contains k",
     "match c with | .write e a => fp.contains (.row e a) | _ => false"),
    ("omit endpoint placement routes", "key :: .placement src :: .placement dst :: identified.toList.map Key.placement",
     "key :: identified.toList.map Key.placement"),
    ("skip installed head check", "Bool := sample != head", "Bool := false"),
    ("route on the new value only", "moved || old.matchesRegion || new.matchesRegion\n\ndef fullJudge", "moved || new.matchesRegion\n\ndef fullJudge"),
    ("skip undecidable positions", "!eligible || uncertain || moved", "!eligible || moved"),
    ("crossed instead of touched", "moved || old.matchesRegion || new.matchesRegion\n\ndef fullJudge", "moved || (old.matchesRegion != new.matchesRegion)\n\ndef fullJudge"),
    ("route on a withheld field", "!eligible || uncertain || moved", "uncertain || moved"),
    ("wrong shared sibling", "x = (d.1, d.2)", "x = (d.1, d.1)"),
    ("retire leaves a stale posting", "installed.erase p", "installed"),
    ("a stale posture prunes", "if v.stable == some held then", "if true then"),
    ("uncertain positions omitted", "if v.uncertain then !after", "if v.uncertain then false"),
    ("only the after tree is stabbed", "if after then v.new else v.old", "if after then v.new else none"),
    ("a withheld range prunes", "if isOpen then Posting.row", "if true then Posting.row"),
    ("a range wakes on another table", "t == x.table &&\n      (if v.stable", "true &&\n      (if v.stable"),
    ("a failed clock loses the narrowed wake", "let failed := fun d fp => (release fp", "let failed := fun d (fp : Option Footprint) => if fp.isSome then 0 else (release fp"),
    ("a narrowed empty judgment lags", "if ys.isEmpty then none else some ys", "some ys"),
    ("redundant walk of every registration",
     "traverse (searches index b xs) ++",
     "traverse (index (fun _ => true)) ++ traverse (searches index b xs) ++"),
    ("the old row uses the destination scope", "&& (visible src || visible dst)", "&& visible dst"),
    ("the new row uses the source scope", "&& (visible src || visible dst)", "&& visible src"),
    ("only physical presence moves count", "(presenceChanged || src != dst)", "presenceChanged"),
    ("a hidden move wakes", "&& (visible src || visible dst)", "&& true"),
    ("only new members are routed", "fallback || hit key old || hit key new", "fallback || hit key new"),
    ("only old members are routed", "fallback || hit key old || hit key new", "fallback || hit key old"),
    ("only edits of the predicate itself are routed", "&& old != new",
     "&& old.map Prod.fst != new.map Prod.fst"),
    ("uncertainty does not fall back", "fallback || hit key old || hit key new",
     "hit key old || hit key new"),
    ("a directory change without a cluster rekey never reaches the fence",
     "let judged := cluster != oldCluster || source != destination",
     "let judged := cluster != oldCluster"),
    ("a page's footprint omits the field it filters by",
     "def pageReads (q : Query) : List Nat := q.filter :: q.order :: q.selected",
     "def pageReads (q : Query) : List Nat := q.order :: q.selected"),
    ("a grouped view's footprint omits the field it filters by",
     "def groupReads (g : Grouping) : List Nat := [g.filter, g.key, g.value]",
     "def groupReads (g : Grouping) : List Nat := [g.key, g.value]"),
    ("the fence tells a raw storage change of a withheld field",
     "(fun f => fp.contains f && disclose h r f != disclose h r' f) ||",
     "(fun f => fp.contains f && r.stored f != r'.stored f) ||"),
    ("a page row carries a withheld field as stored, so an update tells it",
     "(List.range width).map fun f => if f ∈ pageReads q then disclose h r f else .absent",
     "(List.range width).map fun f => if f ∈ pageReads q then"
     " (match r.stored f with | none => .absent | some v => .value v) else .absent"),
    ("a move of the audience's posture does not wake",
     "  moved || w.map Row.id != w'.map Row.id || seen fp h w w'",
     "  w.map Row.id != w'.map Row.id || seen fp h w w'"),
    ("a patch carries fields whose disclosure did not change",
     "  | k, b :: bs, a :: as => (if b = a then [] else [(k, a)]) ++ betweenFrom (k + 1) bs as",
     "  | k, b :: bs, a :: as => [(k, a)] ++ betweenFrom (k + 1) bs as"),
    ("a frame skips the order check and patches reordered rows",
     "  if kept last now ≠ kept now last then .reset now",
     "  if False then .reset now"),
    ("a row moved between buckets is not removed from its old one",
     "          buckets := if now.map Prod.fst = some b then s.buckets else clear s.buckets b e",
     "          buckets := s.buckets"),
    ("a row whose bucket and value are unchanged touches its bucket",
     "  if s.rows e = now then s\n  else",
     "  if False then s\n  else"),
    ("a set touches a bucket it neither left nor joined",
     "      { left with rows := upd left.rows e now, buckets := put left.buckets b e v,\n"
     "                  touched := touch b left.touched }",
     "      { left with rows := upd left.rows e now, buckets := put left.buckets b e v,\n"
     "                  touched := touch b (touch (b + 1) left.touched) }"),
    ("a revocation is applied incrementally instead of rebuilding",
     "  if h ≠ h' ∨ w.map Row.id ≠ w'.map Row.id then rebuild g h' w'",
     "  if w.map Row.id ≠ w'.map Row.id then rebuild g h' w'"),
    ("tied rows and cursors are placed by scope before entity",
     "def tie (r : Row) : Nat := r.id", "def tie (r : Row) : Nat := r.scope * 100 + r.id"),
    ("a page repeats the row its cursor follows",
     "(p.1 == e.1 && p.2 < e.2.1)", "(p.1 == e.1 && p.2 ≤ e.2.1)"),
    ("an exactly full final page offers another cursor",
     "if rows.length > limit then", "if rows.length ≥ limit then"),
    ("the wake vector is wrong",
     "def wakeVector : List Nat := [1, 1, 0, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0]",
     "def wakeVector : List Nat := [1, 1, 0, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 1, 0, 0, 1, 0, 0, 0]"),
    ("a failed key conversion installs the candidate baseline",
     "    | .failed => r.last", "    | .failed => candidate"),
    ("a withheld edit is charged as a commit",
     "(wakes fp h false e.old e.now).toNat", "1"),
    ("a visible edit is dropped at the delivery boundary",
     "(wakes fp h false e.old e.now).toNat", "0"),
    ("a failed read clears the debt", "  | .failed => c\n", "  | .failed => { c with owed := {} }\n"),
    ("a change its pace still holds clears the debt", "  | .held => c\n",
     "  | .held => { c with owed := {} }\n"),
    ("pacing hears what is owed, not what is fresh",
     "if w.fresh.any then generation + 1", "if w.owed.any then generation + 1"),
    ("merging movements drops an earlier lag",
     "lagged := m.lagged + later.lagged", "lagged := later.lagged"),
    ("a posture readopted unseen counts as movement",
     "def Moved.any (m : Moved) : Bool := m.commits > 0 || m.posture",
     "def Moved.any (m : Moved) : Bool := m.commits > 0 || m.posture || m.readopted.isSome"),
    ("a switch is recorded only once the branch is entered",
     "  | .refused => (followed, none)", "  | .refused => (c, none)"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, text=True)


def kill(label: str, production: str, mutant: str) -> bool:
    source = (HERE / MODEL).read_text()
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / HERE.name
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        (project / MODEL).write_text(source.replace(production, mutant))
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
