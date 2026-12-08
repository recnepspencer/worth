/-
When a sealed-page repack may skip its Store checkpoint, and when a scan read
for its selection may stand in for the scan its preparation and plan read.

Mirrors (worth-store `record_serving/`)
  lifecycle/serving_runtime/repack.rs   `repack_steps`          -> `pass`
  lifecycle/serving_runtime/repack/step.rs
                                        `select_covered`, `repack_selected`
                                                                -> `pass` (one step)
                                        `repack_within_request` -> `passCheckpoints`
  publication/director/sealed_repack_source.rs
                                        `RecoveryHorizon::covers` -> `Covered`
                                        `SealedRepackSource::read_under`
                                                                -> `prepareScan`, `buildScan`
  publication/director/sealed_page_scan/generation_scan.rs
                                        `newest_page_lsn` fold   -> `newest`

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack.rs:147-166 sha256:2042c06b3e8755e102265ba60f43396f42c65407fdcaf551c3bf666fee30691f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack.rs:169-195 sha256:2c516cc479f507b2fe3b9830a834864579edcbaddb4c96d878ce1b6d9d6dbcac
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack/step.rs:108-156 sha256:3eb6ff427742d31a02db0f3ef49bfe2b3c3194ed4d051210f63e728cbcfd043f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack.rs:200-212 sha256:ed73180002366c73ad48b5872bd20b4489527981f30eaca124c1257f3f181232
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_repack_source.rs:37-42 sha256:25bb2cb37c6612917967eb9c04a0f468e033a6d6bba8f5e9f6330d56f1b30be3
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_repack_source.rs:45-54 sha256:2f6f0cbb374d1fd49fcb16c33b48f0b83086b6987828e596d2392791f1a4abb1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_repack_source.rs:113-120 sha256:40c8d5544ef15f210565260d5348a13b6a2ef27534127a344e60f316ab0cf6a4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_scan/generation_scan.rs:116-118 sha256:bc08713057486424c5283fd73d089b7511cb3a3f2393baf9d64f722c4aa0479a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_repack.rs:61-66 sha256:0095cc37cd14a44cc39a4c80e71422bddcc7d2fba4189dc786d0b6886ca1febb
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_repack.rs:109-113 sha256:1eae25c316e9e5a06dd43824ee157c84a97756a2b573c3552e0c4201de50ef05
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_repack.rs:160-183 sha256:cabb98d746d19d572b5341af41d3ec89dcf99ccbac3058f9f41d7f969fd5061a

A repack removes every page of one sealed segment generation from membership,
after which the reclaim pass may delete its file. Recovery replays the WAL
from the recovery basis's cutoff (`covered_end_lsn_exclusive`, exclusive)
onto the basis root, so a WAL member at or after the cutoff that wrote a
frame of the vacated generation would make recovery redo onto a page no root
routes. Master completed a fresh fuzzy checkpoint before every repacked
generation to rule that out.

Every WAL-bound data frame carries the LSN its member stamped into it
(`bind_frames`). A repack may instead skip the checkpoint when the newest page
LSN of the generation's membership-named frames is strictly below the WAL
cutoff of a checkpoint this runtime completed (the retained horizon; the
recovery basis only advances, so any completed one is a lower bound). The
hypotheses are the two Store facts that argument rests on, stated explicitly:

  * `WriteOnce`: a segment generation file is written by exactly one WAL
    member (appends and page rewrites copy into a fresh generation);
  * `NoSplit`: a checkpoint cutoff is a WAL frame boundary, never inside a
    member's LSN range.

  * `covered_scan_has_no_redo_target`: under those, a nonempty covered scan
    leaves no frame of the generation that recovery from that cutoff replays;
    `covered_monotone`: coverage by a retained horizon survives every newer
    recovery basis;
  * `pass_takes_at_most_one_checkpoint`: when every candidate's newest page
    LSN precedes the WAL end at the pass's first checkpoint (candidates are
    named by the root the pass began under), one pass checkpoints at most
    once before its steps, where master checkpointed once per generation
    (`master_checkpoints`); `pass_checkpoints_at_most_two`,
    `covered_pass_checkpoints_once`: with the one checkpoint a vacating pass
    completes after its steps for reclaim coverage, a pass completes at most
    two, and exactly one when its candidates are already covered;
  * `prepare_scan_is_fresh`, `build_scan_is_fresh`: the selection scan is
    reused only under the root basis (generation and tree identity) it was
    read under; otherwise preparation re-scans and the plan refuses, so the
    relocated records are exactly the live records of the current root;
  * `vector_*`: the `sealed_repack_source.rs` unit vectors;
  * mutants: an inclusive horizon, an empty scan, "any completed checkpoint"
    (ignoring page LSNs), dropping `WriteOnce`, and scan reuse keyed by the
    target or by generation alone are each refuted by a concrete world.
