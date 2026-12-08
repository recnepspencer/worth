/-
Sliced checkpoint reclamation: one checkpoint's reclamation budget spent in
slices that each fit one short Home journal writer hold.

Mirrors
  workspaces/worth-store/crates/worth-store-application/src/checkpoint/
    reclaim/schedule.rs  the constants                       -> `Budget`, `prod`
                         `ReclaimSchedule::{next_slice, round, record, after_round}`
                                                             -> `nextSlice`, `recordWith`, `afterRound`
                         `ReclaimPassProgress::{slice, after_spent}`
                                                             -> `nextSlice`, `afterSpentReclaim`
                         `after_repack`, `after_evacuation`  -> `afterRepack`, `afterEvacuation`
                         `repack_slice`, `evacuation_slice`, `reclaim_slice`
    reclaim.rs           `after_checkpoint` loop, `prepare_slice`, `run_held`,
                         `continued`, `WriterWait::excluding` -> `runWith`, `Step.holds`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/
    publication/director/arena_retirement.rs
                         `expose_arena_retirement`           -> `exposeArenaAdmits`
    lifecycle/serving_runtime/repack.rs
                         `sealed_repack_ceiling`,
                         `repack_sealed_pages_within_request_below`
                                                             -> `repackCandidateAdmitted`
    lifecycle/serving_runtime/retirement.rs
                         `reclaim_checked` discovery report  -> `Outcome.reclaimed`
    publication/director/superseded_inline.rs
                         `charge_superseded_inline_generations` -> `discovered`

`Phase.reclaim progressed pass spent bytes` flattens `Phase::Reclaim` and its
`ReclaimPassProgress`, where `spent` monotonically accumulates
`max retired discovered` per slice so discovery-saturated slices conserve the
full monolithic 64-entry-per-pass (256-per-round) superseded-inline throughput
while bounding both retired artifacts and discovery steps.
Named chunk discovery uses the same artifact slice and byte window before
physical retirement. Its scan count combines with inline discovery by taking
the maximum, and either discovery cursor can keep the phase running.
Only physical retirement advances the retired totals.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:19-36 sha256:57b9cc3556befc0c04703d227d8e704c9ecf5fb870c695a1c7ecb0a7bd3d8642
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:94-168 sha256:a54fa66ca9a08e9a107140d7e80a774a9d3ac427792143815a8c2a9fcfd79334
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:170-209 sha256:1d246c9c6ce31eae4acf36cf14416a83a4ec8cd65b88101041c6b7eebd86168e
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:211-254 sha256:c642228383a9402c3d0845568b3d0462cb520ac972f1f9196348ae3af88b8d34
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:45-79 sha256:818b4ae1509ae756cc5a1890983eb630da6c2d42630cfb71ff4b1c0de6b65f1d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:98-201 sha256:627cbf051ab01278bfbb5e513f32943f2e4155f185bd00ce18693f09b3b2bed8
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:224-241 sha256:b80e13bdef0cb18acfbc527b1f8bc51aba016f22ac035a395a2628e5da8f5f11
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/displaced_retirement/arena_retirement.rs:83-101 sha256:35095a04da92bb1cefdcb0ca19a1c2a1020e0c7be0be0a25911cf81b14cf4a8f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/repack.rs:55-126 sha256:3a98a89827fc8976fbfc967db6937751a17393039df76dbe1f2861388e112d51
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/lifecycle/serving_runtime/retirement.rs:99-131 sha256:80f4122d32d985e1802f86c725aa603b9e3d28c70ceba904b1fa8cf23d19498a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/superseded_inline.rs:56-85 sha256:ff1288f60390a25edc0a7dd5c06dba2646421ee9e30fd9ea3e66e199480f1d3f

namespace ReclaimSliceBounds

/-! ## Budget -/

structure Budget where
  rounds : Nat
  repackGenerations : Nat
  evacuationMoves : Nat
  passes : Nat
  passArtifacts : Nat
  passBytes : Nat
  sliceGenerations : Nat
  sliceMoves : Nat
  sliceArtifacts : Nat
  deriving Repr

/-- The constants of `schedule.rs`. -/
def prod : Budget where
  rounds := 2
  repackGenerations := 16
  evacuationMoves := 64
  passes := 4
  passArtifacts := 64
  passBytes := 64 * 1024 * 1024
  sliceGenerations := 1
  sliceMoves := 1
  sliceArtifacts := 8

/-! ## Store reports -/

inductive RepackEnd | idle | budgetExhausted | refused
  deriving DecidableEq, Repr

inductive EvacuationEnd | idle | budgetExhausted | awaitingRetirement | refused
  deriving DecidableEq, Repr

/-- `PhysicalRetirementDenial`: the four a later checkpoint clears, and every
other variant as `fatal`. -/
inductive Denial | absent | protectedRoot | waiting | arenaIndexCapacity | fatal
  deriving DecidableEq, Repr

inductive ReclaimEnd | drained | budgetExhausted | denied (denial : Denial)
  deriving DecidableEq, Repr

/-- With no discovery failure, the retirement hold can stop retirement
without stopping discovery of the remaining superseded generations. -/
def reclaimEndAfterDiscovery (pending : Bool) (retirement : ReclaimEnd) : ReclaimEnd :=
  if pending then
    match retirement with
    | .drained | .denied .protectedRoot => .budgetExhausted
    | other => other
  else retirement

theorem protected_retirement_keeps_pending_discovery_runnable :
    reclaimEndAfterDiscovery true (.denied .protectedRoot) = .budgetExhausted ∧
    reclaimEndAfterDiscovery false (.denied .protectedRoot) = .denied .protectedRoot := by decide

inductive Slice
  | repack (generations : Nat)
  | repackCheckpoint
  | evacuate (moves : Nat)
  | reclaim (artifacts bytes : Nat)
  deriving DecidableEq, Repr

/-- `prepare_slice`: every slice but the trailing repack checkpoint has a root
step that holds the Home journal writer (`run_held`). That fuzzy Store
checkpoint orders itself beside commits with its own install fence, as the
Home checkpoint does (`UnfencedCheckpointPredrain`), so it runs without a
writer hold. -/
def Slice.holdsWriter : Slice → Bool
  | .repackCheckpoint => false
  | _ => true

