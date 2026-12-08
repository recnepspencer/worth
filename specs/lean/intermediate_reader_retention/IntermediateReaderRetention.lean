/-
A checkpoint collapse keeps resident only the superseded frames that a
registered intermediate-root reader reaches.

Mirrors (worth-store `physical_runtime/`)
  record_serving/publication/director/committed_liveness.rs
      `CommittedChainLiveness::of`, `keeps`, `Walk`        -> `Reach`, `Keeps`
  record_serving/publication/director/intermediate_reader_frames.rs
      `retain_intermediate_reader_frames`                  -> `Held`
  record_serving/publication/director/committed_publication.rs
      `publish_taken_chain` superseded release             -> `Held`, `Superseded`
  durability/publication/current_root_owner/superseded_frames.rs
      `registered_roots_between`, `release_superseded_frames`
  stability/retention/registrations/reach_projection.rs
      `registered_roots_between`                           -> `regs`

`publish_taken_chain` writes every chain frame the written roots (the
published root and every durably pinned intermediate root) reach through
the liveness walk, and calls the rest superseded. Before this change every
superseded frame stayed resident while any registration read any
intermediate root (`oldHeld`). Now the same walk runs again, from the
registered intermediate roots over the superseded frames alone, and only
the frames it reaches stay resident (`Held`); the others are discarded.

The walk (`Reach M r`) starts at a root's references and descends only
through staged blocks of the frame set `M` it was given; a reference to an
artifact outside `M` is reached only when it is a leaf kind (a segment
generation), and nothing is read below it. `Keeps M roots x` is
`CommittedChainLiveness::keeps`: an artifact `M` did not create is kept, a
created one is kept when a root reaches it.

  * `reach_written_or_superseded`: the walk from any root over every chain
    frame reaches each artifact either through a written root or through
    the walk over the superseded frames alone. A written block was written
    with every staged block below it, so the cheaper walk misses nothing.
  * `reader_reads_available`: every artifact a registered reader's root
    reaches is on media before the chain, written by this checkpoint, or
    held resident. Nothing a reader can read is discarded.
  * `later_readers_read_available`: no registration can name an
    intermediate root after the chain was taken, so any later set of
    registrations is a subset and every one of its readers stays covered.
  * `held_subset_old`, `discarded_unread`: the new lane never holds a frame
    the old lane did not, and a discarded frame is read by no registered
    reader.
  * `path_*`: a chain whose every commit rewrites one path of `P` blocks
    (the 2,000-commit `single_row_update` shape): a reader at root `k`
    holds exactly the `P` blocks of commit `k`, however long the chain is,
    while the old lane held every superseded block of every commit.
  * `mutant_*`: discarding every superseded frame, or walking only the
    first registered root, loses a frame a registered reader reads.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:222-227 sha256:d8f0fbe85c22810cde919a87a5689f6a2c5c1d573208f71d038e8207959efd43
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_liveness.rs:36-106 sha256:6632b1bea7439266837923efb6570be143dfc6b50183c832f6fcac31aa4ffadb
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_liveness.rs:113-209 sha256:807cc8c161bb06aec7562db81fc055b707e390271386a84ed7e332d1e8f497bf
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication/root_retention.rs:83-122 sha256:703f57376687b433b9af8c9aa8c71cc74bea61316b8760639595249f3e343fe8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:229-235 sha256:9b1a67538f4626cf0120c81b60b2b63025b69a57bee9b2f88a24467fdf89dc16
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/publication/current_root_owner/superseded_frames.rs:60-93 sha256:d67f98a869b0825be74a311badca180b826315f26ce560e7d6f6f49bdbdc5a3b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/stability/retention/registrations/reach_projection.rs:59-76 sha256:a90711c639e755b29606bc429936d787221cb4985b00b764ac406bbe51fcbb9f

namespace IntermediateReaderRetention

/-- The collapse only queues retirement for a segment that had a file before
writeback or that writeback kept. -/
def queuesInlineRetirement (created written : Bool) : Bool :=
  !created || written

theorem skipped_staged_segment_has_no_retirement_debt :
    queuesInlineRetirement true false = false := by decide

theorem prior_segment_stays_eligible_for_retirement :
    queuesInlineRetirement false false = true := by decide

/-- What decoded staged blocks name, and which kinds the walk records
without reading them. -/
structure Graph (α : Type) where
  /-- Staged block `a` names `x`: a child reference or a segment entry. -/
  names : α → α → Prop
  /-- A segment generation: recorded reached, never descended. -/
  leaf : α → Prop
  /-- Root `r`'s own references: its manifests, tree roots and tail. -/
  refs : α → α → Prop

