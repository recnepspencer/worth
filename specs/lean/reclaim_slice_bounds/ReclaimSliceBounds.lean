/-
Sliced checkpoint reclamation: one checkpoint's reclamation budget spent in
slices that each fit one short Home journal writer hold.

Mirrors
  workspaces/worth-store/crates/worth-store-application/src/checkpoint/
    reclaim/schedule.rs  the constants                       -> `Budget`, `prod`
                         `ReclaimSchedule::next_slice`         -> `nextSlice`
                         `ReclaimSchedule::record`             -> `recordWith deferrable`
                         `ReclaimSchedule::after_round`        -> `afterRound`
                         `ReclaimPassProgress::{slice, after_spent}`
                                                               -> `nextSlice`, `afterSpentReclaim`
                         `after_repack`, `after_evacuation`    -> `afterRepack`, `afterEvacuation`
                         `repack_slice`, `evacuation_slice`, `reclaim_slice`
    reclaim.rs           `after_checkpoint` loop, `continued`  -> `runWith record`

`Phase.reclaim progressed pass retired bytes` flattens `Phase::Reclaim` and its
`ReclaimPassProgress`.

The Store passes are abstracted to what the schedule reads: a count, the
reported end, and (for reclaim) retired bytes. The invariant theorems hold
for any reported count, so they do not assume the Store honours its budget.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:19-35 sha256:8d407c7abaffc3c91ce73f6d806c4f1647f7d43201bbfeb683d443a6947216dc
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:89-154 sha256:9e32932f3d61eb39a164a61c998b0504bf855d81635d38a75302fa57838b5d7c
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:156-191 sha256:cec7d13580aa69e703815048a951781a3b1d19a61529904777c396f059d6888d
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim/schedule.rs:193-231 sha256:ce3dcb8d70c86861a46573c322b81d7dc0e77cbde19993fde0b50b2308578137
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:39-66 sha256:87cf28aacda4249d17f3cea7b0769c21931ec8f0de321a8df04122603f335d3e
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:86-117 sha256:24a2e23f7c91d31af9780aafcf8f0ec4cb4ded64ae39da2c28019a8c8af99d1a
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/reclaim.rs:140-156 sha256:eb2274104e5bf3361bfa3da0c5ddfe32195b7f6f0d229565e31681f76331198b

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

inductive Slice
  | repack (generations : Nat)
  | evacuate (moves : Nat)
  | reclaim (artifacts bytes : Nat)
  deriving DecidableEq, Repr

inductive Outcome
  | repacked (count : Nat) (ending : RepackEnd)
  | evacuated (count : Nat) (ending : EvacuationEnd)
  | reclaimed (artifacts bytes : Nat) (ending : ReclaimEnd)
  | stopped
  deriving DecidableEq, Repr

inductive Failure | retirement | execution | unanswered
  deriving DecidableEq, Repr

/-! ## Schedule -/

inductive Phase
  | repack (repacked : Nat)
  | evacuate (repacked : Bool) (moved : Nat)
  | reclaim (progressed : Bool) (pass retired bytes : Nat)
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

def reclaimSlice (b : Budget) (retired : Nat) : Nat :=
  min b.sliceArtifacts (b.passArtifacts - retired)

/-- `next_slice`. -/
def nextSlice (b : Budget) (s : Schedule) : Option Slice :=
  match s.phase with
  | .repack r => some (.repack (repackSlice b r))
  | .evacuate _ m => some (.evacuate (evacuationSlice b m))
  | .reclaim _ _ r bytes => some (.reclaim (reclaimSlice b r) (b.passBytes - bytes))
  | .done => none

/-- `after_round`. -/
def afterRound (b : Budget) (s : Schedule) (progressed : Bool) : Schedule :=
  if !progressed || s.round + 1 == b.rounds then ⟨s.round, .done⟩
  else ⟨s.round + 1, .repack 0⟩

/-- `after_repack`. -/
def afterRepack (b : Budget) (r count : Nat) (ending : RepackEnd) : Phase :=
  let full := ending == .budgetExhausted && count == repackSlice b r
  if full && r + count < b.repackGenerations then .repack (r + count)
  else .evacuate (decide (r + count > 0) || ending == .budgetExhausted) 0