-/

namespace SealedRepackBounds

/-! ## WAL members, stamped frames and recovery -/

structure Frame where
  gen : Nat
  idx : Nat
deriving DecidableEq, Repr

/-- One WAL member: its LSN range `[lo, hi)` and each frame it wrote with the
LSN stamped into that frame. -/
structure Member where
  lo : Nat
  hi : Nat
  writes : List (Frame × Nat)
deriving Repr

abbrev Log := List Member

def WellStamped (m : Member) : Prop := ∀ p ∈ m.writes, m.lo ≤ p.2 ∧ p.2 < m.hi

def WritesGen (m : Member) (g : Nat) : Prop := ∃ p ∈ m.writes, p.1.gen = g

/-- Every member that wrote generation `g` is the same member (same range). -/
def WriteOnce (log : Log) (g : Nat) : Prop :=
  ∀ m₁ ∈ log, ∀ m₂ ∈ log, WritesGen m₁ g → WritesGen m₂ g → m₁.lo = m₂.lo

/-- The cutoff never falls inside a member's range. -/
def NoSplit (c : Nat) (log : Log) : Prop := ∀ m ∈ log, m.hi ≤ c ∨ c ≤ m.lo

/-- Recovery from cutoff `c` replays some frame of generation `g`. -/
def RedoTarget (c : Nat) (log : Log) (g : Nat) : Prop :=
  ∃ m ∈ log, ∃ p ∈ m.writes, p.1.gen = g ∧ c ≤ p.2

/-- The page LSN a frame carries: the newest stamp any member wrote into it,
`0` (`PhysicalPageLsn::GENESIS`) when none did. -/
def pageLsn : Log → Frame → Nat
  | [], _ => 0
  | m :: rest, f => max (stampIn m.writes f) (pageLsn rest f)
where
  stampIn : List (Frame × Nat) → Frame → Nat
    | [], _ => 0
    | p :: ps, f => if p.1 = f then max p.2 (stampIn ps f) else stampIn ps f

/-- The newest page LSN over the frames a scan read. -/
def newest (log : Log) : List Frame → Nat
  | [] => 0
  | f :: fs => max (pageLsn log f) (newest log fs)

/-- `RecoveryHorizon::covers`: strictly below the exclusive cutoff. -/
def Covered (newestLsn horizon : Nat) : Prop := newestLsn < horizon

instance (n h : Nat) : Decidable (Covered n h) := inferInstanceAs (Decidable (n < h))

theorem stampIn_ge {ps : List (Frame × Nat)} {f : Frame} {s : Nat} (h : (f, s) ∈ ps) :
    s ≤ pageLsn.stampIn ps f := by
  induction ps with
  | nil => cases h
  | cons q qs ih =>
    simp only [pageLsn.stampIn]
    rcases List.mem_cons.mp h with hq | hq
    · subst hq
      split
      · exact Nat.le_max_left _ _
      · exact absurd rfl ‹_›
    · have := ih hq
      split
      · exact Nat.le_trans this (Nat.le_max_right _ _)
      · exact this

theorem pageLsn_ge {log : Log} {m : Member} {f : Frame} {s : Nat}
    (hm : m ∈ log) (hw : (f, s) ∈ m.writes) : s ≤ pageLsn log f := by
  induction log with
  | nil => cases hm
  | cons x rest ih =>
    simp only [pageLsn]
    rcases List.mem_cons.mp hm with hx | hx
    · subst hx; exact Nat.le_trans (stampIn_ge hw) (Nat.le_max_left _ _)
    · exact Nat.le_trans (ih hx) (Nat.le_max_right _ _)

theorem newest_ge {log : Log} {fs : List Frame} {f : Frame} (h : f ∈ fs) :
    pageLsn log f ≤ newest log fs := by
  induction fs with
  | nil => cases h
  | cons x xs ih =>
    simp only [newest]
    rcases List.mem_cons.mp h with hx | hx
    · subst hx; exact Nat.le_max_left _ _
    · exact Nat.le_trans (ih hx) (Nat.le_max_right _ _)

/-! ## Coverage excludes redo onto the vacated generation -/

