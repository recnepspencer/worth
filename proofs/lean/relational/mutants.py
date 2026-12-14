#!/usr/bin/env python3
"""Kill the relational Lean models' mutants.

Usage: python3 proofs/lean/relational/mutants.py

Each mutant changes one rule in a temporary copy of the project. A proof
or conformance vector must fail in Lean. Restore the rule before applying
the next change. The checkout is never edited.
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
MUTANTS: list[tuple[str, str, str, str]] = [
    *[(f"waves: omit {field}", "SpeculativeWaves.lean",
       f"a.{field} == b.{field}", "true")
      for field in ("graph", "tolerant", "clock", "skipped", "watches", "subjects", "context")],
    ("waves: reuse a different producer", "SpeculativeWaves.lean",
     "ticket.key == k &&", "true &&"),
    ("waves: trust the plan for its kernel", "SpeculativeWaves.lean",
     "valid saved now", "_k.2 == 2 || valid saved now"),
    ("waves: leak lower rank overlays", "SpeculativeWaves.lean",
     "j.1 == k.1 && prior j k", "prior j k"),
    ("waves: run a deferred reader", "SpeculativeWaves.lean",
     "!deferred k", "true"),
    ("waves: discard other ranks on rescan", "SpeculativeWaves.lean",
     "prior k e.key &&", "k.1 == e.key.1 && prior k e.key &&"),
    ("waves: reverse rank priority", "SpeculativeWaves.lean",
     "if prior x y then x else y", "if prior x y then y else x"),
    ("waves: retain an invalid suffix", "SpeculativeWaves.lean",
     "(hit || e.key.1 != k.1)", "true"),
    ("fork: duplicate overlay", "Environment.lean",
     "++ link s.overlay", "++ link s.overlay ++ link s.overlay"),
    ("fork: materialize row root", "Environment.lean",
     "s.rows, s.basis, s.overlay", "s.rows.map Nat.succ, s.basis, s.overlay"),
    ("fork: forget prior exclusion", "Environment.lean",
     "if keep then cut else now", "if keep then 0 else now"),
    ("fork: ignore new exclusion", "Environment.lean",
     "if keep then cut else now", "if keep then cut else cut"),
    ("floor: destination only", "GroupFloor.lean",
     "old.filter (matchesRow o b) ≠ [] ∨ fresh.filter", "fresh.filter"),
    ("floor: add parent totals", "GroupFloor.lean",
     "(source [member 1 100, member 2 a, member 3 b] 1 7).2",
     "(source [member 1 100, member 2 a] 1 7).2 + (source [member 1 100, member 3 b] 1 7).2"),
    ("floor: skip old departure", "GroupFloor.lean",
     "member 1 credit 8, member 2 debit", "member 1 credit 7, member 2 debit"),
    ("floor: stamp unchecked history", "GroupFloor.lean",
     "(selected : History h c) : History h c", "(selected : History h c) : History h true"),
    ("prefix: omit touched source equality", "CommitExactness.lean",
     "(land : current.Perm (old ++ right))", "(land : current.Perm right)"),
    ("group: skip old-key removal", "GroupSum.lean",
     "xs.filter (survives old) ++ fresh", "xs ++ fresh"),
    ("group: ignore value-only edits", "GroupSum.lean",
     "if old = fresh then xs", "if old.map Prod.fst = fresh.map Prod.fst then xs"),
    ("group: saturate the sum at i64", "GroupTree.lean",
     "let result := (n + m, x + y)",
     "let result := (n + m, max (-2^63 : Int) (min (2^63 - 1) (x + y)))"),
    ("group: accept a foreign slot binding", "GroupSum.lean",
     "if stored = expected then", "if True then"),
    ("group: skip head membership on an old pin", "GroupPin.lean",
     "owners a && stamp old == stamp now", "owners a"),
    ("fence: summary drops the newest stamp", "CommitExactness.lean",
     "((slice s lo hi).length, newest (slice s lo hi))", "((slice s lo hi).length, 0)"),
    ("fence: a put reuses the current stamp", "CommitExactness.lean",
     "| .put k => ⟨⟨k, s.clock + 1⟩ ::", "| .put k => ⟨⟨k, s.clock⟩ ::"),
    ("fence: a delete leaves its row", "CommitExactness.lean",
     "| .delete k => ⟨s.rows.filter (fun r => r.key != k), s.clock + 1⟩", "| .delete k => ⟨s.rows, s.clock + 1⟩"),
    ("split: stop at missing child", "TypedSplit.lean",
     "if shared then name else disputeRoot top rest", "name"),
    ("split: climb past shared parent", "TypedSplit.lean",
     "if shared then name else disputeRoot top rest", "disputeRoot top rest"),
    ("split: restamp a joined history", "TypedSplit.lean",
     "if joins then chosen else prior.getD landing", "prior.getD landing"),
    ("split: replay at source time", "TypedSplit.lean",
     "prior.getD landing", "prior.getD chosen"),
    ("split: restamp historical retirement", "TypedSplit.lean",
     "prior.getD landing", "landing"),
    ("split: retain losing index entries", "TypedSplit.lean",
     "!changed.contains x.2", "true"),
    ("split: omit winning index entries", "TypedSplit.lean",
     "++ claims.map Prod.swap", "++ []"),
    ("split: drop value bytes", "TypedSplit.lean",
     "++ frame column", "++ frame []"),
    ("split: drop a split sibling", "TypedSplit.lean",
     "parts.map fun x =>", "(parts.take 1).map fun x =>"),
    ("split: retain a retired holder", "TypedSplit.lean",
     "x.1 != p", "true"),
    ("split: match any occurrence of a label", "TypedSplit.lean",
     "p.isPrefixOf x.1", "p.isSuffixOf x.1"),
    ("split: pick first visible", "TypedSplit.lean",
     "| [_], [h] => [1, h]", "| _, [h] => [1, h]"),
    ("split: ignore a changed back link", "TypedSplit.lean",
     "((p ^^ c) ^^ p') ^^ c'", "((p ^^ c) ^^ p') ^^ p'"),
    ("split: stay on the same head", "TypedSplit.lean",
     "(heads.2, heads.1)", "(heads.1, heads.2)"),
    ("split: keep losing children", "TypedSplit.lean",
     "lost.filter fun x => !visited.contains x.1", "lost.filter fun _ => true"),
    ("split: skip losing paths", "TypedSplit.lean",
     "let visited := (chosen ++ lost).map Prod.fst\n  (lost.filter", "let visited := chosen.map Prod.fst\n  (lost.filter"),
    ("split: skip winning paths", "TypedSplit.lean",
     "let visited := (chosen ++ lost).map Prod.fst\n  (lost.filter", "let visited := lost.map Prod.fst\n  (lost.filter"),
    ("split: forget the parent", "TypedSplit.lean", "base ++ parent ++", "base ++"),
    ("split: drop the scheme namespace", "TypedSplit.lean", "frame program ++ frame scheme", "frame scheme"),
    ("split: omit scheme version", "TypedSplit.lean", "leBytes 2 version ++", ""),
    ("split: omit role tag", "TypedSplit.lean", "leBytes 2 tag ++", ""),
    ("split: omit fingerprint digest", "TypedSplit.lean", "++ leBytes 8 schema", ""),
    ("split: unframed column", "TypedSplit.lean", "++ frame column", "++ column"),
    ("split: truncate to one word", "TypedSplit.lean", "++ frame column", "++ frame (column.take 8)"),
    ("split: allow oversize column", "TypedSplit.lean", "size ≤ 4096", "size ≤ 4097"),
    ("split: persist caller order", "TypedSplit.lean",
     "(xs.map mint).mergeSort (fun a b => decide (a ≤ b))", "xs.map mint"),
    ("naming: an accepted order need not run sources first", "PersistentNaming.lean",
     "sourced : ∀ pre op post, order = pre ++ op :: post → ∀ step ∈ batch[op]?, ∀ j ∈ step.sources, j ∈ pre",
     "sourced : True"),
    ("naming: a minted input reads the wrong part", "PersistentNaming.lean",
     "(out op).bind fun names => names[part]?", "(out op).bind fun names => names[0]?"),
    ("naming: split children share one name", "PersistentNaming.lean",
     "(List.range parts).map (.split parent)", "(List.range parts).map (fun _ => .split parent 0)"),
    ("naming: the order check skips the sources", "PersistentNaming.lean",
     "(batch[op]?.all fun step => step.sources.all (pre.contains ·)) && sourcedFrom", "sourcedFrom"),
    ("tree diff: skip subtrees holding as many entries", "TreeDiff.lean",
     "if s.id = t.id then diff pol fuel xs ys", "if s.flat.length = t.flat.length then diff pol fuel xs ys"),
    ("tree diff: skip subtrees with the same newest value", "TreeDiff.lean",
     "if s.id = t.id then diff pol fuel xs ys",
     "if (s.flat.map (·.val)).foldl max 0 = (t.flat.map (·.val)).foldl max 0 then diff pol fuel xs ys"),
    ("tree diff: an entry before the other side's subtree reads as inserted", "TreeDiff.lean",
     "if x.key < first t then removed x ::", "if x.key < first t then inserted x ::"),
    ("tree diff: matched entries skip the value check", "TreeDiff.lean",
     "if x.val = y.val then [] else [⟨x.key, some x.val, some y.val⟩]",
     "if x.key = y.key then [] else [⟨x.key, some x.val, some y.val⟩]"),
    ("bundle: a removal does not move newest", "EntityBundle.lean",
     "| w :: ws => bump (max n w.stamp) ws", "| w :: ws => bump (if w.cell.isSome then max n w.stamp else n) ws"),
    ("bundle: newest restarts below the old bundle's", "EntityBundle.lean",
     "| kept => some (built kept (bump ((old.map Bundle.newest).getD 0) ws))",
     "| kept => some (built kept (bump 0 ws))"),
    ("bundle: a write keeps the aspect it replaces", "EntityBundle.lean",
     "es.filter fun e => a < e.1", "es.filter fun e => a ≤ e.1"),
    ("bundle: a write drops the aspects below it", "EntityBundle.lean",
     "| before, w :: ws => below w.aspect before ++ placed w ++ merge",
     "| before, w :: ws => placed w ++ merge"),
    ("bundle diff: atoms compare by cell only", "EntityBundle.lean",
     "if x.2 = y.2 then [] else", "if x.2.cell = y.2.cell then [] else"),
    ("bundle diff: atoms compare by stamp only", "EntityBundle.lean",
     "if x.2 = y.2 then [] else", "if x.2.stamp = y.2.stamp then [] else"),
    ("field merge: a side resolution overwrites the sibling fields", "FieldMerge.lean",
     "let o := outcomes res b t s",
     "let o : Nat → Outcome := match fields.findSome? res with "
     "| some sd => (fun f => Outcome.merged (pick sd (t f) (s f))) | none => outcomes res b t s"),
    ("field merge: an unchanged target keeps the target", "FieldMerge.lean",
     "else if b = t then .merged s", "else if b = t then .merged t"),
    ("field merge: a Clear write is stored as a removal", "FieldMerge.lean",
     "  | .absent, _ => none\n", "  | .absent, _ => none\n  | .clear, _ => none\n"),
    ("field merge: keep the target's atom whenever the merged cell is the target's", "FieldMerge.lean",
     "decide (m = cellOf t) && (decide (t = src) || unchanged base src)", "decide (m = cellOf t)"),
    ("field merge: target and source compared by stamp", "FieldMerge.lean",
     "(decide (t = src) || unchanged base src)", "(unchanged t src || unchanged base src)"),
    ("field merge: an equal cell counts as the base's version", "FieldMerge.lean",
     "| some b, some s => decide (b.stamp = s.stamp)",
     "| some b, some s => decide (b.stamp = s.stamp) || decide (b.cell = s.cell)"),
    ("field merge: two absent atoms count as the base's version", "FieldMerge.lean",
     "  | _, _ => false\n\n/-- When a merged key keeps",
     "  | none, none => true\n  | _, _ => false\n\n/-- When a merged key keeps"),
    ("merge clock: the target's clock plus one", "FieldMergeClock.lean",
     "let clk := max (max ba.clock bb.clock) (baseClock s base) + 1", "let clk := ba.clock + 1"),
    ("fast-forward: the target keeps its own clock", "FieldMergeClock.lean",
     "(some ⟨bb.head, max ba.clock bb.clock⟩)", "(some ⟨bb.head, ba.clock⟩)"),
    ("restamp (S8): a merge charges its restamped keys", "RestampNonInterference.lean",
     "def exemptAll : Exemption := fun _ _ => true", "def exemptAll : Exemption := fun door _ => door == .adopt"),
    ("restamp (S8): an adoption charges its restamped keys", "RestampNonInterference.lean",
     "def exemptAll : Exemption := fun _ _ => true", "def exemptAll : Exemption := fun door _ => door == .merge"),
    ("restamp: only a changed cell is charged", "RestampNonInterference.lean",
     "  touched m k || !sameCell door σ m k", "  !sameCell door σ m k"),
    ("restamp: a resolution applies to a row nobody disputes", "RestampNonInterference.lean",
     "  | none => mergedAtom keepTarget σ (resolvedLaw (sideOf door m k))",
     "  | none => mergedAtom keepTarget σ (fun b t s => "
     "(sideOf door m k).elim (resolvedLaw none b t s) (pick · t s))"),
    ("restamp: a noted key is not charged", "RestampNonInterference.lean",
     "  sourceTouched m k || (noted m k).isSome", "  sourceTouched m k"),
    ("restamp: a key stays exempt after a note changes its cell", "RestampNonInterference.lean",
     "  touched m k || !sameCell door σ m k", "  sourceTouched m k"),
    ("restamp: a merge's clock is the target's plus one", "RestampNonInterference.lean",
     "  | .merge => max (max ba.clock bb.clock) (baseClock s (mergeBase s ba.head bb.head)) + 1",
     "  | .merge => ba.clock + 1"),
    ("restamp: an adoption lands at its parent's clock", "RestampNonInterference.lean",
     "  | .adopt => ba.clock + 1", "  | .adopt => ba.clock"),
    ("restamp (S8): a merge tells its conflicts before admission", "RestampNonInterference.lean",
     "  | .merge => denied rule keys door σ m who", "  | .merge => []"),
    ("restamp (S8): an adoption tells its conflicts unread", "RestampNonInterference.lean",
     "  | .adopt => keys.filter fun k => charged rule door σ m k && !who.mayRead k", "  | .adopt => []"),
    ("restamp: an untouched key lands with the source's cell", "RestampNonInterference.lean",
     "  | none => mergedAtom keepTarget σ (resolvedLaw (sideOf door m k))",
     "  | none => mergedAtom keepTarget σ (fun _ _ s => s)"),
    ("restamp: an adoption resolves conflicts", "RestampNonInterference.lean",
     "  | .merge => m.res k\n  | .adopt => none", "  | .merge => m.res k\n  | .adopt => m.res k"),
    ("restamp: only relation rows are exempt in adoptions", "RestampNonInterference.lean",
     "  | .merge => isEdge k\n  | .adopt => false", "  | .merge => isEdge k\n  | .adopt => isEdge k"),
    ("criss-cross: settle by the first base's verdict", "CrissCross.lean",
     "if rest.all (fun w => decide (w = v)) then some v else none",
     "some v"),
    ("criss-cross: ask before comparing two records", "CrissCross.lean",
     "  match auto k (cellOf t) (cellOf s), choice with",
     "  match (fun _ => Verdict.conflict) (auto k (cellOf t) (cellOf s)), choice with"),
    ("criss-cross: settle a twice-changed field", "CrissCross.lean",
     "  | .name _ => precedence t s\n  | _ => .conflict",
     "  | .name _ => precedence t s\n  | _ => .target"),
    ("criss-cross: compare retirement clocks", "CrissCross.lean",
     "decide (t = if t.live then s else { s with retired := t.retired })",
     "decide (t = s)"),
    ("criss-cross: ignore a retired name's holder", "CrissCross.lean",
     "else { s with retired := t.retired })",
     "else { s with retired := t.retired, holder := t.holder })"),
    ("criss-cross: keep the target's atom unconditionally", "CrissCross.lean",
     "decide (t = s) || bases.all fun b =>",
     "true || bases.all fun b =>"),
    ("criss-cross: restamp at an old clock", "CrissCross.lean",
     ".merged c => if c = cellOf t ∧ keeps bases t s = true then t else c.map (⟨clock, ·⟩)",
     ".merged c => if c = cellOf t ∧ keeps bases t s = true then t else c.map (⟨clock - 1, ·⟩)"),
    ("criss-cross: every common ancestor is a base", "CrissCross.lean",
     "decide (c = b) || !decide (b ∈ before h c)",
     "true || !decide (b ∈ before h c)"),
    ("criss-cross: forget the source's ancestry", "CrissCross.lean",
     "⟨h.length :: (before h t ++ before h s), clock,",
     "⟨h.length :: before h t, clock,"),
    ("criss-cross: pass over what the source changed", "CrissCross.lean",
     "!decide (b = atomAt h t k) || !decide (b = atomAt h s k)",
     "!decide (b = atomAt h t k)"),
    ("criss-cross: keep the target's outputs", "CrissCross.lean",
     "(before h t ++ before h s), clock, rows, derive (cells rows)⟩",
     "(before h t ++ before h s), clock, rows, (h[t]?.map (·.outputs)).getD fun _ => none⟩"),
    ("criss-cross: settle the halves of an edge apart", "CrissCross.lean",
     "clockAt h s < clock → Paired choices →",
     "clockAt h s < clock → True →"),
    ("feed: install before retiring", "IndexFeed.lean",
     "changes.filter (fun c => c.after.isNone) ++ changes.filter fun c => c.after.isSome",
     "changes.filter (fun c => c.after.isSome) ++ changes.filter fun c => c.after.isNone"),
    ("feed: leave out rows whose scope moved", "IndexFeed.lean",
     "written old new ++ rescoped old new",
     "written old new"),
    ("feed: name the scope before the commit", "IndexFeed.lean",
     "  match new.find? fun r => decide (r.entity = entity) with\n  | some r => r.scope\n  | none =>\n    match old.find?",
     "  match old.find? fun r => decide (r.entity = entity) with\n  | some r => r.scope\n  | none =>\n    match new.find?"),
    ("feed: keep the old key", "IndexFeed.lean",
     "((c.before.map entries).getD []).map (fun entry => .remove (entry.1, c.entity)) ++",
     "([] : Tree κ ν).map (fun entry => .remove (entry.1, c.entity)) ++"),
    ("feed: the first edit of a key wins", "IndexFeed.lean",
     "Tree κ ν := edits.foldl apply t",
     "Tree κ ν := edits.reverse.foldl apply t"),
    ("corpus: keep the old postings", "TextCorpus.lean",
     "(changes.flatMap (indexEdits postingEntries))",
     "(changes.flatMap fun c => indexEdits postingEntries { c with before := none })"),
    ("corpus: keep the document under its old scope", "TextCorpus.lean",
     "(changes.flatMap (indexEdits documentEntry))",
     "(changes.flatMap fun c => indexEdits documentEntry { c with before := none })"),
    ("corpus: locate a moved document where it was", "TextCorpus.lean",
     "if c.before.map Prod.fst = some doc.1 then []",
     "if c.before.isSome then []"),
    ("corpus: count arrivals only", "TextCorpus.lean",
     "(changes.map fun c => holds scope c.after - holds scope c.before).sum",
     "(changes.map fun c => holds scope c.after).sum"),
    ("corpus: keep an empty scope", "TextCorpus.lean",
     "| 0 => some (.remove scope)",
     "| 0 => some (.put scope 0)"),
    ("corpus: the first document of a batch wins", "TextCorpus.lean",
     "editBatch [] (edits.map fun edit",
     "editBatch [] (edits.reverse.map fun edit"),
    ("corpus: post presence for frequency", "TextCorpus.lean",
     "((doc.1, term), doc.2.count term)",
     "((doc.1, term), 1)"),
    ("ranking: summaries answer for a partly visible scope", "TextRanking.lean",
     "| .perRow => visibleRows c a.allows query scope",
     "| .perRow => wholePartition c query scope"),
    ("ranking: count a hidden scope's documents", "TextRanking.lean",
     "| .hidden => ⟨0, 0, fun _ => 0, []⟩",
     "| .hidden => { wholePartition c query scope with candidates := [] }"),
    ("ranking: fold rows the audience may not see", "TextRanking.lean",
     "decide (x.1.1 = scope) && allows x.1.2 scope\n  { documents",
     "decide (x.1.1 = scope)\n  { documents"),
    ("ranking: count a term's postings in every scope", "TextRanking.lean",
     "decide (x.1.1.1 = scope) && decide (x.1.1.2 = term)).length\n    candidates",
     "decide (x.1.1.2 = term)).length\n    candidates"),
    ("ranking: cut before sorting", "TextRanking.lean",
     "(sorted (s.candidates.map",
     "(sorted ((s.candidates.take limit).map"),
    ("ranking: leave ties as found", "TextRanking.lean",
     "(decide (x.2 = y.2) && decide (x.1 ≤ y.1))",
     "decide (x.2 = y.2)"),
    ("vector: read the partly visible scope whole", "IndexVectors.lean",
     "if scope = 2 then .perRow",
     "if scope = 2 then .whole"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, encoding="utf-8")


def kill(project: pathlib.Path, label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    target = project / name
    target.write_text(source.replace(production, mutant), encoding="utf-8")
    try:
        result = build(project)
    finally:
        shutil.copyfile(HERE / name, target)
    errors = sum("error:" in line and ".lean:" in line
                 for line in (result.stdout + result.stderr).splitlines())
    killed = result.returncode != 0 and errors > 0
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    if build(HERE).returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    # Restore the source after each kill so Lake can reuse unaffected modules.
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "relational"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        survivors = [m[0] for m in MUTANTS if not kill(project, *m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