def Slice.isRepack : Slice → Bool
  | .repack _ => true
  | _ => false

inductive Outcome
  | repacked (count : Nat) (ending : RepackEnd)
  | repackCheckpointed
  | evacuated (count : Nat) (ending : EvacuationEnd)
  | reclaimed (retired discovered bytes : Nat) (ending : ReclaimEnd)
  | stopped
  deriving DecidableEq, Repr

inductive Failure | retirement | execution | unanswered
  deriving DecidableEq, Repr

/-! ## Schedule -/

inductive Phase
  | repack (repacked : Nat)
  | repackCheckpoint
  | evacuate (repacked : Bool) (moved : Nat)
  | reclaim (progressed : Bool) (pass spent bytes : Nat)
  | done
  deriving DecidableEq, Repr

structure Schedule where
  round : Nat
  phase : Phase
  deriving DecidableEq, Repr

def start : Schedule := ⟨0, .repack 0⟩

/-- `record`'s result: the next schedule, or the failure it returns. -/
inductive Recorded | next (s : Schedule) | failed (f : Failure)
  deriving DecidableEq, Repr

/-- How `after_checkpoint` ended: `Ok(())` (done, stopped or deferred) or a
failure. -/
inductive Ending | ended | failed (f : Failure)
  deriving DecidableEq, Repr

def repackSlice (b : Budget) (repacked : Nat) : Nat :=
  min b.sliceGenerations (b.repackGenerations - repacked)

def evacuationSlice (b : Budget) (moved : Nat) : Nat :=
  min b.sliceMoves (b.evacuationMoves - moved)

def reclaimSlice (b : Budget) (spent : Nat) : Nat :=
  min b.sliceArtifacts (b.passArtifacts - spent)

/-- `next_slice`. -/
def nextSlice (b : Budget) (s : Schedule) : Option Slice :=
  match s.phase with
  | .repack r => some (.repack (repackSlice b r))
  | .repackCheckpoint => some .repackCheckpoint
  | .evacuate _ m => some (.evacuate (evacuationSlice b m))
  | .reclaim _ _ spent bytes => some (.reclaim (reclaimSlice b spent) (b.passBytes - bytes))
  | .done => none

/-- `after_round`. -/
def afterRound (b : Budget) (s : Schedule) (progressed : Bool) : Schedule :=
  if !progressed || s.round + 1 == b.rounds then ⟨s.round, .done⟩
  else ⟨s.round + 1, .repack 0⟩

/-- `after_repack`. -/
def afterRepack (b : Budget) (r count : Nat) (ending : RepackEnd) : Phase :=
  let full := ending == .budgetExhausted && count == repackSlice b r
  if full && r + count < b.repackGenerations then .repack (r + count)
  else if r + count > 0 then .repackCheckpoint
  else .evacuate (ending == .budgetExhausted) 0

/-- `after_evacuation`. -/
def afterEvacuation (b : Budget) (repacked : Bool) (m count : Nat) (ending : EvacuationEnd) :
    Phase :=
  let full := ending == .budgetExhausted && count == evacuationSlice b m
  if full && m + count < b.evacuationMoves then .evacuate repacked (m + count)
  else .reclaim (repacked || decide (m + count > 0) || ending == .awaitingRetirement) 0 0 0

/-- `ReclaimPassProgress::after_spent`, with `record`'s `None => after_round`.
Parameterized by `stepWorkFn` so the retired-only discovery-collapse mutant
runs on the same schedule logic. -/
def afterSpentReclaimWith (stepWorkFn : Nat → Nat → Nat) (b : Budget) (s : Schedule)
    (progressed : Bool) (pass spent bytes retired discovered spentBytes : Nat) : Schedule :=
  let stepWork := stepWorkFn retired discovered
  let full := stepWork == reclaimSlice b spent
  if full && spent + stepWork < b.passArtifacts && bytes + spentBytes < b.passBytes then
    ⟨s.round, .reclaim progressed pass (spent + stepWork) (bytes + spentBytes)⟩
  else if pass + 1 < b.passes then ⟨s.round, .reclaim progressed (pass + 1) 0 0⟩
  else afterRound b s progressed

def afterSpentReclaim := afterSpentReclaimWith max

/-- The denials `record` defers to a later checkpoint. -/
def deferrable : Denial → Bool
  | .absent | .protectedRoot | .waiting | .arenaIndexCapacity => true
  | .fatal => false

/-- `record`, parameterized by deferral and reclaim-work accounting. -/
def recordWith (defers : Denial → Bool) (stepWorkFn : Nat → Nat → Nat)
    (b : Budget) (s : Schedule) : Outcome → Recorded
  | .stopped => .next ⟨s.round, .done⟩
  | .repacked count ending =>
    match s.phase with
    | .repack r => .next ⟨s.round, afterRepack b r count ending⟩
    | _ => .failed .unanswered
  | .repackCheckpointed =>
    match s.phase with
    | .repackCheckpoint => .next ⟨s.round, .evacuate true 0⟩
    | _ => .failed .unanswered
  | .evacuated count ending =>
    match s.phase with
    | .evacuate repacked m => .next ⟨s.round, afterEvacuation b repacked m count ending⟩
    | _ => .failed .unanswered
  | .reclaimed retired discovered spentBytes ending =>
    match s.phase with
    | .reclaim progressed pass spent bytes =>
      match ending with
      | .budgetExhausted =>
        .next (afterSpentReclaimWith stepWorkFn b s progressed pass spent bytes retired discovered spentBytes)
      | .drained => .next (afterRound b s progressed)
      | .denied d => if defers d then .next (afterRound b s progressed) else .failed .retirement
    | _ => .failed .unanswered

def record := recordWith deferrable max

/-! ## The `after_checkpoint` loop -/