/-- `after_evacuation`. -/
def afterEvacuation (b : Budget) (repacked : Bool) (m count : Nat) (ending : EvacuationEnd) :
    Phase :=
  let full := ending == .budgetExhausted && count == evacuationSlice b m
  if full && m + count < b.evacuationMoves then .evacuate repacked (m + count)
  else .reclaim (repacked || decide (m + count > 0) || ending == .awaitingRetirement) 0 0 0

/-- `ReclaimPassProgress::after_spent`, with `record`'s `None => after_round`. -/
def afterSpentReclaim (b : Budget) (s : Schedule) (progressed : Bool) (pass r bytes count spent : Nat) :
    Schedule :=
  let full := count == reclaimSlice b r
  if full && r + count < b.passArtifacts && bytes + spent < b.passBytes then
    ⟨s.round, .reclaim progressed pass (r + count) (bytes + spent)⟩
  else if pass + 1 < b.passes then ⟨s.round, .reclaim progressed (pass + 1) 0 0⟩
  else afterRound b s progressed

/-- The denials `record` defers to a later checkpoint. -/
def deferrable : Denial → Bool
  | .absent | .protectedRoot | .waiting | .arenaIndexCapacity => true
  | .fatal => false

/-- `record`, with the deferral classification as a parameter so the
blind-deferral mutant is the same code. -/
def recordWith (defers : Denial → Bool) (b : Budget) (s : Schedule) : Outcome → Recorded
  | .stopped => .next ⟨s.round, .done⟩
  | .repacked count ending =>
    match s.phase with
    | .repack r => .next ⟨s.round, afterRepack b r count ending⟩
    | _ => .failed .unanswered
  | .evacuated count ending =>
    match s.phase with
    | .evacuate repacked m => .next ⟨s.round, afterEvacuation b repacked m count ending⟩
    | _ => .failed .unanswered
  | .reclaimed count spent ending =>
    match s.phase with
    | .reclaim progressed pass r bytes =>
      match ending with
      | .budgetExhausted => .next (afterSpentReclaim b s progressed pass r bytes count spent)
      | .drained => .next (afterRound b s progressed)
      | .denied d => if defers d then .next (afterRound b s progressed) else .failed .retirement
    | _ => .failed .unanswered

def record := recordWith deferrable

/-! ## The `after_checkpoint` loop -/

/-- One loop iteration's environment: whether `consult` is live, whether the
writer was admitted before the remaining wait, and the Store's answer to the
slice (`.error .execution` for `Failure::Execution`). -/
structure Step where
  live : Bool
  admitted : Bool
  answer : Slice → Except Failure Outcome

/-- The slices held, in order, and how reclamation ended. Running out of
steps stands for the remaining checkpoint work being deferred. -/
def runWith (rec : Budget → Schedule → Outcome → Recorded) (b : Budget) :
    Schedule → List Step → List Slice × Ending
  | _, [] => ([], .ended)
  | s, step :: rest =>
    match nextSlice b s with
    | none => ([], .ended)
    | some slice =>
      if !step.live || !step.admitted then ([], .ended)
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

/-- What one writer hold may run. -/
def WithinHold (b : Budget) : Slice → Prop
  | .repack g => g ≤ b.sliceGenerations
  | .evacuate m => m ≤ b.sliceMoves
  | .reclaim a bytes => a ≤ b.sliceArtifacts ∧ bytes ≤ b.passBytes

theorem nextSlice_within_hold (b : Budget) (s : Schedule) (slice : Slice)
    (h : nextSlice b s = some slice) : WithinHold b slice := by
  unfold nextSlice at h
  split at h <;> simp only [Option.some.injEq, reduceCtorEq] at h <;> subst h <;>
    simp only [WithinHold, repackSlice, evacuationSlice, reclaimSlice] <;> omega

/-- Every hold of every run executes one slice within the hold bound. -/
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

/-- The state invariant: every running phase still has budget left. -/
def PhaseInv (b : Budget) : Phase → Prop
  | .repack r => r < b.repackGenerations
  | .evacuate _ m => m < b.evacuationMoves
  | .reclaim _ pass r bytes => pass < b.passes ∧ r < b.passArtifacts ∧ bytes < b.passBytes
  | .done => True

def Inv (b : Budget) (s : Schedule) : Prop := s.round < b.rounds ∧ PhaseInv b s.phase