/-- A nonempty scan of generation `g`'s membership-named frames (each written
by some member), covered by cutoff `c`, leaves recovery from `c` no frame of
`g` to redo. -/
theorem covered_scan_has_no_redo_target (c g : Nat) (log : Log) (named : List Frame)
    (wf : ∀ m ∈ log, WellStamped m) (wo : WriteOnce log g) (ns : NoSplit c log)
    (hne : named ≠ [])
    (hnamed : ∀ f ∈ named, f.gen = g ∧ ∃ m ∈ log, ∃ s, (f, s) ∈ m.writes)
    (hcov : Covered (newest log named) c) : ¬ RedoTarget c log g := by
  intro ⟨m, hm, p, hp, hpg, hpc⟩
  have ⟨_, hphi⟩ := wf m hm p hp
  have hlo : c ≤ m.lo := by
    rcases ns m hm with h | h
    · omega
    · exact h
  obtain ⟨n, hn⟩ : ∃ n, n ∈ named := by
    cases named with
    | nil => exact absurd rfl hne
    | cons x xs => exact ⟨x, List.mem_cons_self⟩
  obtain ⟨hng, m', hm', s', hs'⟩ := hnamed n hn
  have hsame : m'.lo = m.lo :=
    wo m' hm' m hm ⟨(n, s'), hs', hng⟩ ⟨p, hp, hpg⟩
  have hs'lo := (wf m' hm' (n, s') hs').1
  have h1 := pageLsn_ge hm' hs'
  have h2 := newest_ge (log := log) hn
  unfold Covered at hcov
  simp only at hs'lo
  omega

/-- A horizon retained from an older completed checkpoint stays a valid
witness under every newer recovery basis. -/
theorem covered_monotone {n h c : Nat} (hcov : Covered n h) (hle : h ≤ c) : Covered n c := by
  unfold Covered at *; omega

/-- An unknown horizon (`0`) covers nothing, so a fresh runtime checkpoints. -/
theorem unknown_horizon_covers_nothing (n : Nat) : ¬ Covered n 0 := by
  unfold Covered; omega

/-! ## Checkpoints per pass (`repack_checked`) -/

/-- One pass over the candidates' newest page LSNs: a covered candidate skips
the checkpoint; otherwise one checkpoint completes and the horizon becomes its
cutoff, at least `cut`, the WAL end when it was admitted. Returns the
checkpoints taken and the final horizon. -/
def pass (cut : Nat) : Nat → List Nat → Nat × Nat
  | h, [] => (0, h)
  | h, l :: ls =>
    if l < h then pass cut h ls
    else let r := pass cut (max h cut) ls; (r.1 + 1, r.2)

/-- Master: one checkpoint before every repacked generation. -/
def master_checkpoints (ls : List Nat) : Nat := ls.length

theorem pass_covered_takes_none (cut h : Nat) (ls : List Nat) (hall : ∀ l ∈ ls, l < h) :
    (pass cut h ls).1 = 0 := by
  induction ls with
  | nil => rfl
  | cons x xs ih =>
    simp only [pass, hall x List.mem_cons_self, ite_true]
    exact ih (fun l hl => hall l (List.mem_cons_of_mem _ hl))

theorem pass_takes_at_most_one_checkpoint (cut h : Nat) (ls : List Nat)
    (hall : ∀ l ∈ ls, l < cut) : (pass cut h ls).1 ≤ 1 := by
  induction ls generalizing h with
  | nil => simp [pass]
  | cons x xs ih =>
    simp only [pass]
    split
    · exact ih h (fun l hl => hall l (List.mem_cons_of_mem _ hl))
    · have hz : (pass cut (max h cut) xs).1 = 0 :=
        pass_covered_takes_none cut (max h cut) xs (fun l hl =>
          Nat.lt_of_lt_of_le (hall l (List.mem_cons_of_mem _ hl)) (Nat.le_max_right _ _))
      simp [hz]

/-- `repack_checked`: a pass that vacated anything completes one more
checkpoint after its steps, whose captured root is past every vacated
generation's source root, so reclaim may retire them. Its cutoff is also the
next pass's horizon. -/
def passCheckpoints (cut h : Nat) (ls : List Nat) : Nat :=
  (pass cut h ls).1 + (if ls = [] then 0 else 1)

theorem pass_checkpoints_at_most_two (cut h : Nat) (ls : List Nat)
    (hall : ∀ l ∈ ls, l < cut) : passCheckpoints cut h ls ≤ 2 := by
  unfold passCheckpoints
  have := pass_takes_at_most_one_checkpoint cut h ls hall
  split <;> omega