variable {α : Type} (G : Graph α)

/-- `Walk` over the frame set `M`, from root `r`. -/
inductive Reach (M : α → Prop) (r : α) : α → Prop
  | ref {x : α} : G.refs r x → (M x ∨ G.leaf x) → Reach M r x
  | step {a x : α} : Reach M r a → M a → G.names a x → (M x ∨ G.leaf x) → Reach M r x

/-- `CommittedChainLiveness::keeps` for liveness built from `M` and `roots`. -/
def Keeps (M : α → Prop) (roots : α → Prop) (x : α) : Prop :=
  ¬ M x ∨ ∃ r, roots r ∧ Reach G M r x

/-- What the written roots reach through every chain frame. -/
def Written (created written : α → Prop) (x : α) : Prop :=
  ∃ w, written w ∧ Reach G created w x

/-- A chain frame checkpoint does not write. -/
def Superseded (created written : α → Prop) (x : α) : Prop :=
  created x ∧ ¬ Written G created written x

/-- `retain_intermediate_reader_frames`: the superseded frames kept by
liveness over the superseded frames alone, from the registered roots. -/
def Held (created written regs : α → Prop) (x : α) : Prop :=
  Superseded G created written x ∧ Keeps G (Superseded G created written) regs x

/-- The lane before the change: every superseded frame. -/
def oldHeld (created written : α → Prop) (x : α) : Prop :=
  Superseded G created written x

theorem reach_mono {M N : α → Prop} (h : ∀ x, M x → N x) {r x : α}
    (hr : Reach G M r x) : Reach G N r x := by
  induction hr with
  | ref href hm =>
      exact Reach.ref href (hm.elim (fun m => Or.inl (h _ m)) Or.inr)
  | step _ ha hn hx ih =>
      exact Reach.step ih (h _ ha) hn (hx.elim (fun m => Or.inl (h _ m)) Or.inr)

/-- Written artifacts are closed under the walk's descent. -/
theorem written_closed {created written : α → Prop} {a x : α}
    (ha : Written G created written a) (hc : created a) (hn : G.names a x)
    (hx : created x ∨ G.leaf x) : Written G created written x := by
  obtain ⟨w, hw, hr⟩ := ha
  exact ⟨w, hw, Reach.step hr hc hn hx⟩

/-- The walk over the superseded frames alone misses nothing it needs. -/
theorem reach_written_or_superseded {created written : α → Prop} {r x : α}
    (h : Reach G created r x) :
    Written G created written x ∨ Reach G (Superseded G created written) r x := by
  classical
  induction h with
  | @ref x href hm =>
      by_cases hw : Written G created written x
      · exact Or.inl hw
      · refine Or.inr (Reach.ref href ?_)
        exact hm.elim (fun c => Or.inl ⟨c, hw⟩) Or.inr
  | @step a x _ ha hn hx ih =>
      by_cases hw : Written G created written x
      · exact Or.inl hw
      · refine Or.inr ?_
        rcases ih with ih | ih
        · exact absurd (written_closed G ih ha hn hx) hw
        · have hs : Superseded G created written a := by
            refine ⟨ha, fun haw => hw (written_closed G haw ha hn hx)⟩
          exact Reach.step ih hs hn (hx.elim (fun c => Or.inl ⟨c, hw⟩) Or.inr)

/-- Every artifact a registered reader reads stays readable. -/
theorem reader_reads_available {created written regs : α → Prop} {r x : α}
    (hreg : regs r) (h : Reach G created r x) :
    ¬ created x ∨ Written G created written x ∨ Held G created written regs x := by
  classical
  by_cases hc : created x
  · rcases reach_written_or_superseded G (written := written) h with hw | hs
    · exact Or.inr (Or.inl hw)
    · by_cases hw : Written G created written x
      · exact Or.inr (Or.inl hw)
      · exact Or.inr (Or.inr ⟨⟨hc, hw⟩, Or.inr ⟨r, hreg, hs⟩⟩)
  · exact Or.inl hc

/-- Registrations computed at the collapse cover every later reader. -/
theorem later_readers_read_available {created written regs later : α → Prop}
    (sub : ∀ r, later r → regs r) {r x : α} (hreg : later r)
    (h : Reach G created r x) :
    ¬ created x ∨ Written G created written x ∨ Held G created written regs x :=
  reader_reads_available G (sub r hreg) h

theorem held_subset_old {created written regs : α → Prop} {x : α}
    (h : Held G created written regs x) : oldHeld G created written x :=
  h.1

