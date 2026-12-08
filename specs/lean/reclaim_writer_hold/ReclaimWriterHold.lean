-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:45-79 sha256:818b4ae1509ae756cc5a1890983eb630da6c2d42630cfb71ff4b1c0de6b65f1d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:98-201 sha256:627cbf051ab01278bfbb5e513f32943f2e4155f185bd00ce18693f09b3b2bed8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack/step.rs:57-73 sha256:076fe2aeff99cda92070105c8e7d4326e4eebeee07bf7edad91640010beaecce
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack/step.rs:79-104 sha256:6eafac4274fed30cdd5fb9b55d2464cb4c4b4243a83523c3cc4759850fe84b0b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack/step.rs:108-156 sha256:3eb6ff427742d31a02db0f3ef49bfe2b3c3194ed4d051210f63e728cbcfd043f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack.rs:200-212 sha256:ed73180002366c73ad48b5872bd20b4489527981f30eaca124c1257f3f181232
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_repack.rs:46-66 sha256:b12acb0098248ecb878d4208f10d644f0b87ab163e535d47a00c6058b5bdab97
/-
A reclamation slice holds the Home journal writer only for its root step.

Mirrors
  workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs
    `after_checkpoint` loop, `prepare_slice`, `run_held` -> `prodSlice`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/
    lifecycle/serving_runtime/repack/step.rs
      `select_covered`, `repack_selected`             -> `prodSlice` (`Work.select`,
                                                         `Work.checkpoint`, `prepare`)
    lifecycle/serving_runtime/repack.rs
      `cover_by_recovery_horizon`                     -> `cover`
    publication/director/sealed_page_repack.rs
      `prepare_sealed_page_repack` re-reads under a
      moved root and refuses an uncovered generation  -> `prepare`

Master ran a whole repack slice under the writer: the membership scan that
selects a sparse sealed generation, the fuzzy Store checkpoint that covers it
when the retained recovery horizon does not, then preparation and the
WAL-first repack. Only the last two are a root step; a checkpoint orders
WAL-first installs behind its own install fence (`UnfencedCheckpointPredrain`)
and a scan changes nothing.

Now the slice runs everything that changes no root first, without the
writer, and holds the writer only for the root step:

  * `held_repack_runs_no_select_or_checkpoint`: the held part of a repack
    slice is at most preparation and execution;
  * `split_runs_master_work`: unheld then held is exactly master's work, in
    master's order, so the slice spends what it spent before;
  * `ended_selection_takes_no_hold`: a selection that names no generation
    answers the slice without a writer hold;
  * `held_repack_executes_only_covered`: the held repack executes only a
    generation whose current scan the horizon covers (fail closed), and
    `selected_covered_executes_under_moved_root`: a generation the unheld
    phase covered stays covered under any root commits leave and any later
    horizon (pages only leave a sealed generation's membership, and the
    horizon only advances), so moving selection out of the hold refuses
    nothing master executed;
  * `held_repack_relocates_current_live_set`: under a moved root preparation
    relocates exactly the live records of the root it executes under;
  * mutants: a held scan (master) breaks the hold bound; reusing the
    selection's stale scan under a moved root relocates a dead record.

Evacuation and reclaim slices run whole under the writer
(`ReclaimSliceBounds`). A reclaim slice can also publish released named
chunks before physical retirement.
-/

namespace ReclaimWriterHold

/-! ## Store work and where a slice runs it -/

inductive Work
  | select
  | checkpoint
  | prepare
  | execute
  | publish (deltas : Nat)
  | reclaimPass
  deriving DecidableEq, Repr

/-- What one slice ran without the writer, and what its hold ran (`none`: no
hold at all). -/
structure SliceRun where
  unheld : List Work
  held : Option (List Work)
  deriving DecidableEq, Repr

/-- What selection found: no candidate (`Idle`, `ScanExhausted`, a refusal),
or a candidate generation whose named pages carry LSNs up to `newest`. -/
inductive Selection
  | ended
  | candidate (newest : Nat)
  deriving DecidableEq, Repr

/-- `RecoveryHorizon::covers`: every page LSN strictly precedes the horizon. -/
def Covered (newest horizon : Nat) : Prop := newest < horizon

instance (n h : Nat) : Decidable (Covered n h) := inferInstanceAs (Decidable (n < h))

/-- `cover_by_recovery_horizon`: covered already, or after one checkpoint whose
WAL end is `cut`. Returns the work it ran and whether the candidate is covered. -/
def cover (newest horizon cut : Nat) : List Work × Bool :=
  if Covered newest horizon then ([], true)
  else ([.checkpoint], decide (Covered newest (max horizon cut)))