def PositiveBudget (b : Budget) : Prop :=
  0 < b.rounds ∧ 0 < b.repackGenerations ∧ 0 < b.evacuationMoves ∧ 0 < b.passes ∧
  0 < b.passArtifacts ∧ 0 < b.passBytes

theorem start_inv (b : Budget) (hb : PositiveBudget b) : Inv b start := by
  exact ⟨hb.1, hb.2.1⟩

/-- A slice never asks past what is left of its round's or pass's ceiling, and
always asks for something. -/
theorem nextSlice_within_remaining (b : Budget) (s : Schedule)
    (hs : 0 < b.sliceGenerations ∧ 0 < b.sliceMoves ∧ 0 < b.sliceArtifacts) (hi : Inv b s) :
    match s.phase with
    | .repack r => 0 < repackSlice b r ∧ r + repackSlice b r ≤ b.repackGenerations
    | .evacuate _ m => 0 < evacuationSlice b m ∧ m + evacuationSlice b m ≤ b.evacuationMoves
    | .reclaim _ _ r bytes =>
      0 < reclaimSlice b r ∧ r + reclaimSlice b r ≤ b.passArtifacts ∧
        bytes + (b.passBytes - bytes) = b.passBytes
    | .done => True := by
  obtain ⟨_, hp⟩ := hi
  obtain ⟨h1, h2, h3⟩ := hs
  cases hph : s.phase <;> simp only [hph, PhaseInv] at hp ⊢ <;>
    simp only [repackSlice, evacuationSlice, reclaimSlice] <;> omega