/-- One loop turn: whether the request is live, whether the writer was
admitted within the remaining wait, the slice's answer, and whether a repack
slice's unheld selection (`select_sealed_repack_within_request`) named no
generation, so that the selection itself answers the slice. -/
structure Step where
  live : Bool
  admitted : Bool
  answer : Slice → Except Failure Outcome
  selectionEnded : Bool

/-- Whether this turn's slice takes a writer hold: its kind has a root step,
and it is not a repack whose unheld selection already answered it.
`ReclaimWriterHold` proves what a held repack runs. -/
def Step.holds (step : Step) (slice : Slice) : Bool :=
  slice.holdsWriter && !(slice.isRepack && step.selectionEnded)

def runWith (rec : Budget → Schedule → Outcome → Recorded) (b : Budget) :
    Schedule → List Step → List Slice × Ending
  | _, [] => ([], .ended)
  | s, step :: rest =>
    match nextSlice b s with
    | none => ([], .ended)
    | some slice =>
      if !step.live || (step.holds slice && !step.admitted) then ([], .ended)
      else
        match step.answer slice with
        | .error f => ([slice], .failed f)
        | .ok outcome =>
          match rec b s outcome with
          | .failed f => ([slice], .failed f)
          | .next next =>
            let (held, result) := runWith rec b next rest
            (slice :: held, result)

def run := runWith record

/-! ## Per-hold bound -/

def WithinHold (b : Budget) : Slice → Prop
  | .repack g => g ≤ b.sliceGenerations
  | .repackCheckpoint => True
  | .evacuate m => m ≤ b.sliceMoves
  | .reclaim a bytes => a ≤ b.sliceArtifacts ∧ bytes ≤ b.passBytes

theorem nextSlice_within_hold (b : Budget) (s : Schedule) (slice : Slice)
    (h : nextSlice b s = some slice) : WithinHold b slice := by
  unfold nextSlice at h
  split at h <;> simp only [Option.some.injEq, reduceCtorEq] at h <;> subst h <;>
    simp only [WithinHold, repackSlice, evacuationSlice, reclaimSlice] <;>
    first | trivial | omega

theorem run_holds_within_hold (b : Budget) (s : Schedule) (steps : List Step) :
    ∀ slice ∈ (runWith record b s steps).1, WithinHold b slice := by
  induction steps generalizing s with
  | nil => simp [runWith]
  | cons step rest ih =>
    simp only [runWith]
    cases hn : nextSlice b s with
    | none => simp
    | some slice =>
      have hb := nextSlice_within_hold b s slice hn
      simp only
      split
      · simp
      · split
        · simp [hb]
        · split
          · simp [hb]
          · intro x hx
            simp only [List.mem_cons] at hx
            rcases hx with hx | hx
            · exact hx ▸ hb
            · exact ih _ x hx

/-! ## Budget conservation -/

def PhaseInv (b : Budget) : Phase → Prop
  | .repack r => r < b.repackGenerations
  | .repackCheckpoint => True
  | .evacuate _ m => m < b.evacuationMoves
  | .reclaim _ pass spent bytes => pass < b.passes ∧ spent < b.passArtifacts ∧ bytes < b.passBytes
  | .done => True

def Inv (b : Budget) (s : Schedule) : Prop := s.round < b.rounds ∧ PhaseInv b s.phase

def PositiveBudget (b : Budget) : Prop :=
  0 < b.rounds ∧ 0 < b.repackGenerations ∧ 0 < b.evacuationMoves ∧ 0 < b.passes ∧
  0 < b.passArtifacts ∧ 0 < b.passBytes

def PositiveSlices (b : Budget) : Prop :=
  0 < b.sliceGenerations ∧ 0 < b.sliceMoves ∧ 0 < b.sliceArtifacts

theorem start_inv (b : Budget) (hb : PositiveBudget b) : Inv b start := by
  exact ⟨hb.1, hb.2.1⟩

theorem nextSlice_within_remaining (b : Budget) (s : Schedule)
    (hs : PositiveSlices b) (hi : Inv b s) :
    match s.phase with
    | .repack r => 0 < repackSlice b r ∧ r + repackSlice b r ≤ b.repackGenerations
    | .repackCheckpoint => True
    | .evacuate _ m => 0 < evacuationSlice b m ∧ m + evacuationSlice b m ≤ b.evacuationMoves
    | .reclaim _ _ spent bytes =>
      0 < reclaimSlice b spent ∧ spent + reclaimSlice b spent ≤ b.passArtifacts ∧
        bytes + (b.passBytes - bytes) = b.passBytes
    | .done => True := by
  obtain ⟨_, hp⟩ := hi
  obtain ⟨h1, h2, h3⟩ := hs
  cases hph : s.phase <;> simp only [hph, PhaseInv] at hp ⊢ <;>
    simp only [repackSlice, evacuationSlice, reclaimSlice] <;>
    first | trivial | omega