theorem discarded_unread {created written regs : α → Prop} {x : α}
    (hs : Superseded G created written x) (hn : ¬ Held G created written regs x)
    {r : α} (hreg : regs r) : ¬ Reach G created r x := by
  intro h
  rcases reader_reads_available G (written := written) hreg h with hc | hw | hh
  · exact hc hs.1
  · exact hs.2 hw
  · exact hn hh

/-- Holding every frame (the fallback when a block does not decode or a
registered root is not in the chain) is sound too. -/
theorem fallback_sound {created written regs : α → Prop} {r x : α}
    (hreg : regs r) (h : Reach G created r x) :
    ¬ created x ∨ Written G created written x ∨ oldHeld G created written x := by
  rcases reader_reads_available G (written := written) (regs := regs) hreg h with
    hc | hw | hh
  · exact Or.inl hc
  · exact Or.inr (Or.inl hw)
  · exact Or.inr (Or.inr hh.1)

/-! ## A chain of commits that each rewrite one path of `P` blocks -/

/-- Commit `i` stages blocks `(i, 0) … (i, P - 1)`; block `j` names block
`j + 1`; root `r` references `(r, 0)`. -/
def pathGraph : Graph (Nat × Nat) where
  names a x := x.1 = a.1 ∧ x.2 = a.2 + 1
  leaf _ := False
  refs r x := x = (r.1, 0)

/-- Commits `1 … n` with path length `p`. -/
def pathCreated (n p : Nat) (x : Nat × Nat) : Prop :=
  1 ≤ x.1 ∧ x.1 ≤ n ∧ x.2 < p

/-- Checkpoint writes the published root `n`. -/
def pathWritten (n : Nat) (w : Nat × Nat) : Prop := w = (n, 0)

theorem path_reach_same_commit {M : Nat × Nat → Prop} {r x : Nat × Nat}
    (h : Reach pathGraph M r x) : x.1 = r.1 := by
  induction h with
  | ref href _ => simp [pathGraph] at href; simp [href]
  | step _ _ hn _ ih => exact hn.1.trans ih

theorem path_reach_below {n p : Nat} {r x : Nat × Nat}
    (h : Reach pathGraph (pathCreated n p) r x) : x.2 < p := by
  cases h with
  | ref _ hm => simpa [pathGraph] using hm.elim (fun c => c.2.2) False.elim
  | step _ _ _ hx => exact hx.elim (fun c => c.2.2) False.elim

theorem path_reaches_commit {M : Nat × Nat → Prop} {k : Nat} :
    ∀ j, (∀ i, i ≤ j → M (k, i)) → Reach pathGraph M (k, 0) (k, j)
  | 0, hm => Reach.ref rfl (Or.inl (hm 0 (Nat.le_refl 0)))
  | j + 1, hm =>
      Reach.step (path_reaches_commit j fun i hi => hm i (Nat.le_succ_of_le hi))
        (hm j (Nat.le_succ j)) ⟨rfl, rfl⟩ (Or.inl (hm (j + 1) (Nat.le_refl _)))

theorem path_written_iff {n p : Nat} {x : Nat × Nat} (hc : pathCreated n p x) :
    Written pathGraph (pathCreated n p) (pathWritten n) x ↔ x.1 = n := by
  constructor
  · rintro ⟨w, hw, hr⟩
    have hw' : w = (n, 0) := hw
    subst hw'
    simpa using path_reach_same_commit hr
  · intro h
    refine ⟨(n, 0), rfl, ?_⟩
    have := path_reaches_commit (M := pathCreated n p) (k := n) x.2
      (fun i hi => ⟨h ▸ hc.1, Nat.le_refl n, Nat.lt_of_le_of_lt hi hc.2.2⟩)
    simpa [← h] using this

theorem path_superseded_iff {n p : Nat} {x : Nat × Nat} :
    Superseded pathGraph (pathCreated n p) (pathWritten n) x ↔
      1 ≤ x.1 ∧ x.1 < n ∧ x.2 < p := by
  constructor
  · rintro ⟨hc, hw⟩
    refine ⟨hc.1, Nat.lt_of_le_of_ne hc.2.1 ?_, hc.2.2⟩
    exact fun h => hw ((path_written_iff hc).2 h)
  · rintro ⟨h1, hn, hp⟩
    have hc : pathCreated n p x := ⟨h1, Nat.le_of_lt hn, hp⟩
    exact ⟨hc, fun hw => Nat.ne_of_lt hn ((path_written_iff hc).1 hw)⟩