/-- Master: the whole repack slice under the writer. -/
def masterSlice (sel : Selection) (horizon cut : Nat) : SliceRun :=
  match sel with
  | .ended => ⟨[], some [.select]⟩
  | .candidate newest =>
    let (work, covered) := cover newest horizon cut
    ⟨[], some (.select :: work ++ if covered then [.prepare, .execute] else [])⟩

/-- Production: selection and coverage unheld (`prepare_slice`), the repack
held (`run_held`); no hold when selection ends or coverage fails. -/
def prodSlice (sel : Selection) (horizon cut : Nat) : SliceRun :=
  match sel with
  | .ended => ⟨[.select], none⟩
  | .candidate newest =>
    let (work, covered) := cover newest horizon cut
    ⟨.select :: work, if covered then some [.prepare, .execute] else none⟩

def heldWork (r : SliceRun) : List Work := r.held.getD []

theorem held_repack_runs_no_select_or_checkpoint (sel : Selection) (horizon cut : Nat) :
    ∀ w ∈ heldWork (prodSlice sel horizon cut), w = .prepare ∨ w = .execute := by
  cases sel with
  | ended => simp [prodSlice, heldWork]
  | candidate newest =>
    simp only [prodSlice, cover]
    split <;> (try split) <;> simp [heldWork]

theorem split_runs_master_work (sel : Selection) (horizon cut : Nat) :
    (prodSlice sel horizon cut).unheld ++ heldWork (prodSlice sel horizon cut) =
      heldWork (masterSlice sel horizon cut) := by
  cases sel with
  | ended => simp [prodSlice, masterSlice, heldWork]
  | candidate newest =>
    simp only [prodSlice, masterSlice, cover]
    split <;> (try split) <;> simp [heldWork]

theorem ended_selection_takes_no_hold (horizon cut : Nat) :
    (prodSlice .ended horizon cut).held = none := rfl

/-- A refused coverage (the checkpoint did not complete or did not cover)
takes no hold either; master held the writer through the checkpoint. -/
theorem uncovered_selection_takes_no_hold (newest horizon cut : Nat)
    (h : ¬ Covered newest (max horizon cut)) :
    (prodSlice (.candidate newest) horizon cut).held = none := by
  have hh : ¬ Covered newest horizon := by
    intro hc; exact h (Nat.lt_of_lt_of_le hc (Nat.le_max_left _ _))
  simp [prodSlice, cover, hh, h]

/-- Master's hold contains the selection scan; production's never does. -/
theorem mutant_master_scans_under_hold (sel : Selection) (horizon cut : Nat) :
    Work.select ∈ heldWork (masterSlice sel horizon cut) ∧
      Work.select ∉ heldWork (prodSlice sel horizon cut) := by
  refine ⟨?_, ?_⟩
  · cases sel with
    | ended => simp [masterSlice, heldWork]
    | candidate newest => simp only [masterSlice, cover]; split <;> (try split) <;> simp [heldWork]
  · intro hm
    rcases held_repack_runs_no_select_or_checkpoint sel horizon cut _ hm with h | h <;> cases h

/-- An uncovered candidate under a busy horizon: master held the writer for
the checkpoint, production holds nothing for it. -/
theorem mutant_master_checkpoints_under_hold :
    Work.checkpoint ∈ heldWork (masterSlice (.candidate 7) 3 9) ∧
      Work.checkpoint ∉ heldWork (prodSlice (.candidate 7) 3 9) := by decide

/-! ## The held repack under a moved root -/

/-- A root as the held step sees it: per target generation, the pages its
membership still names (with their LSNs) and the live records on them. -/
structure Root where
  basis : Nat
  pages : Nat → List Nat
  live : Nat → List Nat

def newestOf : List Nat → Nat
  | [] => 0
  | l :: ls => max l (newestOf ls)

/-- A selected candidate: target, the root basis its scan was read under, and
that scan's pages and live records. -/
structure Candidate where
  target : Nat
  read : Nat
  pages : List Nat
  live : List Nat

def Faithful (c : Candidate) (sel : Root) : Prop :=
  c.read = sel.basis ∧ c.pages = sel.pages c.target ∧ c.live = sel.live c.target

/-- A sealed generation is written once: a later root names a subset of the
pages an earlier root named, and nothing rewrites them. -/
def Sealed (sel cur : Root) (t : Nat) : Prop := ∀ p ∈ cur.pages t, p ∈ sel.pages t

/-- `prepare_sealed_page_repack`: the carried scan under its own basis, else a
re-read of the current root; executes only a covered scan. -/
def prepare (c : Candidate) (cur : Root) (horizon : Nat) : Option (List Nat) :=
  if c.read = cur.basis then
    if Covered (newestOf c.pages) horizon then some c.live else none
  else if Covered (newestOf (cur.pages c.target)) horizon then some (cur.live c.target)
  else none