theorem afterRound_inv (b : Budget) (s : Schedule) (p : Bool) (hb : PositiveBudget b)
    (hr : s.round < b.rounds) : Inv b (afterRound b s p) := by
  unfold afterRound
  split
  · exact ⟨hr, trivial⟩
  · rename_i h
    simp only [Bool.or_eq_true, Bool.not_eq_true', beq_iff_eq, not_or] at h
    exact ⟨show s.round + 1 < b.rounds by omega, hb.2.1⟩

theorem record_inv (b : Budget) (s s' : Schedule) (o : Outcome)
    (hb : PositiveBudget b) (hi : Inv b s) (hr : record b s o = .next s') : Inv b s' := by
  obtain ⟨hround, hp⟩ := hi
  unfold record recordWith at hr
  cases o with
  | stopped =>
    simp only [Recorded.next.injEq] at hr; subst hr; exact ⟨hround, trivial⟩
  | repacked count ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i r
    simp only [Recorded.next.injEq] at hr; subst hr
    refine ⟨hround, ?_⟩
    simp only [afterRepack]
    split
    · rename_i h; simp only [Bool.and_eq_true, decide_eq_true_eq] at h
      simp only [PhaseInv]; exact h.2
    · split
      · trivial
      · simp only [PhaseInv]; exact hb.2.2.1
  | repackCheckpointed =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    simp only [Recorded.next.injEq] at hr; subst hr
    exact ⟨hround, hb.2.2.1⟩
  | evacuated count ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    simp only [Recorded.next.injEq] at hr; subst hr
    refine ⟨hround, ?_⟩
    simp only [afterEvacuation]
    split
    · rename_i h; simp only [Bool.and_eq_true, decide_eq_true_eq] at h
      simp only [PhaseInv]; exact h.2
    · simp only [PhaseInv]; exact ⟨hb.2.2.2.1, hb.2.2.2.2.1, hb.2.2.2.2.2⟩
  | reclaimed retired discovered spentBytes ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i progressed pass spent bytes
    simp only [hph, PhaseInv] at hp
    cases ending with
    | budgetExhausted =>
      simp only [Recorded.next.injEq] at hr; subst hr
      simp only [afterSpentReclaimWith]
      by_cases hfull : ((max retired discovered == reclaimSlice b spent) &&
          decide (spent + max retired discovered < b.passArtifacts) &&
          decide (bytes + spentBytes < b.passBytes)) = true
      · simp only [hfull, ↓reduceIte]
        simp only [Bool.and_eq_true, decide_eq_true_eq] at hfull
        exact ⟨hround, hp.1, hfull.1.2, hfull.2⟩
      · simp only [hfull, Bool.false_eq_true, ↓reduceIte]
        by_cases hpass : pass + 1 < b.passes
        · simp only [hpass, ↓reduceIte]; exact ⟨hround, hpass, hb.2.2.2.2.1, hb.2.2.2.2.2⟩
        · simp only [hpass, ↓reduceIte]; exact afterRound_inv b s progressed hb hround
    | drained =>
      simp only [Recorded.next.injEq] at hr; subst hr; exact afterRound_inv b s progressed hb hround
    | denied d =>
      by_cases hd : deferrable d = true
      · simp only [hd, ↓reduceIte, Recorded.next.injEq] at hr; subst hr
        exact afterRound_inv b s progressed hb hround
      · simp only [hd, Bool.false_eq_true, ↓reduceIte, reduceCtorEq] at hr

/-! ## Universal termination and hold-count upper bound -/

/-- Ceiling division `⌈n / d⌉` for positive `d`. -/
def ceilDiv (n d : Nat) : Nat := (n + d - 1) / d

theorem ceilDiv_pos (n d : Nat) (hn : 0 < n) (hd : 0 < d) : 0 < ceilDiv n d := by
  unfold ceilDiv
  exact Nat.div_pos (by omega) hd

theorem ceilDiv_step_lt (n d : Nat) (hn : 0 < n) (hd : 0 < d) (hgt : d < n) :
    ceilDiv (n - d) d < ceilDiv n d := by
  unfold ceilDiv
  have hrew : n + d - 1 = (n - d + d - 1) + d := by omega
  rw [hrew, Nat.add_div_right _ hd]
  omega

/-- Maximum writer holds one round can ever execute. -/
def roundMaxHolds (b : Budget) : Nat :=
  ceilDiv b.repackGenerations b.sliceGenerations + 1 +
    ceilDiv b.evacuationMoves b.sliceMoves +
    b.passes * ceilDiv b.passArtifacts b.sliceArtifacts

/-- Strict lexicographic upper bound on remaining holds from schedule state `s`. -/
def phaseMeasure (b : Budget) (s : Schedule) : Nat :=
  let tailRounds := (b.rounds - 1 - s.round) * roundMaxHolds b
  let passHolds := ceilDiv b.passArtifacts b.sliceArtifacts
  match s.phase with
  | .done => 0
  | .reclaim _ pass spent _ =>
    ceilDiv (b.passArtifacts - spent) b.sliceArtifacts +
      (b.passes - 1 - pass) * passHolds + tailRounds
  | .evacuate _ m =>
    ceilDiv (b.evacuationMoves - m) b.sliceMoves +
      b.passes * passHolds + tailRounds
  | .repackCheckpoint =>
    1 + ceilDiv b.evacuationMoves b.sliceMoves +
      b.passes * passHolds + tailRounds
  | .repack r =>
    ceilDiv (b.repackGenerations - r) b.sliceGenerations + 1 +
      ceilDiv b.evacuationMoves b.sliceMoves +
      b.passes * passHolds + tailRounds

theorem afterRound_measure_le (b : Budget) (s : Schedule) (p : Bool)
    (hr : s.round < b.rounds) :
    phaseMeasure b (afterRound b s p) ≤ (b.rounds - 1 - s.round) * roundMaxHolds b := by
  unfold afterRound
  split
  · simp [phaseMeasure]
  · rename_i h
    simp only [Bool.or_eq_true, Bool.not_eq_true', beq_iff_eq, not_or] at h
    have hlt : s.round + 1 < b.rounds := by omega
    have hmul :
        (b.rounds - 1 - s.round) * roundMaxHolds b =
          roundMaxHolds b + (b.rounds - 1 - (s.round + 1)) * roundMaxHolds b := by
      have hsub : b.rounds - 1 - s.round = (b.rounds - 1 - (s.round + 1)) + 1 := by omega
      rw [hsub, Nat.add_mul, Nat.one_mul, Nat.add_comm]
    simp only [phaseMeasure, Nat.sub_zero, roundMaxHolds] at hmul ⊢
    omega

/-- Every valid non-terminal transition strictly decreases `phaseMeasure`,
including adversarial 0-progress `budgetExhausted` outcomes. -/
theorem record_decreases_measure (b : Budget) (s s' : Schedule) (o : Outcome)
    (hb : PositiveBudget b) (hs : PositiveSlices b) (hi : Inv b s)
    (hne : s.phase ≠ .done) (hr : record b s o = .next s') :
    phaseMeasure b s' < phaseMeasure b s := by
  obtain ⟨hround, hp⟩ := hi
  obtain ⟨hs1, hs2, hs3⟩ := hs
  unfold record recordWith at hr
  cases o with
  | stopped =>
    simp only [Recorded.next.injEq] at hr; subst hr
    cases hph : s.phase with
    | done => exact absurd hph hne
    | repack r =>
      simp only [hph, PhaseInv] at hp
      have hpos := ceilDiv_pos (b.repackGenerations - r) b.sliceGenerations (by omega) hs1
      simp only [phaseMeasure, hph]; omega
    | repackCheckpoint =>
      simp only [phaseMeasure, hph]; omega
    | evacuate _ m =>
      simp only [hph, PhaseInv] at hp
      have hpos := ceilDiv_pos (b.evacuationMoves - m) b.sliceMoves (by omega) hs2
      simp only [phaseMeasure, hph]; omega
    | reclaim _ pass spent _ =>
      simp only [hph, PhaseInv] at hp
      have hpos := ceilDiv_pos (b.passArtifacts - spent) b.sliceArtifacts (by omega) hs3
      simp only [phaseMeasure, hph]; omega
  | repacked count ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i r
    simp only [hph, PhaseInv] at hp
    simp only [Recorded.next.injEq] at hr; subst hr
    simp only [afterRepack]
    split
    · rename_i h
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at h
      have hcnt : count = b.sliceGenerations := by
        have := h.1.2; unfold repackSlice at this; omega
      have hlt := ceilDiv_step_lt (b.repackGenerations - r) b.sliceGenerations (by omega) hs1 (by omega)
      have hsub : b.repackGenerations - (r + count) = b.repackGenerations - r - b.sliceGenerations := by omega
      simp only [phaseMeasure, hph, hsub]; omega
    · split
      · have hpos := ceilDiv_pos (b.repackGenerations - r) b.sliceGenerations (by omega) hs1
        simp only [phaseMeasure, hph]; omega
      · have hpos := ceilDiv_pos (b.repackGenerations - r) b.sliceGenerations (by omega) hs1
        simp only [phaseMeasure, hph, Nat.sub_zero]; omega
  | repackCheckpointed =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    simp only [Recorded.next.injEq] at hr; subst hr
    simp only [phaseMeasure, hph, Nat.sub_zero]; omega
  | evacuated count ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i repacked m
    simp only [hph, PhaseInv] at hp
    simp only [Recorded.next.injEq] at hr; subst hr
    simp only [afterEvacuation]
    split
    · rename_i h
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at h
      have hcnt : count = b.sliceMoves := by
        have := h.1.2; unfold evacuationSlice at this; omega
      have hlt := ceilDiv_step_lt (b.evacuationMoves - m) b.sliceMoves (by omega) hs2 (by omega)
      have hsub : b.evacuationMoves - (m + count) = b.evacuationMoves - m - b.sliceMoves := by omega
      simp only [phaseMeasure, hph, hsub]; omega
    · have hpos := ceilDiv_pos (b.evacuationMoves - m) b.sliceMoves (by omega) hs2
      have hpass : b.passes * ceilDiv b.passArtifacts b.sliceArtifacts =
          ceilDiv b.passArtifacts b.sliceArtifacts + (b.passes - 1) * ceilDiv b.passArtifacts b.sliceArtifacts := by
        have h1 : b.passes = (b.passes - 1) + 1 := by have := hb.2.2.2.1; omega
        conv => lhs; rw [h1, Nat.add_mul, Nat.one_mul, Nat.add_comm]
      simp only [phaseMeasure, hph, Nat.sub_zero]; omega
  | reclaimed retired discovered spentBytes ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i progressed pass spent bytes
    simp only [hph, PhaseInv] at hp
    have hpos := ceilDiv_pos (b.passArtifacts - spent) b.sliceArtifacts (by omega) hs3
    cases ending with
    | budgetExhausted =>
      simp only [Recorded.next.injEq] at hr; subst hr
      simp only [afterSpentReclaimWith]
      by_cases hfull : ((max retired discovered == reclaimSlice b spent) &&
          decide (spent + max retired discovered < b.passArtifacts) &&
          decide (bytes + spentBytes < b.passBytes)) = true
      · simp only [hfull, ↓reduceIte]
        simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at hfull
        have hstep : max retired discovered = b.sliceArtifacts := by
          have := hfull.1.1; unfold reclaimSlice at this; omega
        have hlt := ceilDiv_step_lt (b.passArtifacts - spent) b.sliceArtifacts (by omega) hs3 (by omega)
        have hsub : b.passArtifacts - (spent + max retired discovered) =
            b.passArtifacts - spent - b.sliceArtifacts := by omega
        simp only [phaseMeasure, hph, hsub]; omega
      · simp only [hfull, Bool.false_eq_true, ↓reduceIte]
        by_cases hpass : pass + 1 < b.passes
        · simp only [hpass, ↓reduceIte]
          have hmul :
              (b.passes - 1 - pass) * ceilDiv b.passArtifacts b.sliceArtifacts =
                ceilDiv b.passArtifacts b.sliceArtifacts +
                  (b.passes - 1 - (pass + 1)) * ceilDiv b.passArtifacts b.sliceArtifacts := by
            have h1 : b.passes - 1 - pass = (b.passes - 1 - (pass + 1)) + 1 := by omega
            rw [h1, Nat.add_mul, Nat.one_mul, Nat.add_comm]
          simp only [phaseMeasure, hph, Nat.sub_zero]; omega
        · simp only [hpass, ↓reduceIte]
          have har := afterRound_measure_le b s progressed hround
          simp only [phaseMeasure, hph] at har ⊢; omega
    | drained =>
      simp only [Recorded.next.injEq] at hr; subst hr
      have har := afterRound_measure_le b s progressed hround
      simp only [phaseMeasure, hph] at har ⊢; omega
    | denied d =>
      by_cases hd : deferrable d = true
      · simp only [hd, ↓reduceIte, Recorded.next.injEq] at hr; subst hr
        have har := afterRound_measure_le b s progressed hround
        simp only [phaseMeasure, hph] at har ⊢; omega
      · simp only [hd, Bool.false_eq_true, ↓reduceIte, reduceCtorEq] at hr

/-- Universal termination & hold-count upper bound over arbitrary `Step` lists. -/
theorem run_holds_le_measure (b : Budget) (s : Schedule) (steps : List Step)
    (hb : PositiveBudget b) (hs : PositiveSlices b) (hi : Inv b s) :
    (run b s steps).1.length ≤ phaseMeasure b s := by
  induction steps generalizing s with
  | nil => simp [run, runWith]
  | cons step rest ih =>
    simp only [run, runWith]
    cases hn : nextSlice b s with
    | none => simp
    | some slice =>
      have hne : s.phase ≠ .done := by
        intro hd; simp [nextSlice, hd] at hn
      have hpos : 0 < phaseMeasure b s := by
        obtain ⟨_, hp⟩ := hi
        obtain ⟨hs1, hs2, hs3⟩ := hs
        cases hph : s.phase with
        | done => exact absurd hph hne
        | repack r =>
          simp only [hph, PhaseInv] at hp
          have h := ceilDiv_pos (b.repackGenerations - r) b.sliceGenerations (by omega) hs1
          simp only [phaseMeasure, hph]; omega
        | repackCheckpoint =>
          simp only [phaseMeasure, hph]; omega
        | evacuate _ m =>
          simp only [hph, PhaseInv] at hp
          have h := ceilDiv_pos (b.evacuationMoves - m) b.sliceMoves (by omega) hs2
          simp only [phaseMeasure, hph]; omega
        | reclaim _ pass spent _ =>
          simp only [hph, PhaseInv] at hp
          have h := ceilDiv_pos (b.passArtifacts - spent) b.sliceArtifacts (by omega) hs3
          simp only [phaseMeasure, hph]; omega
      simp only
      split
      · simp
      · cases ha : step.answer slice with
        | error f => simp; omega
        | ok outcome =>
          cases hrec : record b s outcome with
          | failed f =>
            simp [hrec]; omega
          | next s' =>
            have hinv' := record_inv b s s' outcome hb hi hrec
            have hdec := record_decreases_measure b s s' outcome hb hs hi hne hrec
            have hih := ih s' hinv'
            simp only [run] at hih
            simp only [hrec, List.length_cons]
            omega

/-- Production schedule never executes more than 226 writer holds on any input
sequence, adversarial zero-progress answers included (2 rounds × (16 repack +
1 trailing repack checkpoint + 64 move + 32 reclaim)). -/
theorem prod_run_holds_le_226 (steps : List Step) :
    (run prod start steps).1.length ≤ 226 := by
  have hb : PositiveBudget prod := by
    simp [PositiveBudget, prod]
  have hs : PositiveSlices prod := by
    simp [PositiveSlices, prod]
  have h := run_holds_le_measure prod start steps hb hs (start_inv prod hb)
  have hm : phaseMeasure prod start = 226 := by decide
  omega

/-! ## Monolithic ceiling & discovery throughput conservation -/

def fullAnswer : Slice → Except Failure Outcome
  | .repack g => .ok (.repacked g .budgetExhausted)
  | .repackCheckpoint => .ok .repackCheckpointed
  | .evacuate m => .ok (.evacuated m .budgetExhausted)
  | .reclaim a _ => .ok (.reclaimed a 0 0 .budgetExhausted)

def discoveryOnlyAnswer : Slice → Except Failure Outcome
  | .repack _ => .ok (.repacked 0 .idle)
  | .repackCheckpoint => .ok .repackCheckpointed
  | .evacuate _ => .ok (.evacuated 0 .idle)
  | .reclaim a _ => .ok (.reclaimed 0 a 0 .budgetExhausted)

def fullSteps (n : Nat) : List Step := List.replicate n ⟨true, true, fullAnswer, false⟩
def discoverySteps (n : Nat) : List Step := List.replicate n ⟨true, true, discoveryOnlyAnswer, false⟩

def repackTotal : List Slice → Nat
  | [] => 0
  | .repack g :: rest => g + repackTotal rest
  | _ :: rest => repackTotal rest

def repackCheckpointTotal : List Slice → Nat
  | [] => 0
  | .repackCheckpoint :: rest => 1 + repackCheckpointTotal rest
  | _ :: rest => repackCheckpointTotal rest

def evacuationTotal : List Slice → Nat
  | [] => 0
  | .evacuate m :: rest => m + evacuationTotal rest
  | _ :: rest => evacuationTotal rest

def reclaimTotal : List Slice → Nat
  | [] => 0
  | .reclaim a _ :: rest => a + reclaimTotal rest
  | _ :: rest => reclaimTotal rest

def ceiling (b : Budget) : Nat × Nat × Nat :=
  (b.rounds * b.repackGenerations, b.rounds * b.evacuationMoves,
    b.rounds * b.passes * b.passArtifacts)

def slicedTotals (b : Budget) (holds : Nat) : Nat × Nat × Nat :=
  let held := (run b start (fullSteps holds)).1
  (repackTotal held, evacuationTotal held, reclaimTotal held)

theorem full_slices_reach_the_monolithic_ceiling :
    slicedTotals prod 300 = ceiling prod ∧
      repackCheckpointTotal (run prod start (fullSteps 300)).1 = prod.rounds ∧
      (run prod start (fullSteps 300)).1.length = 226 ∧
      (run prod start (fullSteps 300)).2 = .ended := by
  decide +kernel

/-- Discovery-saturated reclaim slices (`retired = 0, discovered = 8`) still
drain the full monolithic 4 × 64 = 256 superseded-inline entries per round. -/
theorem discovery_only_slices_reach_monolithic_pass_quota :
    reclaimTotal (run prod start (discoverySteps 64)).1 = prod.passes * prod.passArtifacts ∧
      (run prod start (discoverySteps 64)).2 = .ended := by
  decide +kernel

theorem reclaim_slice_bytes_are_the_pass_window (b : Budget) (p : Bool) (round pass spent bytes : Nat) :
    nextSlice b ⟨round, .reclaim p pass spent bytes⟩ =
      some (.reclaim (reclaimSlice b spent) (b.passBytes - bytes)) := rfl

/-! ## Cross-slice Store contracts -/

/-- Round-scoped repack ceiling (`repack.rs`, `sealed_page_scan.rs:250`):
a candidate sealed generation is admitted only when it does not exceed the
round's captured ceiling. -/
def repackCandidateAdmitted (ceiling : Option Nat) (candidate : Nat) : Bool :=
  match ceiling with
  | none => true
  | some limit => decide (candidate ≤ limit)

/-- Fresh sparse outputs (`candidate > limit`) created during a round are
skipped by every later slice in the same round. -/
theorem round_ceiling_skips_fresh_outputs (limit candidate : Nat) (h : limit < candidate) :
    repackCandidateAdmitted (some limit) candidate = false := by
  simp [repackCandidateAdmitted]; omega

/-- Mutant: recomputing the ceiling to `tail = limit + 1` on the next slice
admits the previous slice's fresh sparse output `limit + 1`. -/
theorem mutant_recomputed_ceiling_chases_fresh_output (limit : Nat) :
    repackCandidateAdmitted (some (limit + 1)) (limit + 1) = true := by
  simp [repackCandidateAdmitted]

/-- Cross-slice arena retirement (`arena_retirement.rs:84-101`): an arena
excluded from allocation and proven empty at `emptyAt` remains eligible for
retirement at any root generation `current ≥ emptyAt`. -/
def exposeArenaAdmits (progressArena targetArena : Nat) (emptyAt : Option Nat) (current : Nat) : Bool :=
  progressArena == targetArena &&
    match emptyAt with
    | none => false
    | some e => decide (e ≤ current)

theorem interleaved_commit_preserves_arena_retirement (arena e delta : Nat) :
    exposeArenaAdmits arena arena (some e) (e + delta) = true := by
  simp [exposeArenaAdmits]

theorem arena_retirement_refuses_wrong_arena_or_unproven_emptiness
    (a1 a2 e current : Nat) (hne : a1 ≠ a2) (hlt : current < e) :
    exposeArenaAdmits a1 a2 (some e) current = false ∧
    exposeArenaAdmits a1 a1 none current = false ∧
    exposeArenaAdmits a1 a1 (some e) current = false := by
  refine ⟨?_, ?_, ?_⟩
  · simp [exposeArenaAdmits, hne]
  · simp [exposeArenaAdmits]
  · simp [exposeArenaAdmits]; omega

/-- Mutant: exact root equality `emptyAt == some current` falsely rejects
retirement whenever an interleaved commit advances `current = e + 1`. -/
def exposeArenaExactMutant (progressArena targetArena : Nat) (emptyAt : Option Nat) (current : Nat) : Bool :=
  progressArena == targetArena && emptyAt == some current

theorem mutant_exact_root_equality_rejects_interleaved_commit (arena e : Nat) :
    exposeArenaExactMutant arena arena (some e) (e + 1) = false := by
  simp [exposeArenaExactMutant]

/-! ## Stop, cancellation and failure -/

theorem stopped_names_no_slice (b : Budget) (s : Schedule) :
    record b s .stopped = .next ⟨s.round, .done⟩ ∧ nextSlice b ⟨s.round, .done⟩ = none :=
  ⟨rfl, rfl⟩

theorem boundary_stop_takes_no_hold (b : Budget) (s : Schedule) (step : Step) (rest : List Step)
    (h : step.live = false ∨
      (step.admitted = false ∧ ∀ slice, nextSlice b s = some slice → step.holds slice = true)) :
    run b s (step :: rest) = ([], .ended) := by
  simp only [run, runWith]
  cases hn : nextSlice b s with
  | none => rfl
  | some slice =>
    rcases h with h | ⟨h, hw⟩
    · simp [h]
    · simp [h, hw slice hn]

/-- The trailing repack checkpoint runs whether or not the writer is free: a
commit holding the writer neither defers it nor is stalled by it. -/
theorem repack_checkpoint_runs_without_writer (b : Budget) (s : Schedule) (step : Step)
    (rest : List Step) (hn : nextSlice b s = some .repackCheckpoint) (hl : step.live = true)
    (hs : step.answer .repackCheckpoint = .ok .repackCheckpointed) :
    (run b s (step :: rest)).1.head? = some .repackCheckpoint := by
  cases hrec : record b s .repackCheckpointed with
  | failed f => simp [run, runWith, hn, hl, hs, Step.holds, Slice.holdsWriter, hrec]
  | next s' => simp [run, runWith, hn, hl, hs, Step.holds, Slice.holdsWriter, hrec]

/-- A repack slice whose unheld selection names no generation is answered
whether or not the writer is free: a busy writer neither defers nor waits for
it, and no hold is taken for it. -/
theorem ended_selection_answers_without_writer (b : Budget) (s : Schedule) (g : Nat)
    (step : Step) (rest : List Step) (hn : nextSlice b s = some (.repack g))
    (hl : step.live = true) (he : step.selectionEnded = true) (ending : RepackEnd)
    (hs : step.answer (.repack g) = .ok (.repacked 0 ending)) :
    (run b s (step :: rest)).1.head? = some (.repack g) := by
  cases hrec : record b s (.repacked 0 ending) with
  | failed f => simp [run, runWith, hn, hl, hs, he, Step.holds, Slice.isRepack, hrec]
  | next s' => simp [run, runWith, hn, hl, hs, he, Step.holds, Slice.isRepack, hrec]

/-- A selected generation still waits for the writer: a busy writer defers
its repack, as it deferred master's whole repack slice. -/
theorem selected_repack_waits_for_writer (b : Budget) (s : Schedule) (g : Nat)
    (step : Step) (rest : List Step) (hn : nextSlice b s = some (.repack g))
    (he : step.selectionEnded = false) (ha : step.admitted = false) :
    run b s (step :: rest) = ([], .ended) := by
  simp [run, runWith, hn, he, ha, Step.holds, Slice.holdsWriter, Slice.isRepack]

/-- Every other slice still holds the writer: a busy writer defers it. -/
theorem held_slices_are_all_but_the_repack_checkpoint (slice : Slice) :
    slice.holdsWriter = false ↔ slice = .repackCheckpoint := by
  cases slice <;> simp [Slice.holdsWriter]

theorem stopped_answer_ends_after_one_hold (b : Budget) (s : Schedule) (slice : Slice)
    (step : Step) (rest : List Step) (hn : nextSlice b s = some slice)
    (hl : step.live = true) (ha : step.admitted = true) (hs : step.answer slice = .ok .stopped) :
    run b s (step :: rest) = ([slice], .ended) := by
  have hdone : runWith (recordWith deferrable max) b ⟨s.round, .done⟩ rest = ([], .ended) := by
    cases rest <;> rfl
  simp [run, runWith, hn, hl, ha, hs, record, recordWith, hdone]

theorem execution_failure_propagates (b : Budget) (s : Schedule) (slice : Slice) (step : Step)
    (rest : List Step) (hn : nextSlice b s = some slice) (hl : step.live = true)
    (ha : step.admitted = true) (he : step.answer slice = .error .execution) :
    run b s (step :: rest) = ([slice], .failed .execution) := by
  simp [run, runWith, hn, hl, ha, he]

theorem fatal_denial_propagates (b : Budget) (s : Schedule) (p : Bool)
    (pass spent bytes retired discovered spentBytes : Nat)
    (hs : s.phase = .reclaim p pass spent bytes) :
    record b s (.reclaimed retired discovered spentBytes (.denied .fatal)) = .failed .retirement := by
  simp [record, recordWith, hs, deferrable]

theorem fatal_denial_leaves_the_loop (b : Budget) (s : Schedule) (slice : Slice) (step : Step)
    (rest : List Step) (hn : nextSlice b s = some slice) (hl : step.live = true)
    (ha : step.admitted = true) (p : Bool) (pass spent bytes retired discovered spentBytes : Nat)
    (hs : s.phase = .reclaim p pass spent bytes)
    (he : step.answer slice = .ok (.reclaimed retired discovered spentBytes (.denied .fatal))) :
    run b s (step :: rest) = ([slice], .failed .retirement) := by
  have hf := fatal_denial_propagates b s p pass spent bytes retired discovered spentBytes hs
  simp only [run] at hf ⊢
  simp [runWith, hn, hl, ha, he, hf]

theorem deferrable_denial_ends_the_round (b : Budget) (s : Schedule) (p : Bool)
    (pass spent bytes retired discovered spentBytes : Nat) (d : Denial) (hd : deferrable d = true)
    (hs : s.phase = .reclaim p pass spent bytes) :
    record b s (.reclaimed retired discovered spentBytes (.denied d)) = .next (afterRound b s p) := by
  simp [record, recordWith, hs, hd]

theorem idle_round_is_last (b : Budget) (s : Schedule) :
    (afterRound b s false).phase = .done := by
  simp [afterRound]

/-! ## Mutants -/

def monolithic : Budget :=
  { prod with sliceGenerations := 16, sliceMoves := 64, sliceArtifacts := 64 }

theorem mutant_monolithic_hold_exceeds_the_hold_bound :
    ∃ s slice, nextSlice monolithic s = some slice ∧ ¬ WithinHold prod slice :=
  ⟨start, .repack 16, rfl, by simp [WithinHold, prod]⟩

def shrunk : Budget := { prod with repackGenerations := 8 }

theorem mutant_shrunk_total_misses_the_ceiling :
    slicedTotals shrunk 300 ≠ ceiling prod := by
  decide +kernel

theorem mutant_blind_deferral_swallows_fatal_denials :
    recordWith (fun _ => true) max prod ⟨0, .reclaim true 0 0 0⟩ (.reclaimed 0 0 0 (.denied .fatal)) ≠
      .failed .retirement := by
  decide

/-- Mutant: counting only `retired` (ignoring `discovered_superseded`) collapses
discovery-only throughput 8× from 256 to 32 entries per round. -/
theorem mutant_retired_only_collapses_discovery :
    reclaimTotal (runWith (recordWith deferrable (fun retired _ => retired)) prod start (discoverySteps 64)).1 = 32 := by
  decide +kernel

/-! ## Vectors replayed by `schedule_reproduces_the_lean_model_vectors` -/

def scripted : List Outcome → List Slice × Ending
  | outcomes =>
    let steps := outcomes.map fun o => (⟨true, true, fun _ => .ok o, false⟩ : Step)
    run prod start steps

theorem vector_idle :
    scripted [.repacked 0 .idle, .evacuated 0 .idle, .reclaimed 0 0 0 .drained] =
      ([.repack 1, .evacuate 1, .reclaim 8 67108864], .ended) := by decide

theorem vector_progressing_round :
    scripted [.repacked 1 .budgetExhausted, .repacked 1 .budgetExhausted,
      .repacked 0 .budgetExhausted, .repackCheckpointed, .evacuated 0 .awaitingRetirement,
      .reclaimed 8 0 1048576 .budgetExhausted, .reclaimed 3 0 0 .drained,
      .repacked 0 .idle, .evacuated 0 .idle, .reclaimed 0 0 0 .drained] =
      ([.repack 1, .repack 1, .repack 1, .repackCheckpoint, .evacuate 1, .reclaim 8 67108864,
        .reclaim 8 66060288, .repack 1, .evacuate 1, .reclaim 8 67108864], .ended) := by decide

theorem vector_fatal_after_new_pass :
    scripted [.repacked 0 .idle, .evacuated 0 .idle,
      .reclaimed 2 0 67000000 .budgetExhausted, .reclaimed 0 0 0 (.denied .fatal)] =
      ([.repack 1, .evacuate 1, .reclaim 8 67108864, .reclaim 8 67108864],
        .failed .retirement) := by decide

theorem vector_stopped_mid_round :
    scripted [.repacked 1 .budgetExhausted, .repacked 0 .refused, .repackCheckpointed,
      .evacuated 1 .budgetExhausted, .stopped, .reclaimed 0 0 0 .drained] =
      ([.repack 1, .repack 1, .repackCheckpoint, .evacuate 1, .evacuate 1], .ended) := by decide

end ReclaimSliceBounds
