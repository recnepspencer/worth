#!/usr/bin/env python3
"""Kill the relational Lean models' mutants.

Usage: python3 -B proofs/lean/relational/mutants.py [--references]

Each mutant changes one rule in a temporary copy of the project. A proof
or conformance vector must fail in Lean. Restore the rule before applying
the next change. The checkout is never edited.
"""

from __future__ import annotations

import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
LAKE = pathlib.Path.home() / ".elan" / "bin" / "lake"

# (label, file, production text (exactly once), mutant text)
MUTANTS: list[tuple[str, str, str, str]] = [
    ("withdrawal: skip departures", "ReferenceCohort.lean", "((affected_holders ds).flatMap (incidence rs)).filter (fun r => clean r && changed ds r)", "([] : List Role)"),
    ("withdrawal: only deletions", "ReferenceCohort.lean", "  decide (ds.foldl (applyRow r.target) r.opening ≠ r.opening)", "  (ds.foldl (applyRow r.target) r.opening).life.isNone"),
    ("withdrawal: omit ownership changes", "ReferenceCohort.lean", ".ownership _ child _ => some child", ".ownership _ child _ => none"),
    ("withdrawal: lose reverse", "ReferenceCohort.lean", "follow base.fields base.reverse ids", "base.reverse"),
    ("withdrawal: stopped seal", "ReferenceCohort.lean", "d.stopped || !", "false || !"),
    ("withdrawal: skip judgment at bind", "ReferenceCohort.lean", "!(judged d.changes d.roles).isEmpty", "false"),
    ("cohort: bind a missing slot", "ReferenceCohort.lean", "| _ => none\n\ntheorem admitted_all", "| _ => admitReferences xs ks\n\ntheorem admitted_all"),
    ("cohort: ignore late stop", "ReferenceCohort.lean", "s.authorized && !(s.draft.any Draft.stopped)", "s.authorized"),
    ("cohort: ignore late revocation", "ReferenceCohort.lean", "s.authorized && !(s.draft.any Draft.stopped)", "!(s.draft.any Draft.stopped)"),
    ("fold: stale child", "RelationFold.lean", "old l.2 = next l.2", "old l.2 = old l.2"),
    ("fold: drop a line", "RelationFold.lean", "r.lines.map fun l", "(r.lines.drop 1).map fun l"),
    ("fold: ignore weight", "RelationFold.lean", "edge l.1 (values l.2)", "edge 1 (values l.2)"),
    ("fold: zero clears overflow", "RelationFold.lean", "a.bind fun x => bounded (w*x)", "if w = 0 then some 0 else a.bind fun x => bounded (w*x)"),
    ("reduction: combine right first", "Reduction.lean", "op l.summary r.summary", "op r.summary l.summary"),
    ("reduction: ignore member tie", "Reduction.lean", "a.id < b.id", "False"),
    ("reduction: retain moved key", "Reduction.lean", "| none => .join l r", "| none => t"),
    ("reduction: absorb signed overflow", "Reduction.lean", "  some (x + y)", "  naiveAbsorbingAdd (some x) (some y)"),
    ("components: prescribed support conducts", "Components.lean", "⟨[5,4,3,2],", "⟨[5,4,3,2,1],"),
    ("components: ignore suppression", "Components.lean", "on && ((a ==", "true && ((a =="),
    ("components: forward only", "Components.lean", "|| (a == v && b == u)", "|| false"),
    ("components: stale representative", "Components.lean", "some s => label next s", "some s => label old s"),
    ("components: relabel only endpoints", "Components.lean", "s == x || x ∈ reach next s", "s == x"),
    ("components: add before removing", "Components.lean", "row :: old.links.drop 1", "(row :: old.links).drop 1"),
    ("components: choose greatest", "Components.lean", "(reach g x).min?", "(reach g x).max?"),
    ("groups: miss old address", "GroupSubjects.lean", "else [old, next]", "else [next]"),
    ("groups: restart on swap", "GroupSubjects.lean", "if prior = 0 ∧", "if prior - removed = 0 ∧"),
    ("groups: lose departure", "GroupSubjects.lean", "prior - removed + added", "prior + added"),
    ("groups: leave a row", "GroupSubjects.lean", "then [] else rows", "then rows.take 1 else rows"),
    ("cohort: leave peers separate", "ReferenceCohort.lean", "if back then 0 else x", "x"),
    ("cohort: forbid cycles", "ReferenceCohort.lean","!(back && value)", "!back"),
    ("cohort: permit a value cycle", "ReferenceCohort.lean","!(back && value)", "true"),
    ("cohort: omit owner", "ReferenceCohort.lean","(a.owner, a.table", "(0, a.table"),
    ("cohort: omit version", "ReferenceCohort.lean",", a.version, a.key)", ", 0, a.key)"),
    ("cohort: remint live", "ReferenceCohort.lean", "(old a).getD mint", "mint"),
    ("cohort: first holder wins", "ReferenceCohort.lean", "| [id] => some id", "| id :: _ => some id"),
    ("cohort: publish a prefix", "ReferenceCohort.lean", "requests.all", "requests.any"),
    ("storage: skip option", "ReferenceAdmission.lean", ".optional x => accepts x", ".optional _ => true"),
    ("storage: skip record tail", "ReferenceAdmission.lean", ".record x y => accepts x && accepts y", ".record x _ => accepts x"),
    ("storage: skip imported child", "ReferenceAdmission.lean", "accepts fields && accepts children", "accepts fields"),
    ("storage: admit bytes", "ReferenceAdmission.lean", "!bytes && accepts x", "accepts x"),
    ("storage: trust unknown", "ReferenceAdmission.lean", "_, .unknown => .unknown", "_, .unknown => .empty"),
    ("plan: accept mixed roots", "SettlementPlan.lean", "c.members.all (fun v => c.root v == some c.common)", "true"),
    ("plan: settle a strict cut", "SettlementPlan.lean", "e.earlier || decide", "false || decide"),
    ("plan: registration tiebreak", "SettlementPlan.lean", "xs.mergeSort (fun a b => decide (a ≤ b))", "xs"),
    ("plan: direct waits only", "SettlementPlan.lean", "edge w r ∨ ∃ b, edge b r ∧ before edge n w b", "edge w r ∨ ∃ b, edge b r ∧ (before edge n w b ∧ False)"),
    ("plan: skip index source", "SettlementPlan.lean", "emitter :: sources", "[emitter]"),
    ("keys: wrong length", "ReferenceAdmission.lean", "256*b", "255*b"),
    ("keys: wrong version", "ReferenceAdmission.lean", "v % 256,", "v % 255,"),
    ("keys: ignore header", "ReferenceAdmission.lean",
     "decide (wire.take expected.length = expected)", "decide (wire.length ≥ expected.length)"),
    ("keys: accept truncated frame", "ReferenceAdmission.lean",
     "decide (n ≤ rest.length)", "decide (n ≤ rest.length + 1)"),
    ("keys: accept trailing byte", "ReferenceAdmission.lean",
     ":= rest.isEmpty", ":= rest.isEmpty || rest.length == 1"),
    ("links: keep old reverse", "ReferenceAdmission.lean", ", edit old next r)", ", r)"),
    ("walk_true_sound", "Reach.lean", "if t ∈ seen then some true else finish", "if seen.length > 0 then some true else finish"),
    ("walk_false_complete", "Reach.lean", "if add.isEmpty then some false", "if add.length ≤ 1 then some false"),
    ("prune_keeps_target", "Reach.lean", "decide (x = t ∨ r x < r t)", "decide (r x < r t)"),
    ("rank_prune_sound", "Reach.lean", "if r x < r t then", "if r t < r x then"),
    ("truncated_is_not_false", "Reach.lean", "if truncated then none", "if truncated then some false"),
    ("rank_edit_forces_rebuild", "TopologicalRank.lean", "marker && !rankWrite", "marker && true"),
    ("added_edges_preserve_order", "TopologicalRank.lean", "decide (r e.1 < r e.2)", "decide (r e.1 ≤ r e.2)"),
    ("rank: densify sparse order", "TopologicalRank.lean", "then sorted xs o else", "then List.range xs.length else"),
    ("rank: reuse collisions", "TopologicalRank.lean", "else List.range xs.length", "else sorted xs o"),
    ("rank: accept missing", "TopologicalRank.lean", "xs.all fun v => (o v).isSome", "true"),
    ("rank: accept collision", "TopologicalRank.lean", "decide (u ≠ v → hint o u ≠ hint o v)", "true"),
    ("rank: non-strict precedence", "TopologicalRank.lean", "es → hint o u < hint o v", "es → hint o u ≤ hint o v"),
    ("rank: accept stalled graph", "TopologicalRank.lean", "| none => none", "| none => some (hint o)"),
    ("rank: reverse tie", "TopologicalRank.lean", "∧ a ≤ b", "∧ a ≥ b"),
    ("grid: lose negative order", "SpatialGrid.lean", "rank / 2048", "Int.ofNat rank.natAbs / 2048"),
    ("grid: collapse precision", "SpatialGrid.lean", "rank / 2048", "rank / 4096"),
    ("grid: shrink high bin", "SpatialGrid.lean", "≤ cell (hi i)", "≤ cell (hi i) - 1"),
    ("grid: discard contact", "SpatialGrid.lean", "≤ cell (b i)", "< cell (b i)"),
    ("discovery: omit strict rank guard", "Discovery.lean", "decide (e.1 < e.2)", "true"),
    ("discovery: lose empty retry witness", "Discovery.lean",
     "base + (first + second.getD 0), true", "base + (first + second.getD 0), second.isSome"),
    ("spatial: query all keys", "SpatialPartition.lean", "decide (q.1 = r.1) &&", "true &&"),
    ("spatial: invalidate across keys", "SpatialPartition.lean", "decide (r.1 = q.1) &&", "true &&"),
    ("spatial: omit old partition", "SpatialPartition.lean", "old.any (matchesWatch q)", "false"),
    ("spatial: exclude touching boxes", "SpatialPartition.lean", "b.lo ≤ a.hi", "b.lo < a.hi"),
    ("lanes: post no image in the whole index", "SpatialPartition.lean",
     "[(.owner r.1, r.2), (.whole, r.2)]", "[(.owner r.1, r.2)]"),
    ("lanes: answer the whole index from one owner", "SpatialPartition.lean",
     "  | .whole, _ => true", "  | .whole, id => id == 1"),
    ("cover: keep only the left subtree's keys", "RegionCover.lean",
     "low := min a.low b.low", "low := a.low"),
    ("cover: close an open end", "RegionCover.lean",
     "  | some a, some b => some (max a b)\n  | _, _ => none",
     "  | some a, some b => some (max a b)\n  | some a, none => some a\n  | none, b => b"),
    ("cover: keep only the left subtree's box", "RegionCover.lean",
     "| some a, some b => some (hull a b)", "| some a, some _ => some a"),
    ("cover: forget the last lane", "RegionCover.lean",
     "last := max a.last b.last", "last := a.last"),
    ("cover: exclude a touching box", "RegionCover.lean",
     "decide (∀ i, a.lo i ≤ b.hi i ∧ b.lo i ≤ a.hi i)", "decide (∀ i, a.lo i < b.hi i ∧ b.lo i < a.hi i)"),
    ("cover: enter with the new image alone", "RegionCover.lean",
     "(c.before ++ c.after).any", "c.after.any"),
    ("scope: drop the scope check", "ScopedFootprint.lean",
     "meets a.box b.box && axisMeets a.scope b.scope", "meets a.box b.box"),
    ("scope: unscoped meets only scope zero", "ScopedFootprint.lean",
     "| none => (0, top)", "| none => (0, 0)"),
    ("scope: exclude a shared scope", "ScopedFootprint.lean",
     "decide (p.1 ≤ q.2) && decide (q.1 ≤ p.2)", "decide (p.1 < q.2) && decide (q.1 < p.2)"),
    ("coalesce: drop the second box of a pair", "ScopedFootprint.lean",
     "Merges (pre ++ hull a b :: mid ++ post) ys", "Merges (pre ++ a :: mid ++ post) ys"),
    ("coalesce: hull keeps only the first box's high corner", "ScopedFootprint.lean",
     "fun i => max (a.high i) (b.high i)", "fun i => a.high i"),
    ("boxes: check only box 0", "FootprintDag.lean",
     "xs.any fun a => ys.any fun b => meets a b", "(xs.take 1).any fun a => ys.any fun b => meets a b"),
    ("boxes: compare paired positions only", "FootprintDag.lean",
     "xs.any fun a => ys.any fun b => meets a b", "(xs.zip ys).any fun (a, b) => meets a b"),
    ("boxes: exclude boundary contact", "FootprintDag.lean",
     "a.low i ≤ b.high i", "a.low i < b.high i"),
    ("prefix: ignore a clean predecessor", "Refined.lean", "inPrefix [stockRoot, middle, successor]", "inPrefix [stockRoot, successor]"),
    ("prefix: skip blocked rank", "Refined.lean", "v.rank < w.rank", "v.rank ≤ w.rank"),
    ("prefix: derive before stock settles", "Refined.lean", "let jobs := derive settled", "let jobs := derive s"),
    ("prefix: discard the retiring image", "Refined.lean",
     "probe before after readerOld reader\n\ntheorem dependent_retraction",
     "probe after after readerOld reader\n\ntheorem dependent_retraction"),
    ("stage: permit self layer", "Refined.lean", "source < stage", "source ≤ stage"),
    ("stage: plan before settlement", "Refined.lean",
     "jobs (project f old) (refresh f (project f old) next changed)", "jobs (project f old) (project f old)"),
    ("stage: drop retired writer", "Refined.lean",
     "edge before reader || edge before readerOld || edge after readerOld", "edge after readerOld"),
    ("stage: retain dirty posting", "Refined.lean",
     "if changed i then f (next i)", "if changed i then cache i"),
    ("stage: undo keeps future", "Refined.lean", "| .undo => apply", "| .undo => cache"),
    ("stage: skip WAL", "Refined.lean", "| .wal => apply", "| .wal => cache"),
    ("stage: reuse wrong deployment", "Refined.lean",
     "if ok then cache else project f next", "if ok then cache else cache"),
    ("stage: swallow blocked read", "Refined.lean",
     "edge u v || accept [u] v", "edge u v || true"),
    ("dag: ignore clean intermediates", "FootprintDag.lean",
     "blocks u v xs || (edge u w && blocks w v xs)", "blocks u v xs"),
    ("dag: omit a box collision", "FootprintDag.lean",
     "overlap u v || v.refs.contains u.rank", "v.refs.contains u.rank"),
    ("dag: omit a named reference", "FootprintDag.lean",
     "overlap u v || v.refs.contains u.rank", "overlap u v"),
    ("dag: skip the publication guard", "FootprintDag.lean",
     "!(prior.any fun u => u.writes.any fun k => reader.reads.contains k)", "true"),
    ("dag: install a cyclic schema", "FootprintDag.lean",
     "(peel xs.length xs).isEmpty", "true"),
    ("ranked: default to a barrier", "FootprintDag.lean", "if root then 1 else 0", "if root then 1 else 3"),
    ("ranked: drop the stage override", "FootprintDag.lean", "if projection then 2", "if projection then 1"),
    ("ranked: ignore the global declaration", "FootprintDag.lean", "if barrier then 3", "if barrier then 0"),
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
    ("standing: wake only on a changed use", "PersistentNaming.lean",
     "(m.choices i).isSome || (m.targets (w.pick i)).isSome", "(m.choices i).isSome"),
    ("standing: release judges only changed uses", "PersistentNaming.lean",
     "fun r => r.2.2 != .live", "fun r => r.2.1 && r.2.2 != .live"),
    ("standing: a withheld piece counts as absent", "PersistentNaming.lean",
     "| .hidden _ :: _ => none", "| .hidden _ :: xs => scan xs"),
    ("standing: stop or fault becomes retirement", "PersistentNaming.lean",
     "| .failed e => .stopped e", "| .failed _ => .stored .retired"),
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


def reference_kill(target: pathlib.Path, label: str) -> bool:
    """Count only proof failures inside the law each mutation challenges."""
    theorem = {
        "storage: skip option": "closed",
        "storage: skip record tail": "closed",
        "storage: skip imported child": "closed",
        "storage: admit bytes": "closed",
        "storage: trust unknown": "union_table",
        "keys: wrong version": "layout",
        "links: keep old reverse": "edit_pair",
    }.get(label, "accepted_canonical")
    source = target.read_text(encoding="utf-8")
    result = subprocess.run([str(LAKE.with_name("lean")), target.name], cwd=target.parent,
                            capture_output=True, encoding="utf-8")
    failures = re.findall(r"ReferenceAdmission\.lean:(\d+):\d+: error: (.*)",
                          result.stdout + result.stderr)
    lines = source.splitlines()
    for line, message in failures:
        owner = next((s for s in reversed(lines[:int(line)]) if s.startswith(("theorem ", "def "))), "")
        if (result.returncode and owner.startswith(f"theorem {theorem} ")
                and message.startswith(("unsolved goals", "omega could not prove", "`grind` failed",
                                        "Tactic `decide` proved"))):
            print(f"| {label} | killed by {theorem} | {len(failures)} |")
            return True
    print(f"| {label} | no proof failure in {theorem} | {failures} |")
    return False


def kill(project: pathlib.Path, label: str, name: str, production: str, mutant: str) -> bool:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        print(f"| {label} | stale: production text occurs {source.count(production)} times |")
        return False
    target = project / name
    target.write_text(source.replace(production, mutant), encoding="utf-8")
    try:
        if name == "ReferenceAdmission.lean":
            return reference_kill(target, label)
        if name == "ReferenceCohort.lean":
            result = subprocess.run([str(LAKE.with_name("lean")), name], cwd=project,
                                    capture_output=True, text=True)
            proof = re.findall(r"ReferenceCohort.lean:(\d+):\d+: error: (.*)", result.stdout + result.stderr)
            lines = target.read_text().splitlines()
            owners = [next((s for s in reversed(lines[:int(n)]) if s.startswith(("theorem ", "def "))), "")
                      for n, _ in proof]
            killed = bool(result.returncode and owners and all(s.startswith("theorem ") for s in owners))
            if label in {"withdrawal: lose reverse", "withdrawal: stopped seal",
                         "withdrawal: skip judgment at bind", "cohort: bind a missing slot",
                         "cohort: ignore late stop", "cohort: ignore late revocation"}:
                # A broken tactic alone is insufficient. The concrete history
                # must also compute a different published image.
                killed &= any(owner.startswith("theorem history ") and "Tactic `decide` proved" in error
                              for owner, (_, error) in zip(owners, proof))
            print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {len(owners)} |")
            return killed
        result = build(project)
    finally:
        shutil.copyfile(HERE / name, target)
    errors = sum("error:" in line and ".lean:" in line
                 for line in (result.stdout + result.stderr).splitlines())
    killed = result.returncode != 0 and errors > 0
    if name == "SettlementPlan.lean":
        goal = "waits_iff_reaches" if "direct waits" in label else "plan_vector"
        start = source[:source.index("theorem " + goal)].count("\n") + 1
        end = source[:source.index("def indexWriters")].count("\n") if "direct waits" in label else len(source.splitlines())
        killed &= any(start <= int(n) <= end for n in re.findall(
            r"SettlementPlan[.]lean:(\d+):", result.stdout + result.stderr))
    if name == "Reach.lean" or label in {"rank_edit_forces_rebuild", "added_edges_preserve_order"}:
        # Require a diagnostic in the targeted theorem itself. A broken
        # definition or an incidental downstream vector is insufficient.
        lines = target.read_text().splitlines()
        start = next(i for i, line in enumerate(lines, 1) if line.startswith(f"theorem {label} "))
        end = next((i for i, line in enumerate(lines, 1) if i > start and line.startswith(
            ("theorem ", "private theorem ", "def ", "end "))), len(lines) + 1)
        diagnostics = re.findall(rf"error: {re.escape(name)}:(\d+):", result.stdout + result.stderr)
        killed = killed and any(start <= int(n) < end for n in diagnostics)
    print(f"| {label} | {'killed' if killed else 'SURVIVED'} | {errors} |")
    return killed


def main() -> int:
    references = sys.argv[1:] == ["--references"]
    if sys.argv[1:] and not references:
        raise SystemExit("usage: mutants.py [--references]")
    selected = [m for m in MUTANTS if not references or m[1] in ("ReferenceAdmission.lean", "ReferenceCohort.lean")]
    built = (subprocess.run([str(LAKE.with_name("lean")), "ReferenceAdmission.lean"], cwd=HERE)
             if references else build(HERE))
    if built.returncode != 0:
        print("the unmutated project does not build", file=sys.stderr)
        return 1
    print("| Mutant | Result | Lean errors |\n|---|---|---|")
    # Restore the source after each kill so Lake can reuse unaffected modules.
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "relational"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py"))
        survivors = [m[0] for m in selected if not kill(project, *m)]
    for label in survivors:
        print(f"survived: {label}", file=sys.stderr)
    return 1 if survivors else 0


if __name__ == "__main__":
    sys.exit(main())