theorem afterRound_inv (b : Budget) (s : Schedule) (p : Bool) (hb : PositiveBudget b)
    (hr : s.round < b.rounds) : Inv b (afterRound b s p) := by
  unfold afterRound
  split
  · exact ⟨hr, trivial⟩
  · rename_i h
    simp only [Bool.or_eq_true, Bool.not_eq_true', beq_iff_eq, not_or] at h
    exact ⟨show s.round + 1 < b.rounds by omega, hb.2.1⟩

/-- `record` keeps the invariant for every Store answer, whatever count it
reports: a phase continues only after a slice spent exactly its share and
below the ceiling, so no running total reaches past its ceiling. -/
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
    · simp only [PhaseInv]; exact hb.2.2.1
  | evacuated count ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    simp only [Recorded.next.injEq] at hr; subst hr
    refine ⟨hround, ?_⟩
    simp only [afterEvacuation]
    split
    · rename_i h; simp only [Bool.and_eq_true, decide_eq_true_eq] at h
      simp only [PhaseInv]; exact h.2
    · simp only [PhaseInv]; exact ⟨hb.2.2.2.1, hb.2.2.2.2.1, hb.2.2.2.2.2⟩
  | reclaimed count spent ending =>
    cases hph : s.phase <;> simp only [hph, reduceCtorEq] at hr
    rename_i progressed pass r bytes
    simp only [hph, PhaseInv] at hp
    cases ending with
    | budgetExhausted =>
      simp only [Recorded.next.injEq] at hr; subst hr
      simp only [afterSpentReclaim]
      by_cases hfull : (count == reclaimSlice b r && decide (r + count < b.passArtifacts) &&
          decide (bytes + spent < b.passBytes)) = true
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

/-- A full-slice Store: every pass spends exactly what its slice gave it. -/
def fullAnswer : Slice → Except Failure Outcome
  | .repack g => .ok (.repacked g .budgetExhausted)
  | .evacuate m => .ok (.evacuated m .budgetExhausted)
  | .reclaim a _ => .ok (.reclaimed a 0 .budgetExhausted)

def fullSteps (n : Nat) : List Step := List.replicate n ⟨true, true, fullAnswer⟩

def repackTotal : List Slice → Nat
  | [] => 0
  | .repack g :: rest => g + repackTotal rest
  | _ :: rest => repackTotal rest

def evacuationTotal : List Slice → Nat
  | [] => 0
  | .evacuate m :: rest => m + evacuationTotal rest
  | _ :: rest => evacuationTotal rest

def reclaimTotal : List Slice → Nat
  | [] => 0
  | .reclaim a _ :: rest => a + reclaimTotal rest
  | _ :: rest => reclaimTotal rest

/-- The monolithic ceiling of one checkpoint: the totals `ROUNDS` monolithic
rounds may request. -/
def ceiling (b : Budget) : Nat × Nat × Nat :=
  (b.rounds * b.repackGenerations, b.rounds * b.evacuationMoves,
    b.rounds * b.passes * b.passArtifacts)

def slicedTotals (b : Budget) (holds : Nat) : Nat × Nat × Nat :=
  let held := (run b start (fullSteps holds)).1
  (repackTotal held, evacuationTotal held, reclaimTotal held)

/-- No debt laundering: when every slice spends its whole share, the sliced
schedule requests exactly the monolithic ceiling (2 × 16 generations, 2 × 64
moves, 2 × 4 × 64 artifacts) over 224 holds, then ends. -/
theorem full_slices_reach_the_monolithic_ceiling :
    slicedTotals prod 300 = ceiling prod ∧ (run prod start (fullSteps 300)).1.length = 224 ∧
      (run prod start (fullSteps 300)).2 = .ended := by
  decide +kernel

/-- A pass's byte window is the monolithic one: a reclaim slice may spend
what its pass has left of `PASS_BYTES`, and a new pass starts with all of it. -/
theorem reclaim_slice_bytes_are_the_pass_window (b : Budget) (p : Bool) (round pass r bytes : Nat) :
    nextSlice b ⟨round, .reclaim p pass r bytes⟩ =
      some (.reclaim (reclaimSlice b r) (b.passBytes - bytes)) := rfl

/-! ## Stop, cancellation and failure -/

/-- A stopped request ends reclamation: no further slice is named. -/
theorem stopped_names_no_slice (b : Budget) (s : Schedule) :
    record b s .stopped = .next ⟨s.round, .done⟩ ∧ nextSlice b ⟨s.round, .done⟩ = none :=
  ⟨rfl, rfl⟩

/-- Cancellation or a busy writer at a slice boundary ends reclamation with no
further hold. -/
theorem boundary_stop_takes_no_hold (b : Budget) (s : Schedule) (step : Step) (rest : List Step)
    (h : step.live = false ∨ step.admitted = false) :
    run b s (step :: rest) = ([], .ended) := by
  simp only [run, runWith]
  cases nextSlice b s with
  | none => rfl
  | some _ => rcases h with h | h <;> simp [h]

/-- A Store answer the request stopped ends reclamation after that hold. -/
theorem stopped_answer_ends_after_one_hold (b : Budget) (s : Schedule) (slice : Slice)
    (step : Step) (rest : List Step) (hn : nextSlice b s = some slice)
    (hl : step.live = true) (ha : step.admitted = true) (hs : step.answer slice = .ok .stopped) :
    run b s (step :: rest) = ([slice], .ended) := by
  have hdone : runWith (recordWith deferrable) b ⟨s.round, .done⟩ rest = ([], .ended) := by
    cases rest <;> rfl
  simp [run, runWith, hn, hl, ha, hs, record, recordWith, hdone]

/-- `Failure::Execution` propagates from the hold that met it. -/
theorem execution_failure_propagates (b : Budget) (s : Schedule) (slice : Slice) (step : Step)
    (rest : List Step) (hn : nextSlice b s = some slice) (hl : step.live = true)
    (ha : step.admitted = true) (he : step.answer slice = .error .execution) :
    run b s (step :: rest) = ([slice], .failed .execution) := by
  simp [run, runWith, hn, hl, ha, he]

/-- A denial no later checkpoint can clear fails reclamation instead of being
deferred, and the failure leaves the loop from the hold that met it. -/
theorem fatal_denial_propagates (b : Budget) (s : Schedule) (p : Bool) (pass r bytes count spent : Nat)
    (hs : s.phase = .reclaim p pass r bytes) :
    record b s (.reclaimed count spent (.denied .fatal)) = .failed .retirement := by
  simp [record, recordWith, hs, deferrable]

theorem fatal_denial_leaves_the_loop (b : Budget) (s : Schedule) (slice : Slice) (step : Step)
    (rest : List Step) (hn : nextSlice b s = some slice) (hl : step.live = true)
    (ha : step.admitted = true) (p : Bool) (pass r bytes count spent : Nat)
    (hs : s.phase = .reclaim p pass r bytes)
    (he : step.answer slice = .ok (.reclaimed count spent (.denied .fatal))) :
    run b s (step :: rest) = ([slice], .failed .retirement) := by
  have hf := fatal_denial_propagates b s p pass r bytes count spent hs
  simp only [run] at hf ⊢
  simp [runWith, hn, hl, ha, he, hf]

/-- Every deferrable denial ends the round instead of failing. -/
theorem deferrable_denial_ends_the_round (b : Budget) (s : Schedule) (p : Bool)
    (pass r bytes count spent : Nat) (d : Denial) (hd : deferrable d = true)
    (hs : s.phase = .reclaim p pass r bytes) :
    record b s (.reclaimed count spent (.denied d)) = .next (afterRound b s p) := by
  simp [record, recordWith, hs, hd]

/-- A round that neither repacked nor evacuated is the last. -/
theorem idle_round_is_last (b : Budget) (s : Schedule) :
    (afterRound b s false).phase = .done := by
  simp [afterRound]

/-! ## Mutants -/

/-- Monolithic hold: one slice is a whole round's phase. -/
def monolithic : Budget :=
  { prod with sliceGenerations := 16, sliceMoves := 64, sliceArtifacts := 64 }

theorem mutant_monolithic_hold_exceeds_the_hold_bound :
    ∃ s slice, nextSlice monolithic s = some slice ∧ ¬ WithinHold prod slice :=
  ⟨start, .repack 16, rfl, by simp [WithinHold, prod]⟩

/-- Shrunk total: halving the round's repack ceiling. -/
def shrunk : Budget := { prod with repackGenerations := 8 }

theorem mutant_shrunk_total_misses_the_ceiling :
    slicedTotals shrunk 300 ≠ ceiling prod := by
  decide +kernel

/-- Blind deferral: every denial deferred to the next checkpoint. -/
theorem mutant_blind_deferral_swallows_fatal_denials :
    recordWith (fun _ => true) prod ⟨0, .reclaim true 0 0 0⟩ (.reclaimed 0 0 (.denied .fatal)) ≠
      .failed .retirement := by
  decide

/-! ## Vectors replayed by `schedule_reproduces_the_lean_model_vectors` -/

/-- Scripted answers, consumed in order; `.stopped` once exhausted. -/
def scripted : List Outcome → List Slice × Ending
  | outcomes =>
    let steps := outcomes.map fun o => (⟨true, true, fun _ => .ok o⟩ : Step)
    run prod start steps

/-- Idle Store: one slice per phase, one round. -/
theorem vector_idle :
    scripted [.repacked 0 .idle, .evacuated 0 .idle, .reclaimed 0 0 .drained] =
      ([.repack 1, .evacuate 1, .reclaim 8 67108864], .ended) := by decide

/-- Two full repack slices then scan exhaustion; one evacuation that leaves an
arena awaiting retirement; a reclaim slice spends its share and 1 MiB, the
next drains; the round progressed, so round two runs and ends idle. -/
theorem vector_progressing_round :
    scripted [.repacked 1 .budgetExhausted, .repacked 1 .budgetExhausted,
      .repacked 0 .budgetExhausted, .evacuated 0 .awaitingRetirement,
      .reclaimed 8 1048576 .budgetExhausted, .reclaimed 3 0 .drained,
      .repacked 0 .idle, .evacuated 0 .idle, .reclaimed 0 0 .drained] =
      ([.repack 1, .repack 1, .repack 1, .evacuate 1, .reclaim 8 67108864,
        .reclaim 8 66060288, .repack 1, .evacuate 1, .reclaim 8 67108864], .ended) := by decide

/-- A partial reclaim slice (an artifact past the pass's byte window) starts
the next pass with a fresh window; a fatal denial then fails. -/
theorem vector_fatal_after_new_pass :
    scripted [.repacked 0 .idle, .evacuated 0 .idle,
      .reclaimed 2 67000000 .budgetExhausted, .reclaimed 0 0 (.denied .fatal)] =
      ([.repack 1, .evacuate 1, .reclaim 8 67108864, .reclaim 8 67108864],
        .failed .retirement) := by decide

/-- A stop mid-evacuation ends reclamation after that hold. -/
theorem vector_stopped_mid_round :
    scripted [.repacked 1 .budgetExhausted, .repacked 0 .refused, .evacuated 1 .budgetExhausted,
      .stopped, .reclaimed 0 0 .drained] =
      ([.repack 1, .repack 1, .evacuate 1, .evacuate 1], .ended) := by decide

end ReclaimSliceBounds
