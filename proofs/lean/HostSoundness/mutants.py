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
H = "HistoryInterleaving.lean"
G = "GestureAndWorkIsolation.lean"
R = "RefusalNonInterference.lean"
V = "Governance.lean"
A = "AuditProjection.lean"
Y = "ReplayAuthority.lean"
O = "ClassOwnerProjection.lean"
D = "DynamicReads.lean"
MUTANTS: list[tuple[str, str, str, str]] = [
    ("dynamic: absent rows omitted", D, "| .row _ => true", "| .row i => (_s.row i).isSome"),
    ("dynamic: empty ranges omitted", D, "| .incident _ _ _ => true", "| .incident k i _ => !(_s.edges k i).isEmpty"),
    ("dynamic: ignore relation deletions", D, "old != next", "old.length < next.length"),
    ("dynamic: posture not bound", D, "p == q &&", "true &&"),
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
    ("posture: a delegation stands while its grantor is deactivated", P,
     "        A.active l.subject = true ∧ chainOk A now t n l",
     "        chainOk A now t n l"),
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
    ("memo: ignore removals from a predicate", C,
     "(selected accept old).isSome || (selected accept new).isSome", "(selected accept new).isSome"),
    ("memo: ignore entries into a predicate", C,
     "(selected accept old).isSome || (selected accept new).isSome", "(selected accept old).isSome"),
    ("memo: invalidate even outside the predicate", C,
     "(selected accept old).isSome || (selected accept new).isSome", "true"),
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
    ("history: an undo forks no keeper for the head it rewinds", H,
     "  if l.redoTip.isSome || keeps s l to then\n", "  if true then\n"),
    ("history: a keeper records the undone head as its fork point", H,
     "      lines := rewind s l to ++ [⟨s.nextBranch, l.id, l.head, none, to⟩]",
     "      lines := rewind s l to ++ [⟨s.nextBranch, l.id, l.head, none, l.head⟩]"),
    ("history: a keeper settles from the branch head read again", H,
     "def fromReceipt : Settlement := fun _ _ landing => landing",
     "def fromReceipt : Settlement := fun s f landing => (branchHead s f.line).getD landing"),
    ("history: any recorded child line counts as keeping the head", H,
     "  (recorded s).any (fun m => m.parent == l.id && m.forkedAt == to && m.head == l.head)",
     "  (recorded s).any (fun m => m.parent == l.id)"),
    ("history: a line forked elsewhere counts as keeping the head", H,
     "  (recorded s).any (fun m => m.parent == l.id && m.forkedAt == to && m.head == l.head)",
     "  (recorded s).any (fun m => m.parent == l.id && m.head == l.head)"),
    ("history: a commit keeps the redo tip", H,
     "    lines := setLine s l.id (fun m => { m with head := s.nextCommit, redoTip := none }) }",
     "    lines := setLine s l.id (fun m => { m with head := s.nextCommit }) }"),
    ("history: a second undo replaces the redo tip", H,
     "  setLine s l.id (fun m => { m with head := to, redoTip := some (l.redoTip.getD l.head) })",
     "  setLine s l.id (fun m => { m with head := to, redoTip := some l.head })"),
    ("history: truncation ignores the retention limit", H,
     "  let split := evict spared (count - s.retention) s.lines",
     "  let split := evict spared count s.lines"),
    ("history: truncation ignores the lines it must spare", H,
     "    if l.id == MAIN || spared.contains l.id then", "    if l.id == MAIN then"),
    ("history: truncation may delete main", H,
     "    if l.id == MAIN || spared.contains l.id then", "    if spared.contains l.id then"),
    ("history: a deletion goes ahead without counting the lines again", H,
     "def recounted : Recount := fun s => decide (s.retention < (recorded s).length)",
     "def recounted : Recount := fun _ => true"),
    ("bookmark: a truncated origin takes its bookmarks with it", H,
     "    lines := split.1\n",
     "    lines := split.1\n    bookmarks := s.bookmarks.filter (fun m => split.1.any (·.id == m.origin))\n"),
    ("bookmark: authority comes from the origin even when it is gone", H,
     "def governs : Governs := fun s m => if (lineOf s m.origin).isSome then m.origin else m.pin",
     "def governs : Governs := fun _ m => m.origin"),
    ("bookmark: go-to asks the origin alone", H,
     "  onBookmark gov s who name (fun m => forkLine s m.origin m.commit)",
     "  onBookmark (fun _ m => m.origin) s who name (fun m => forkLine s m.origin m.commit)"),
    ("bookmark (S8): a move skips the authority check", H,
     "  else if who.mayMove b then none\n  else some .denied", "  else none"),
    ("gesture: speculation asks for the gesture open over the branch", G,
     "def isSpeculative : Rule := fun b => b.durability == .memoryOnly || b.gestureOf.isSome",
     "def isSpeculative : Rule := fun b => b.durability == .memoryOnly || b.openGesture.isSome"),
    ("gesture: a memory-only branch passes as settled", G,
     "def isSpeculative : Rule := fun b => b.durability == .memoryOnly || b.gestureOf.isSome",
     "def isSpeculative : Rule := fun b => b.gestureOf.isSome"),
    ("gesture: a gesture branch is forked durable", G,
     "      s.nextBranch (some ⟨.memoryOnly, none, some b, d.head⟩)",
     "      s.nextBranch (some ⟨.powerLossDurable, none, some b, d.head⟩)"),
    ("gesture: a gesture branch forgets its parent", G,
     "      s.nextBranch (some ⟨.memoryOnly, none, some b, d.head⟩)",
     "      s.nextBranch (some ⟨.memoryOnly, none, none, d.head⟩)"),
    ("gesture: a second gesture opens over one branch", G,
     "      if d.openGesture.isSome then .error .gestureActive else .ok (openOver s b d)",
     "      .ok (openOver s b d)"),
    ("gesture: a cancelled gesture stays open on its parent", G,
     "      else if parent = some x then (s.branches x).map ({ · with openGesture := none })\n", ""),
    ("gesture: a reopen keeps the old incarnation's gestures", G,
     "  if d.gestureOf.isSome || (clean && d.durability == .memoryOnly) then none",
     "  if clean && d.durability == .memoryOnly then none"),
    ("gesture: adoption leaves the parent memory-only", G,
     "(some { d with openGesture := none, head := s.nextCommit })) g none",
     "(some { d with openGesture := none, head := s.nextCommit, durability := .memoryOnly })) g none"),
    ("gesture: main can be deleted", G,
     "      if b = MAIN then .error .mainBranch\n      else if", "      if"),
    ("schedules: a recoverable failure ends the tick", G,
     "⟨(d.id, n) :: (tick rest).fired, ⟨d.id, false⟩ :: (tick rest).failures⟩",
     "⟨[(d.id, n)], [⟨d.id, false⟩]⟩"),
    ("schedules: a failure drops the firings before it", G,
     "⟨(d.id, n) :: (tick rest).fired, ⟨d.id, false⟩ :: (tick rest).failures⟩",
     "⟨(d.id, 0) :: (tick rest).fired, ⟨d.id, false⟩ :: (tick rest).failures⟩"),
    ("schedules: a handler's panic is fatal", G,
     "    | .panicked => (0, .failed)", "    | .panicked => (0, .fatal)"),
    ("work: the observer hears of a failure before its retry is fixed", G,
     "      | .anchorFirst => report obs (settle w fault.needsBackoff) fault",
     "      | .anchorFirst => settle (report obs w fault) fault.needsBackoff"),
    ("work: a fatal fault fixes a retry", G,
     "    if fault.isFatal then report obs w fault", "    if fault.isFatal then report obs (settle w true) fault"),
    ("refusal: the edge tells an unsafe refusal", R,
     "  if s.safe then ⟨s.code, s.status, s.tag⟩ else absentRoute", "  ⟨s.code, s.status, s.tag⟩"),
    ("refusal: custody is asked before the rows are read", R,
     "  [enter allowed, readsCommit c k, custody k]", "  [enter allowed, custody k, readsCommit c k]"),
    ("refusal: a commit is shown to a reader of one of its rows", R,
     "x.wrote.all fun r => (shownRow c w r).isSome", "x.wrote.any fun r => (shownRow c w r).isSome"),
    ("refusal: a name is looked up past the caller's view", R,
     "  match shownName c w n with\n  | some _ => none\n", "  match (w.name n).join with\n  | some _ => none\n"),
    ("refusal: a row is named past the caller's view", R,
     "def birth (c : Caller) (r : Nat) : List Check := [shownHolder c r, unnamed r]",
     "def birth (_ : Caller) (r : Nat) : List Check := [unnamed r]"),
    ("refusal: a name a hidden row holds is told as taken", R,
     "some ⟨.nameTaken, 409, false, none⟩ else none\n  | none => none\n\n/-- A retired",
     "some ⟨.nameTaken, 409, true, none⟩ else none\n  | none => none\n\n/-- A retired"),
    ("refusal: minting a name a hidden row retired lands beside it", R,
     "if x.live || !c x.scope then some ⟨.nameTaken", "if x.live then some ⟨.nameTaken"),
    ("refusal: a retired name comes back on another row", R,
     "if x.holder = r then none else some ⟨.naming, 422, true, none⟩",
     "if x.holder = r then none else none"),
    ("refusal: a gate is told without a published tag", R,
     "some ⟨.gateRefused, 409, tag.isSome, tag⟩", "some ⟨.gateRefused, 409, true, tag⟩"),
    ("refusal: a rule over hidden rows is told", R,
     "some ⟨.ruleViolated, 409, false, none⟩", "some ⟨.ruleViolated, 409, true, none⟩"),
    ("refusal: a stage drops its cause's posture", R,
     "{ s with code := .stage }", "{ s with code := .stage, safe := true }"),
    ("refusal: a branch ruling leaves nothing of the branch", R,
     "some fun v => { blank with branch := v.branch }", "some fun _ => blank"),
    ("governance: direct writes answer to the recorded protection alone", V,
     "def closed (w : World) : Bool := w.recorded || !w.policy.rules.isEmpty",
     "def closed (w : World) : Bool := w.recorded"),
    ("governance: a fast-forward past a triggered rule moves the head", V,
     "def landsByCommit (w : World) : Bool := w.change.manual || !(demanded w).isEmpty",
     "def landsByCommit (w : World) : Bool := w.change.manual"),
    ("governance: a merge's lander approves its own merge", V,
     "!(s.merge && p == s.lander) && f.active p", "f.active p"),
    ("governance: an inactive principal's approval counts", V,
     "!(s.merge && p == s.lander) && f.active p && f.reads p",
     "!(s.merge && p == s.lander) && f.reads p"),
    ("governance: an approver need not read what it approves", V,
     "&& f.active p && f.reads p", "&& f.active p"),
    ("governance: an author's approval counts toward a separated clause", V,
     "    if apart then s.authors.map fun authors => !authors.contains p else some true",
     "    if apart then s.authors.map fun _ => true else some true"),
    ("governance: unknown authors are nobody", V,
     "    if apart then s.authors.map fun authors => !authors.contains p else some true",
     "    if apart then some (!(s.authors.getD []).contains p) else some true"),
    ("governance: a clause is met one approval short", V,
     "  if needed ≤ verdicts.count (some true) then some true",
     "  if needed ≤ verdicts.count (some true) + 1 then some true"),
    ("governance: a rule bypassed is not recorded", V,
     "(demanded.filter (·.id != id)) (waived ++ [id])", "(demanded.filter (·.id != id)) waived"),
    ("governance: a rule is bypassed without its ability", V,
     "  | some ability => f.active s.lander && f.holds s.lander ability",
     "  | some _ => f.active s.lander"),
    ("governance: a moved head bypasses a gate it cannot record", V,
     "  match passGates w false w.policy.gates with",
     "  match passGates w true w.policy.gates with"),
    ("governance: a commit bypasses a gate silently", V,
     "        (passGates w onCommit gs).map (g.id :: ·)", "        passGates w onCommit gs"),
    ("governance: approvals are counted as the landing opened", V,
     "  | .error e => .error e\n  | .ok _ => land route w\n",
     "  | .error e => .error e\n  | .ok l => .ok l\n"),
    ("governance: an elevation may approve", V,
     "def lasting : List Nat := [approve, breakGlass, 2, 3, 4]",
     "def lasting : List Nat := [breakGlass, 2, 3, 4]"),
    ("governance: an elevation never ends", V,
     "(⟨who, ·, f.now, some (f.now + ttl)⟩) }\n  else none", "(⟨who, ·, f.now, none⟩) }\n  else none"),
    ("governance: a transition asks for no right", V,
     "    if w.facts.active w.subject.lander && w.facts.holds w.subject.lander migrate then byCommit\n",
     "    if w.facts.active w.subject.lander then byCommit\n"),
    ("governance: a transition skips the gates", V,
     "w.facts.holds w.subject.lander migrate then byCommit\n",
     "w.facts.holds w.subject.lander migrate then .ok ⟨true, true, [], []⟩\n"),
    ("governance: a transition answers to the rules it triggers", V,
     "  if route = .transition then []\n", "  if route = .transition then demanded w\n"),
    ("governance: two rules may share an id", V,
     "  (w.policy.gates.map (·.id) ++ w.policy.rules.map (·.id)).Nodup",
     "  (w.policy.gates.map (·.id) ++ (w.policy.rules.map (·.id)).eraseDups).Nodup"),
    ("governance: a gate may share a rule's id", V,
     "  (w.policy.gates.map (·.id) ++ w.policy.rules.map (·.id)).Nodup",
     "  (w.policy.rules.map (·.id)).Nodup"),
    ("audit: an elevation filed under the resumption's operation is believed", A,
     "    | .resumption effect generation => .ok (.probeResumed effect generation)\n",
     "    | .resumption effect generation => .ok (.probeResumed effect generation)\n"
     "    | .elevation principal => .ok (.elevated principal)\n"),
    ("audit: a resumption filed under the elevation's operation is believed", A,
     "    | .elevation principal => .ok (.elevated principal)\n",
     "    | .elevation principal => .ok (.elevated principal)\n"
     "    | .resumption effect generation => .ok (.probeResumed effect generation)\n"),
    ("audit: an unknown operator audit passes as an ordinary effect", A,
     "  else .error .unknown\n",
     "  else .ok (.outbound i)\n"),
    ("audit: an audit nobody can read is passed over", A,
     "  let effects ← said.intents.mapM read\n",
     "  let effects ← pure (said.intents.filterMap fun i => (read i).toOption)\n"),
    ("audit: a commit's home rows are dropped", A,
     "      rows := writes ++ home,\n", "      rows := writes,\n"),
    ("audit: a move's home rows are dropped", A,
     "      own := none,\n      rows := home,\n", "      own := none,\n      rows := [],\n"),
    ("audit: a move's effects are dropped", A,
     "      rows := home,\n      intents := effects }", "      rows := home,\n      intents := [] }"),
    ("audit: a home write's effects are dropped", A,
     "⟨.home, none, none, none, writes, effects⟩", "⟨.home, none, none, none, writes, []⟩"),
    ("audit: an elevation is nobody's doing", A,
     "  | .unattributed, .elevated principal => .elevated principal\n", ""),
    ("audit: an elevation takes a commit from its own account", A,
     "  | .unattributed, .elevated principal => .elevated principal\n",
     "  | _, .elevated principal => .elevated principal\n"),
    ("audit: a replayed commit's source passes for a merged branch", A,
     "      source := if advance = .merge then source else none,\n", "      source := source,\n"),
    ("audit: a redo is told as an undo", A, "        | .redo => .redo,\n", "        | .redo => .undo,\n"),
    ("replay: the commit is looked up before entry is asked", Y,
     "  if a.enters = false then .error .mayNotEnter\n  else if id ∉ s.history then .error .unknownCommit\n",
     "  if id ∉ s.history then .error .unknownCommit\n  else if a.enters = false then .error .mayNotEnter\n"),
    ("replay: a commit is taken from any branch", Y,
     "  else if id ∉ s.history then .error .unknownCommit\n", ""),
    ("replay: rows are read as the commit opened them", Y,
     "      else if k.judged.all (readsChange a s.opens) = false then .error .mayNotRead\n",
     "      else if k.judged.all (readsChange a k.opened) = false then .error .mayNotRead\n"),
    ("replay: a change is placed only where it lands", Y,
     "c.before.toList ++ c.after.toList", "c.after.toList"),
    ("replay: a sent effect answers before the read", Y,
     "      else if k.judged.all (readsChange a s.opens) = false then .error .mayNotRead\n",
     "      else if kind = .revert ∧ k.sent = true then .error .effectSent\n"
     "      else if k.judged.all (readsChange a s.opens) = false then .error .mayNotRead\n"),
    ("replay: rows nobody judged are carried", Y, "⟨k.judged, k.sent⟩", "⟨k.changes, k.sent⟩"),
    ("replay: a revert takes back a sent effect", Y,
     "  if kind = .revert ∧ k.sent = true then .error .effectSent\n  else if k.changes",
     "  if k.changes"),
    ("replay: a conflict is passed over", Y,
     "  else if k.changes.any (fun c => (settled kind t c).isNone) = true then .error .conflict\n", ""),
    ("replay: a write is admitted only where the row stood", Y,
     "((t c.row).toList ++ (landed kind k t c.row).toList)", "(t c.row).toList"),
    ("replay: a landing asks for no write", Y,
     "          decide (landed kind k t c.row = t c.row) ||\n", "          true ||\n"),
    ("replay: a rewind is judged where each row goes", Y,
     "k.judged.all fun c => writesAll a c.places", "k.judged.all fun c => writesAll a c.before.toList"),
    ("replay: a rewind is judged by its first commit", Y,
     "  | some a, passed => passed.all", "  | some a, passed => (passed.take 1).all"),
    ("replay: an undo takes back a sent effect", Y,
     "  else if d = .undo ∧ passed.any Commit.sent = true then .error .effectSent\n", ""),
    ("replay: the home itself is refused", Y, "  | none, _ => true\n", "  | none, passed => passed.isEmpty\n"),
    ("owner: a hidden row is named by its physical presence", O,
     "  if shown s e then\n    some", "  if (s e).present then\n    some"),
    ("owner: a visible unclassed row reports no class", O,
     "      | .unclassed => .unclassed\n", "      | .unclassed => .undisclosed\n"),
    ("owner: a visible root does not name itself", O,
     "      | .root => .root e\n", "      | .root => .undisclosed\n"),
    ("owner: a child names its owner without asking whether it is shown", O,
     "        | some o => if shown s o then .ownedBy o else .undisclosed\n",
     "        | some o => .ownedBy o\n"),
]


def build(project: pathlib.Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run([str(LAKE), "build"], cwd=project, capture_output=True, encoding="utf-8")


def kill(label: str, name: str, production: str, mutant: str) -> tuple[str, bool, int]:
    source = (HERE / name).read_text(encoding="utf-8")
    if source.count(production) != 1:
        return f"| {label} | stale: production text occurs {source.count(production)} times |", False, 0
    with tempfile.TemporaryDirectory() as scratch:
        project = pathlib.Path(scratch) / "HostSoundness"
        shutil.copytree(HERE, project, ignore=shutil.ignore_patterns(".lake", "mutants.py", "__pycache__"))
        (project / name).write_text(source.replace(production, mutant), encoding="utf-8")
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