theorem covered_pass_checkpoints_once (cut h : Nat) (ls : List Nat)
    (hall : ∀ l ∈ ls, l < h) (hne : ls ≠ []) : passCheckpoints cut h ls = 1 := by
  unfold passCheckpoints
  rw [pass_covered_takes_none cut h ls hall]
  simp [hne]

theorem idle_pass_checkpoints_never (cut h : Nat) : passCheckpoints cut h [] = 0 := by
  simp [passCheckpoints, pass]

/-- The pass never skips a checkpoint for an uncovered candidate: every
skipped candidate was covered by the horizon at its turn. -/
def skipsOnlyCovered (cut : Nat) : Nat → List Nat → Prop
  | _, [] => True
  | h, l :: ls =>
    (if l < h then Covered l h ∧ skipsOnlyCovered cut h ls
     else skipsOnlyCovered cut (max h cut) ls)

theorem pass_skips_only_covered (cut h : Nat) (ls : List Nat) : skipsOnlyCovered cut h ls := by
  induction ls generalizing h with
  | nil => trivial
  | cons x xs ih =>
    simp only [skipsOnlyCovered]
    split
    · exact ⟨by unfold Covered; assumption, ih h⟩
    · exact ih _

/-! ## Scan reuse across selection, preparation and planning -/

/-- The root basis a scan is read under (`root.generation()`, `tree_identity()`). -/
structure Basis where
  gen : Nat
  tree : Nat
deriving DecidableEq, Repr

/-- A root and the live records each target generation holds under it: the
scan is a deterministic function of root and target. -/
structure Root where
  basis : Basis
  live : Nat → List Nat

def scan (r : Root) (t : Nat) : List Nat := r.live t

/-- A selection candidate: the scan of `target`, read under `read`. -/
structure Candidate where
  target : Nat
  read : Basis
  live : List Nat

/-- Selection built the candidate under root `sel`. -/
def Faithful (c : Candidate) (sel : Root) : Prop := c.read = sel.basis ∧ c.live = scan sel c.target

/-- Preparation: reuse when read under the current root's basis, else re-scan. -/
def prepareScan (c : Candidate) (cur : Root) : List Nat :=
  if c.read = cur.basis then c.live else scan cur c.target

/-- Planning: the carried scan only under the basis it was read under. -/
def buildScan (c : Candidate) (cur : Root) : Option (List Nat) :=
  if c.read = cur.basis then some c.live else none

theorem prepare_scan_is_fresh (c : Candidate) (sel cur : Root) (hf : Faithful c sel)
    (hid : sel.basis = cur.basis → sel = cur) : prepareScan c cur = scan cur c.target := by
  unfold prepareScan
  split
  · rename_i h
    have : sel = cur := hid (hf.1 ▸ h)
    subst this; exact hf.2
  · rfl

theorem build_scan_is_fresh (c : Candidate) (sel cur : Root) (hf : Faithful c sel)
    (hid : sel.basis = cur.basis → sel = cur) (l : List Nat) (hb : buildScan c cur = some l) :
    l = scan cur c.target := by
  unfold buildScan at hb
  split at hb
  · rename_i h
    have : sel = cur := hid (hf.1 ▸ h)
    subst this; cases hb; exact hf.2
  · cases hb

/-- The relocated records neither drop nor duplicate a live record. -/
theorem build_scan_preserves_live_set (c : Candidate) (sel cur : Root) (hf : Faithful c sel)
    (hid : sel.basis = cur.basis → sel = cur) (l : List Nat) (hb : buildScan c cur = some l)
    (r : Nat) : r ∈ l ↔ r ∈ scan cur c.target := by
  rw [build_scan_is_fresh c sel cur hf hid l hb]

/-! ## Vectors (`sealed_repack_source.rs` unit tests) -/

theorem vector_below_horizon_is_covered : Covered 4 5 := by decide
theorem vector_at_horizon_is_not_covered : ¬ Covered 5 5 := by decide
theorem vector_genesis_page_under_unknown_horizon_is_not_covered : ¬ Covered 0 0 := by decide
theorem vector_fresh_runtime_pass_checkpoints_once : pass 10 0 [3, 7, 2] = (1, 10) := by decide
theorem vector_covered_pass_checkpoints_never : pass 10 8 [3, 7, 2] = (0, 8) := by decide
theorem vector_fresh_runtime_pass_checkpoints_before_and_after :
    passCheckpoints 10 0 [3, 7, 2] = 2 := by decide