/-- A reader at root `k` holds exactly the path of commit `k`, whatever `n`. -/
theorem path_held_iff {n p k : Nat} (hk1 : 1 ≤ k) (hkn : k < n) {x : Nat × Nat} :
    Held pathGraph (pathCreated n p) (pathWritten n) (· = (k, 0)) x ↔
      x.1 = k ∧ x.2 < p := by
  constructor
  · rintro ⟨hs, hk⟩
    rcases hk with hk | ⟨r, hr, hreach⟩
    · exact absurd hs hk
    · subst hr
      exact ⟨path_reach_same_commit hreach, (path_superseded_iff.1 hs).2.2⟩
  · rintro ⟨rfl, hp⟩
    have hs : Superseded pathGraph (pathCreated n p) (pathWritten n) x :=
      path_superseded_iff.2 ⟨hk1, hkn, hp⟩
    refine ⟨hs, Or.inr ⟨(x.1, 0), rfl, ?_⟩⟩
    have := path_reaches_commit
      (M := Superseded pathGraph (pathCreated n p) (pathWritten n)) (k := x.1) x.2
      (fun i hi => path_superseded_iff.2 ⟨hk1, hkn, Nat.lt_of_le_of_lt hi hp⟩)
    simpa using this

/-- The old lane held every superseded block of every commit below `n`. -/
theorem path_old_held_iff {n p : Nat} {x : Nat × Nat} :
    oldHeld pathGraph (pathCreated n p) (pathWritten n) x ↔
      1 ≤ x.1 ∧ x.1 < n ∧ x.2 < p :=
  path_superseded_iff

/-- A longer chain behind the reader adds no held block. -/
theorem path_held_independent_of_chain {n m p k : Nat} (hk1 : 1 ≤ k) (hkn : k < n)
    (hkm : k < m) (x : Nat × Nat) :
    Held pathGraph (pathCreated n p) (pathWritten n) (· = (k, 0)) x ↔
      Held pathGraph (pathCreated m p) (pathWritten m) (· = (k, 0)) x := by
  rw [path_held_iff hk1 hkn, path_held_iff hk1 hkm]

/-- The old lane holds a block of the first commit the new one releases. -/
theorem path_old_holds_more {n p k : Nat} (hk1 : 1 < k) (hkn : k < n) (hp : 0 < p) :
    oldHeld pathGraph (pathCreated n p) (pathWritten n) (1, 0) ∧
      ¬ Held pathGraph (pathCreated n p) (pathWritten n) (· = (k, 0)) (1, 0) := by
  refine ⟨path_old_held_iff.2 ⟨Nat.le_refl 1, Nat.lt_trans hk1 hkn, hp⟩, ?_⟩
  intro h
  have := ((path_held_iff (Nat.le_of_lt hk1) hkn).1 h).1
  exact absurd this (Nat.ne_of_lt hk1)

/-! ## Mutants -/

/-- Discarding every superseded frame loses a frame the reader reads. -/
theorem mutant_discard_all {n p k : Nat} (hk1 : 1 ≤ k) (hkn : k < n) (hp : 0 < p) :
    Reach pathGraph (pathCreated n p) (k, 0) (k, 0) ∧
      pathCreated n p (k, 0) ∧
      ¬ Written pathGraph (pathCreated n p) (pathWritten n) (k, 0) := by
  have hc : pathCreated n p (k, 0) := ⟨hk1, Nat.le_of_lt hkn, hp⟩
  refine ⟨Reach.ref rfl (Or.inl hc), hc, fun hw => ?_⟩
  exact Nat.ne_of_lt hkn ((path_written_iff hc).1 hw)

/-- Walking only the first registered root loses the second reader's frame. -/
theorem mutant_first_registered_only {n p k l : Nat} (hk1 : 1 ≤ k) (hkl : k < l)
    (hln : l < n) (hp : 0 < p) :
    Held pathGraph (pathCreated n p) (pathWritten n) (fun r => r = (k, 0) ∨ r = (l, 0))
        (l, 0) ∧
      ¬ Held pathGraph (pathCreated n p) (pathWritten n) (· = (k, 0)) (l, 0) := by
  have hl1 : 1 ≤ l := Nat.le_trans hk1 (Nat.le_of_lt hkl)
  have hs : Superseded pathGraph (pathCreated n p) (pathWritten n) (l, 0) :=
    path_superseded_iff.2 ⟨hl1, hln, hp⟩
  refine ⟨⟨hs, Or.inr ⟨(l, 0), Or.inr rfl, Reach.ref rfl (Or.inl hs)⟩⟩, ?_⟩
  intro h
  have := ((path_held_iff hk1 (Nat.lt_trans hkl hln)).1 h).1
  exact absurd this (Nat.ne_of_gt hkl)

end IntermediateReaderRetention