theorem newestOf_ge {l : Nat} {ls : List Nat} (h : l ∈ ls) : l ≤ newestOf ls := by
  induction ls with
  | nil => cases h
  | cons x xs ih =>
    simp only [List.mem_cons] at h
    simp only [newestOf]
    rcases h with h | h
    · subst h; exact Nat.le_max_left _ _
    · exact Nat.le_trans (ih h) (Nat.le_max_right _ _)

theorem newestOf_mono {as bs : List Nat} (h : ∀ p ∈ as, p ∈ bs) : newestOf as ≤ newestOf bs := by
  induction as with
  | nil => exact Nat.zero_le _
  | cons x xs ih =>
    simp only [newestOf]
    exact Nat.max_le.mpr ⟨newestOf_ge (h x (List.mem_cons_self ..)),
      ih (fun p hp => h p (List.mem_cons_of_mem _ hp))⟩

/-- Fail closed: whatever it executes, the scan it executes is covered. -/
theorem held_repack_executes_only_covered (c : Candidate) (cur : Root) (horizon : Nat)
    (live : List Nat) (h : prepare c cur horizon = some live) :
    ∃ pages, Covered (newestOf pages) horizon ∧
      (pages = c.pages ∨ pages = cur.pages c.target) := by
  unfold prepare at h
  by_cases hb : c.read = cur.basis
  · by_cases hc : Covered (newestOf c.pages) horizon
    · exact ⟨c.pages, hc, .inl rfl⟩
    · simp [hb, hc] at h
  · by_cases hc : Covered (newestOf (cur.pages c.target)) horizon
    · exact ⟨cur.pages c.target, hc, .inr rfl⟩
    · simp [hb, hc] at h

/-- Moving selection out of the hold refuses nothing: a candidate covered at
selection executes under any root commits leave and any later horizon. -/
theorem selected_covered_executes_under_moved_root (c : Candidate) (sel cur : Root)
    (h₀ h₁ : Nat) (hf : Faithful c sel) (hs : Sealed sel cur c.target)
    (hcov : Covered (newestOf c.pages) h₀) (hle : h₀ ≤ h₁) :
    (prepare c cur h₁).isSome := by
  have hcov' : Covered (newestOf c.pages) h₁ := Nat.lt_of_lt_of_le hcov hle
  have hmono : newestOf (cur.pages c.target) ≤ newestOf c.pages := by
    rw [hf.2.1]; exact newestOf_mono hs
  have hcur : Covered (newestOf (cur.pages c.target)) h₁ := Nat.lt_of_le_of_lt hmono hcov'
  unfold prepare
  by_cases hb : c.read = cur.basis <;> simp [hb, hcov', hcur]

/-- Under a moved root the held step relocates the current live records. -/
theorem held_repack_relocates_current_live_set (c : Candidate) (sel cur : Root) (horizon : Nat)
    (hf : Faithful c sel) (hid : sel.basis = cur.basis → sel = cur) (live : List Nat)
    (h : prepare c cur horizon = some live) : live = cur.live c.target := by
  unfold prepare at h
  by_cases hb : c.read = cur.basis
  · have : sel = cur := hid (hf.1 ▸ hb)
    subst this
    by_cases hc : Covered (newestOf c.pages) horizon
    · simp [hb, hc] at h; rw [← h]; exact hf.2.2
    · simp [hb, hc] at h
  · by_cases hc : Covered (newestOf (cur.pages c.target)) horizon
    · simp [hb, hc] at h; exact h.symm
    · simp [hb, hc] at h

/-- A held step that reused the selection's scan under any root would relocate
a record a commit since deleted. -/
def prepareStale (c : Candidate) (horizon : Nat) : Option (List Nat) :=
  if Covered (newestOf c.pages) horizon then some c.live else none

def selRoot : Root := ⟨4, fun _ => [2, 3], fun _ => [7, 9]⟩
def curRoot : Root := ⟨5, fun _ => [2, 3], fun _ => [7]⟩
def selected : Candidate := ⟨0, 4, [2, 3], [7, 9]⟩

theorem mutant_stale_scan_relocates_a_dead_record :
    prepareStale selected 5 = some [7, 9] ∧ prepare selected curRoot 5 = some [7] ∧
      curRoot.live selected.target = [7] := by decide

/-! ## Vectors -/

theorem vector_covered_selection_holds_only_the_repack :
    prodSlice (.candidate 4) 5 9 = ⟨[.select], some [.prepare, .execute]⟩ := by decide

theorem vector_uncovered_selection_checkpoints_unheld :
    prodSlice (.candidate 7) 3 9 = ⟨[.select, .checkpoint], some [.prepare, .execute]⟩ := by
  decide

theorem vector_idle_selection_holds_nothing :
    prodSlice .ended 3 9 = ⟨[.select], none⟩ := by decide

end ReclaimWriterHold