theorem vector_covered_pass_checkpoints_after_only :
    passCheckpoints 10 8 [3, 7, 2] = 1 := by decide
theorem vector_master_checkpoints_every_generation : master_checkpoints [3, 7, 2] = 3 := by decide

/-! ## Mutants -/

/-- The world every coverage mutant runs in: generation 1, written by one
member at LSN 5, whose frame recovery from cutoff 5 replays. -/
def hazardLog : Log := [⟨5, 6, [(⟨1, 0⟩, 5)]⟩]

theorem hazard_world_replays_the_generation : RedoTarget 5 hazardLog 1 :=
  ⟨⟨5, 6, [(⟨1, 0⟩, 5)]⟩, List.mem_cons_self, (⟨1, 0⟩, 5), List.mem_cons_self, rfl,
    Nat.le_refl 5⟩

/-- `newest ≤ cutoff` admits a scan of a frame recovery still replays. -/
theorem mutant_inclusive_horizon_is_caught :
    newest hazardLog [⟨1, 0⟩] ≤ 5 ∧ RedoTarget 5 hazardLog 1 :=
  ⟨by decide, hazard_world_replays_the_generation⟩

/-- An empty scan is "covered" by every positive cutoff, so the scan must name
a page (Rust returns no scan for a generation membership no longer names). -/
theorem mutant_empty_scan_is_caught :
    Covered (newest hazardLog []) 5 ∧ RedoTarget 5 hazardLog 1 :=
  ⟨by decide, hazard_world_replays_the_generation⟩

/-- Skipping whenever some checkpoint completed, ignoring page LSNs: the
generation was born (LSN 5) after the completed checkpoint (cutoff 5). -/
theorem mutant_any_completed_checkpoint_is_caught :
    ¬ Covered (newest hazardLog [⟨1, 0⟩]) 5 ∧ RedoTarget 5 hazardLog 1 :=
  ⟨by decide, hazard_world_replays_the_generation⟩

/-- Without `WriteOnce`, a later member writing a frame membership no longer
names (frame 1) is replayed although every named frame is covered. -/
def rewrittenLog : Log := [⟨2, 3, [(⟨1, 0⟩, 2)]⟩, ⟨7, 8, [(⟨1, 1⟩, 7)]⟩]

theorem mutant_write_once_dropped_is_caught :
    Covered (newest rewrittenLog [⟨1, 0⟩]) 5 ∧ RedoTarget 5 rewrittenLog 1 ∧
      ¬ WriteOnce rewrittenLog 1 := by
  refine ⟨by decide, ?_, ?_⟩
  · exact ⟨⟨7, 8, [(⟨1, 1⟩, 7)]⟩, by simp [rewrittenLog], (⟨1, 1⟩, 7), List.mem_cons_self,
      rfl, by decide⟩
  · intro wo
    have := wo ⟨2, 3, [(⟨1, 0⟩, 2)]⟩ (by simp [rewrittenLog]) ⟨7, 8, [(⟨1, 1⟩, 7)]⟩
      (by simp [rewrittenLog]) ⟨(⟨1, 0⟩, 2), List.mem_cons_self, rfl⟩
      ⟨(⟨1, 1⟩, 7), List.mem_cons_self, rfl⟩
    simp at this

/-- Two roots over one target: record 9 was released between them. -/
def before : Root := ⟨⟨4, 1⟩, fun _ => [7, 9]⟩
def after : Root := ⟨⟨5, 1⟩, fun _ => [7]⟩
def otherTree : Root := ⟨⟨4, 2⟩, fun _ => [7]⟩
def selected : Candidate := ⟨0, ⟨4, 1⟩, [7, 9]⟩

/-- Reuse keyed by the target alone relocates the released record. -/
theorem mutant_target_keyed_reuse_is_caught :
    Faithful selected before ∧ selected.live ≠ scan after selected.target ∧
      prepareScan selected after = scan after selected.target := by
  refine ⟨⟨rfl, rfl⟩, by decide, ?_⟩
  simp [prepareScan, selected, after, scan]

/-- Reuse keyed by generation alone answers another tree's root from this one. -/
theorem mutant_generation_keyed_reuse_is_caught :
    selected.read.gen = otherTree.basis.gen ∧ selected.live ≠ scan otherTree selected.target ∧
      buildScan selected otherTree = none := by
  refine ⟨rfl, by decide, ?_⟩
  simp [buildScan, selected, otherTree]

end SealedRepackBounds
