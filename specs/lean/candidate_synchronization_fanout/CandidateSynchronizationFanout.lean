/-
The candidate synchronizations of one root publication run on several
workers, and the publication replaces its catalog only after every one of
them completed.

Mirrors (worth-store)
  record_serving/publication/director/candidate_synchronization.rs
                                  `take_in_canonical_order` (worker loop) -> `Step`
                                  `every_effect_completed`, `every_taken_and` -> `replacesCatalog`
                                  `candidate_synchronization_workers`  -> `workerCount`
                                  `fan_out` (every worker joins)        -> `Joined`
  record_serving/publication/director/committed_publication.rs
                                  `publish_taken_chain` finish, `synchronize_touched_artifacts`
                                                                       -> `replacesCatalog`
  record_serving/publication/director/root_candidate_execution.rs
                                  `synchronize_root_publication_candidate`
                                                                       -> `untaken_follows_a_failure`
  worth-store-physical-backend  filesystem_media/admission.rs
                                  `orders_operations_exactly`          -> `workerCount` input

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/candidate_synchronization.rs:32-170 sha256:50ca2dafe9413c1d7080bca05b192aeb8e9730f681e7e445305e7767f1a9b2a6
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/committed_publication.rs:260-278 sha256:38847688b686232a8dd3fa2270930b452e0de52f971814848916ff50b1e42347
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/committed_publication.rs:358-380 sha256:786c5f6e4871c468da05918394078b27286ecd9272559fcc04cbbcc638233d0f
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_candidate_execution.rs:131-170 sha256:bf5901c43ef7fc3287061034801958a6b570748725ddc3ac70cc8a473fe01f97
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/admission.rs:56-61 sha256:e9833fc63fbb13cc80e5784f6b3db9b79835d5754191e2727965423af3e0beb8

Model.

* Artifacts are the canonical indices `0 .. n`; `fate i` is the settled fate
  the root work of artifact `i` reaches (`completed`, or a denied or
  indeterminate synchronization). Only `completed` synchronizes.
* Every worker runs the same loop over two shared atomics, `next` and
  `stopped`, in three separately interleaved steps: read `stopped` (`load`),
  `fetch_add` the next index (`fetch`), and settle the taken work, publishing
  `stopped` on a failure (`finish`). Any interleaving of any number of
  workers is a `Reach`able state; a helper thread that fails to spawn is a
  smaller worker count, which every theorem below admits.
* `Joined`: every worker has left its loop, which `fan_out` waits for before
  the caller reads a result.
* `replacesCatalog`: the caller replaces the catalog only when every slot
  holds a completed synchronization (`every_effect_completed`). Indices are
  unique (`fetch_add`), so each slot holds the only result for its index;
  `fate_of` makes every recorded result for an index agree anyway.

Proved.

* `catalog_replaced_only_if_every_artifact_synchronized`: in every reachable
  state, a catalog replacement implies that every artifact was taken and
  synchronized.
* `failed_synchronization_never_replaces`,
  `denied_or_indeterminate_never_replaces`, `stopped_never_replaces`: one
  denied or indeterminate synchronization, taken or not, refuses the
  replacement (fail closed).
* `every_synchronized_replaces`: once joined, a publication whose
  synchronizations all complete replaces its catalog; workers never stop
  early without a failure.
* `joined_taken_prefix`, `untaken_follows_a_failure`: the taken artifacts are
  a canonical prefix, and an untaken artifact follows a recorded failure, so
  `synchronize_root_publication_candidate` meets that failure first in
  canonical order and never reads an untaken slot.
* `serial_prefix_always_taken`, `single_worker_is_serial_loop`: every worker
  count takes at least what the serial loop took; one worker takes exactly
  what it took (`serialLoop`, the `?`-loop of `8858806a1c`).
* `ordered_media_runs_one_worker`, `worker_count_pos`,
  `worker_count_le_max`: media whose fault rules key the exact operation
  sequence keep the serial loop; otherwise at most 16 workers.
* `fanout_span_le_serial`, `fanout_span_below_serial`,
  `one_worker_span_is_serial`, `vector_*`: with a flush of cost `c` per
  artifact and flushes of distinct files overlapping, `n` artifacts on `W`
  workers take `⌈n/W⌉·c` instead of `n·c`.
-/

namespace CandidateSynchronizationFanout

/-- Settled fate of one candidate synchronization. -/
inductive Fate where
  | completed
  | denied
  | indeterminate
  deriving DecidableEq, Repr

def Fate.synchronized : Fate → Bool
  | .completed => true
  | _ => false

/-- Where one worker is in its take loop. -/
inductive Phase where
  /-- About to read `stopped`. -/
  | idle
  /-- Read `stopped = false`; about to `fetch_add`. -/
  | checked
  /-- Executing the root work of one taken index. -/
  | running (index : Nat)
  /-- Left the loop. -/
  | done
  deriving DecidableEq, Repr

structure State where
  next : Nat
  stopped : Bool
  phase : Nat → Phase
  /-- Settled `(index, fate)` pairs every worker recorded. -/
  results : List (Nat × Fate)

def setPhase (phase : Nat → Phase) (w : Nat) (p : Phase) : Nat → Phase :=
  fun v => if v = w then p else phase v

def init : State := ⟨0, false, fun _ => .idle, []⟩

inductive Step (n workers : Nat) (fate : Nat → Fate) : State → State → Prop
  | load (s : State) (w : Nat) (hw : w < workers) (h : s.phase w = .idle) :
      Step n workers fate s
        { s with phase := setPhase s.phase w (if s.stopped then .done else .checked) }
  | fetch (s : State) (w : Nat) (hw : w < workers) (h : s.phase w = .checked) :
      Step n workers fate s
        { s with next := s.next + 1,
                 phase := setPhase s.phase w (if s.next < n then .running s.next else .done) }
  | finish (s : State) (w i : Nat) (hw : w < workers) (h : s.phase w = .running i) :
      Step n workers fate s
        { s with stopped := s.stopped || !(fate i).synchronized,
                 phase := setPhase s.phase w .idle,
                 results := (i, fate i) :: s.results }

inductive Reach (n workers : Nat) (fate : Nat → Fate) : State → Prop
  | init : Reach n workers fate init
  | step {s t : State} : Reach n workers fate s → Step n workers fate s t →
      Reach n workers fate t

/-- Every worker has left its loop. -/
def Joined (workers : Nat) (s : State) : Prop := ∀ w, w < workers → s.phase w = .done

def Taken (s : State) (i : Nat) : Prop := ∃ r ∈ s.results, r.1 = i

/-- `every_effect_completed`: every slot holds a completed synchronization. -/
def replacesCatalog (n : Nat) (results : List (Nat × Fate)) : Bool :=
  (List.range n).all fun i => results.any fun r => r.1 == i && r.2.synchronized

structure Inv (n workers : Nat) (fate : Nat → Fate) (s : State) : Prop where
  stopped_iff : s.stopped = s.results.any (fun r => !r.2.synchronized)
  fate_of : ∀ r ∈ s.results, r.2 = fate r.1
  taken_lt : ∀ r ∈ s.results, r.1 < s.next ∧ r.1 < n
  running_lt : ∀ w i, s.phase w = .running i → w < workers ∧ i < s.next ∧ i < n
  covered : ∀ i, i < s.next → i < n → Taken s i ∨ ∃ w, s.phase w = .running i
  done_why : ∀ w, s.phase w = .done → w < workers ∧ (s.stopped = true ∨ n < s.next)

theorem inv_init (n workers : Nat) (fate : Nat → Fate) : Inv n workers fate init where
  stopped_iff := rfl
  fate_of := by simp [init]
  taken_lt := by simp [init]
  running_lt := by simp [init]
  covered := by simp [init]
  done_why := by simp [init]

theorem inv_step {n workers : Nat} {fate : Nat → Fate} {s t : State}
    (I : Inv n workers fate s) (hstep : Step n workers fate s t) : Inv n workers fate t := by
  cases hstep with
  | load w hw h =>
    refine ⟨I.stopped_iff, I.fate_of, I.taken_lt, ?_, ?_, ?_⟩
    · intro v i hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw; cases hs : s.stopped <;> simp [hs] at hv
      · simp only [hvw, ite_false] at hv; exact I.running_lt v i hv
    · intro i hi hn
      rcases I.covered i hi hn with hT | ⟨v, hv⟩
      · exact Or.inl hT
      · have hvw : v ≠ w := by intro e; subst e; rw [h] at hv; cases hv
        exact Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩
    · intro v hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw
        cases hs : s.stopped
        · simp [hs] at hv
        · exact ⟨hw, Or.inl rfl⟩
      · simp only [hvw, ite_false] at hv; exact I.done_why v hv
  | fetch w hw h =>
    refine ⟨I.stopped_iff, I.fate_of, ?_, ?_, ?_, ?_⟩
    · intro r hr
      have := I.taken_lt r hr
      exact ⟨by simp; omega, this.2⟩
    · intro v i hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw
        by_cases hn : s.next < n
        · simp only [hn, ite_true, Phase.running.injEq] at hv
          subst hv; exact ⟨hw, by simp, hn⟩
        · simp [hn] at hv
      · simp only [hvw, ite_false] at hv
        have := I.running_lt v i hv
        exact ⟨this.1, by simp; omega, this.2.2⟩
    · intro i hi hn
      by_cases hlt : i < s.next
      · rcases I.covered i hlt hn with hT | ⟨v, hv⟩
        · exact Or.inl hT
        · have hvw : v ≠ w := by intro e; subst e; rw [h] at hv; cases hv
          exact Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩
      · have hi' : i = s.next := by simp at hi; omega
        subst hi'
        exact Or.inr ⟨w, by simp [setPhase, hn]⟩
    · intro v hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw
        by_cases hn : s.next < n
        · simp [hn] at hv
        · exact ⟨hw, Or.inr (by simp; omega)⟩
      · simp only [hvw, ite_false] at hv
        rcases I.done_why v hv with ⟨hv', hs | hs⟩
        · exact ⟨hv', Or.inl hs⟩
        · exact ⟨hv', Or.inr (by simp; omega)⟩
  | finish w i hw h =>
    have hi := I.running_lt w i h
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · simp [List.any_cons, I.stopped_iff, Bool.or_comm]
    · intro r hr
      simp only [List.mem_cons] at hr
      rcases hr with rfl | hr
      · rfl
      · exact I.fate_of r hr
    · intro r hr
      simp only [List.mem_cons] at hr
      rcases hr with rfl | hr
      · exact ⟨hi.2.1, hi.2.2⟩
      · exact I.taken_lt r hr
    · intro v j hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw; simp at hv
      · simp only [hvw, ite_false] at hv; exact I.running_lt v j hv
    · intro j hj hn
      rcases I.covered j hj hn with ⟨r, hr, hrj⟩ | ⟨v, hv⟩
      · exact Or.inl ⟨r, List.mem_cons_of_mem _ hr, hrj⟩
      · by_cases hvw : v = w
        · subst hvw
          rw [h] at hv
          cases hv
          exact Or.inl ⟨_, List.mem_cons_self, rfl⟩
        · exact Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩
    · intro v hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw; simp at hv
      · simp only [hvw, ite_false] at hv
        rcases I.done_why v hv with ⟨hv', hs | hs⟩
        · exact ⟨hv', Or.inl (by simp [hs])⟩
        · exact ⟨hv', Or.inr hs⟩

theorem reach_inv {n workers : Nat} {fate : Nat → Fate} {s : State}
    (h : Reach n workers fate s) : Inv n workers fate s := by
  induction h with
  | init => exact inv_init n workers fate
  | step _ hstep ih => exact inv_step ih hstep

/-! ## The catalog is replaced only after every synchronization completed -/

theorem catalog_replaced_only_if_every_artifact_synchronized {n workers : Nat}
    {fate : Nat → Fate} {s : State} (hr : Reach n workers fate s)
    (h : replacesCatalog n s.results = true) :
    ∀ i, i < n → Taken s i ∧ (fate i).synchronized = true := by
  have I := reach_inv hr
  intro i hi
  simp only [replacesCatalog, List.all_eq_true, List.mem_range, List.any_eq_true,
    Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨r, hr, hri, hsync⟩ := h i hi
  refine ⟨⟨r, hr, hri⟩, ?_⟩
  rw [← hri, ← I.fate_of r hr]
  exact hsync

theorem failed_synchronization_never_replaces {n workers : Nat} {fate : Nat → Fate}
    {s : State} (hr : Reach n workers fate s) {i : Nat} (hi : i < n)
    (hf : (fate i).synchronized = false) : replacesCatalog n s.results = false := by
  cases h : replacesCatalog n s.results
  · rfl
  · have := (catalog_replaced_only_if_every_artifact_synchronized hr h i hi).2
    rw [hf] at this
    cases this

theorem denied_or_indeterminate_never_replaces {n workers : Nat} {fate : Nat → Fate}
    {s : State} (hr : Reach n workers fate s) {i : Nat} (hi : i < n)
    (hf : fate i = .denied ∨ fate i = .indeterminate) :
    replacesCatalog n s.results = false :=
  failed_synchronization_never_replaces hr hi (by rcases hf with hf | hf <;> simp [hf, Fate.synchronized])

theorem stopped_never_replaces {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hs : s.stopped = true) :
    replacesCatalog n s.results = false := by
  have I := reach_inv hr
  rw [I.stopped_iff, List.any_eq_true] at hs
  obtain ⟨r, hmem, hfail⟩ := hs
  have hfate := I.fate_of r hmem
  refine failed_synchronization_never_replaces hr (I.taken_lt r hmem).2 ?_
  rw [← hfate]
  simpa using hfail

/-! ## Joined workers -/

theorem joined_covered {n workers : Nat} {fate : Nat → Fate} {s : State}
    (I : Inv n workers fate s) (hj : Joined workers s) {i : Nat} (hi : i < s.next)
    (hn : i < n) : Taken s i := by
  rcases I.covered i hi hn with hT | ⟨v, hv⟩
  · exact hT
  · have hd := hj v (I.running_lt v i hv).1
    rw [hd] at hv
    cases hv

theorem joined_unstopped_takes_all {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hw : 0 < workers) (hj : Joined workers s)
    (hs : s.stopped = false) : ∀ i, i < n → Taken s i := by
  have I := reach_inv hr
  intro i hi
  rcases (I.done_why 0 (hj 0 hw)).2 with h | h
  · rw [hs] at h; cases h
  · exact joined_covered I hj (by omega) hi

theorem every_synchronized_replaces {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hw : 0 < workers) (hj : Joined workers s)
    (hall : ∀ i, i < n → (fate i).synchronized = true) :
    replacesCatalog n s.results = true := by
  have I := reach_inv hr
  have hs : s.stopped = false := by
    rw [I.stopped_iff]
    cases h : s.results.any (fun r => !r.2.synchronized)
    · rfl
    · rw [List.any_eq_true] at h
      obtain ⟨r, hmem, hfail⟩ := h
      rw [I.fate_of r hmem, hall r.1 (I.taken_lt r hmem).2] at hfail
      cases hfail
  simp only [replacesCatalog, List.all_eq_true, List.mem_range, List.any_eq_true,
    Bool.and_eq_true, beq_iff_eq]
  intro i hi
  obtain ⟨r, hmem, hri⟩ := joined_unstopped_takes_all hr hw hj hs i hi
  refine ⟨r, hmem, hri, ?_⟩
  rw [I.fate_of r hmem, hri]
  exact hall i hi

theorem joined_taken_prefix {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hj : Joined workers s) {i j : Nat} (hi : Taken s i)
    (hji : j < i) : Taken s j := by
  have I := reach_inv hr
  obtain ⟨r, hmem, rfl⟩ := hi
  have := I.taken_lt r hmem
  exact joined_covered I hj (by omega) (by omega)

/-- An artifact no worker took follows a recorded failure in canonical
    order: the canonical walk over the results meets that failure first. -/
theorem untaken_follows_a_failure {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hw : 0 < workers) (hj : Joined workers s) {i : Nat}
    (hi : i < n) (hu : ¬ Taken s i) :
    ∃ r ∈ s.results, r.1 < i ∧ (fate r.1).synchronized = false := by
  have I := reach_inv hr
  cases hs : s.stopped
  · exact absurd (joined_unstopped_takes_all hr hw hj hs i hi) hu
  · rw [I.stopped_iff, List.any_eq_true] at hs
    obtain ⟨r, hmem, hfail⟩ := hs
    have hnext : s.next ≤ i := by
      false_or_by_contra
      exact hu (joined_covered I hj (by omega) hi)
    refine ⟨r, hmem, by have := I.taken_lt r hmem; omega, ?_⟩
    rw [← I.fate_of r hmem]
    simpa using hfail

/-! ## Relation to the serial loop -/

/-- `8858806a1c`: `for artifact in touched { execute(artifact)?; }`. -/
def serialLoop (fate : Nat → Fate) : Nat → Nat → List (Nat × Fate)
  | _, 0 => []
  | i, k + 1 => (i, fate i) :: if (fate i).synchronized then serialLoop fate (i + 1) k else []

theorem serial_mem (fate : Nat → Fate) : ∀ (k s i : Nat),
    (∃ f, (i, f) ∈ serialLoop fate s k) ↔
      s ≤ i ∧ i < s + k ∧ ∀ j, s ≤ j → j < i → (fate j).synchronized = true
  | 0, s, i => by
    constructor
    · rintro ⟨f, hf⟩; simp [serialLoop] at hf
    · rintro ⟨h1, h2, -⟩; omega
  | k + 1, s, i => by
    have ih := serial_mem fate k (s + 1) i
    constructor
    · rintro ⟨f, hf⟩
      simp only [serialLoop, List.mem_cons, Prod.mk.injEq] at hf
      rcases hf with ⟨rfl, -⟩ | hf
      · exact ⟨Nat.le_refl _, by omega, fun j h1 h2 => absurd h2 (by omega)⟩
      · cases hs : (fate s).synchronized
        · simp [hs] at hf
        · simp only [hs, ite_true] at hf
          obtain ⟨h1, h2, h3⟩ := ih.1 ⟨f, hf⟩
          refine ⟨by omega, by omega, fun j hj1 hj2 => ?_⟩
          by_cases hj : j = s
          · subst hj; exact hs
          · exact h3 j (by omega) hj2
    · rintro ⟨h1, h2, h3⟩
      by_cases hi : i = s
      · subst hi; exact ⟨fate i, by simp [serialLoop]⟩
      · have hs : (fate s).synchronized = true := h3 s (Nat.le_refl _) (by omega)
        obtain ⟨f, hf⟩ := ih.2 ⟨by omega, by omega, fun j hj1 hj2 => h3 j (by omega) hj2⟩
        exact ⟨f, by simp [serialLoop, hs, hf]⟩

/-- Every worker count takes at least every artifact the serial loop took. -/
theorem serial_prefix_always_taken {n workers : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n workers fate s) (hw : 0 < workers) (hj : Joined workers s) {i : Nat}
    (hi : i < n) (hprev : ∀ j, j < i → (fate j).synchronized = true) : Taken s i := by
  false_or_by_contra
  rename_i hu
  obtain ⟨r, -, hlt, hfail⟩ := untaken_follows_a_failure hr hw hj hi hu
  rw [hprev r.1 hlt] at hfail
  cases hfail

structure SoleInv (s : State) : Prop where
  stopped_idle : s.stopped = true → s.phase 0 = .idle ∨ s.phase 0 = .done
  running_above : ∀ i, s.phase 0 = .running i → ∀ r ∈ s.results, r.1 < i
  failure_last : ∀ r ∈ s.results, r.2.synchronized = false → ∀ q ∈ s.results, q.1 ≤ r.1

theorem reach_sole {n : Nat} {fate : Nat → Fate} {s : State} (h : Reach n 1 fate s) :
    SoleInv s := by
  induction h with
  | init => exact ⟨by simp [init], by simp [init], by simp [init]⟩
  | @step s t hr hstep ih =>
    have I := reach_inv hr
    cases hstep with
    | load w hw h =>
      have hw0 : w = 0 := by omega
      subst hw0
      refine ⟨?_, ?_, ih.failure_last⟩
      · intro hs; simp at hs; simp [setPhase, hs]
      · intro i hi; cases hs : s.stopped <;> simp [setPhase, hs] at hi
    | fetch w hw h =>
      have hw0 : w = 0 := by omega
      subst hw0
      refine ⟨?_, ?_, ih.failure_last⟩
      · intro hs
        rcases ih.stopped_idle hs with h' | h' <;> rw [h] at h' <;> cases h'
      · intro i hi r hr'
        simp only [setPhase, ite_true] at hi
        by_cases hn : s.next < n
        · simp only [hn, ite_true, Phase.running.injEq] at hi
          subst hi; exact (I.taken_lt r hr').1
        · simp [hn] at hi
    | finish w i hw h =>
      have hw0 : w = 0 := by omega
      subst hw0
      refine ⟨fun _ => Or.inl (by simp [setPhase]), fun j hj => by simp [setPhase] at hj, ?_⟩
      intro r hr' hfail q hq
      simp only [List.mem_cons] at hr' hq
      rcases hr' with rfl | hr'
      · rcases hq with rfl | hq
        · exact Nat.le_refl _
        · exact Nat.le_of_lt (ih.running_above i h q hq)
      · have hs : s.stopped = true := by
          rw [I.stopped_iff, List.any_eq_true]
          exact ⟨r, hr', by simp [hfail]⟩
        rcases ih.stopped_idle hs with h' | h' <;> rw [h] at h' <;> cases h'

/-- One worker takes exactly the artifacts the serial loop took. -/
theorem single_worker_takes_serial_prefix {n : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n 1 fate s) (hj : Joined 1 s) (i : Nat) :
    Taken s i ↔ i < n ∧ ∀ j, j < i → (fate j).synchronized = true := by
  have I := reach_inv hr
  have J := reach_sole hr
  constructor
  · intro hT
    obtain ⟨r, hmem, rfl⟩ := hT
    refine ⟨(I.taken_lt r hmem).2, fun j hj' => ?_⟩
    obtain ⟨q, hq, rfl⟩ := joined_taken_prefix hr hj ⟨r, hmem, rfl⟩ hj'
    cases hs : (fate q.1).synchronized
    · have hfail : q.2.synchronized = false := by rw [I.fate_of q hq]; exact hs
      have := J.failure_last q hq hfail r hmem
      omega
    · rfl
  · rintro ⟨hi, hprev⟩
    exact serial_prefix_always_taken hr (by decide) hj hi hprev

theorem single_worker_is_serial_loop {n : Nat} {fate : Nat → Fate} {s : State}
    (hr : Reach n 1 fate s) (hj : Joined 1 s) (i : Nat) :
    Taken s i ↔ ∃ f, (i, f) ∈ serialLoop fate 0 n := by
  rw [single_worker_takes_serial_prefix hr hj, serial_mem]
  constructor
  · rintro ⟨hi, hprev⟩; exact ⟨Nat.zero_le _, by omega, fun j _ hj => hprev j hj⟩
  · rintro ⟨-, hi, hprev⟩; exact ⟨by omega, fun j hj => hprev j (Nat.zero_le _) hj⟩

/-! ## Worker count -/

def maxWorkers : Nat := 16

/-- `candidate_synchronization_workers`, with `0 | 1 => work()` running one
    worker on the calling thread. -/
def workerCount (ordersExactly : Bool) (artifacts : Nat) : Nat :=
  if ordersExactly then 1 else max 1 (min artifacts maxWorkers)

theorem ordered_media_runs_one_worker (artifacts : Nat) :
    workerCount true artifacts = 1 := rfl

theorem worker_count_pos (ordersExactly : Bool) (artifacts : Nat) :
    0 < workerCount ordersExactly artifacts := by
  cases ordersExactly <;> simp [workerCount] <;> omega

theorem worker_count_le_max (ordersExactly : Bool) (artifacts : Nat) :
    workerCount ordersExactly artifacts ≤ maxWorkers := by
  cases ordersExactly <;> simp [workerCount, maxWorkers] <;> omega

/-! ## Span -/

/-- One flush of cost `flush` after another. -/
def serialSpan (artifacts flush : Nat) : Nat := artifacts * flush

/-- `⌈artifacts / workers⌉` rounds of overlapping flushes. -/
def fanoutSpan (workers artifacts flush : Nat) : Nat :=
  (artifacts + workers - 1) / workers * flush

theorem one_worker_span_is_serial (artifacts flush : Nat) :
    fanoutSpan 1 artifacts flush = serialSpan artifacts flush := by
  simp [fanoutSpan, serialSpan]

theorem fanout_span_le_serial {workers : Nat} (hw : 0 < workers) (artifacts flush : Nat) :
    fanoutSpan workers artifacts flush ≤ serialSpan artifacts flush := by
  unfold fanoutSpan serialSpan
  apply Nat.mul_le_mul_right
  obtain ⟨w, rfl⟩ : ∃ w, workers = w + 1 := ⟨workers - 1, by omega⟩
  cases artifacts with
  | zero => exact Nat.le_of_eq (Nat.div_eq_of_lt (by omega))
  | succ a =>
    apply Nat.div_le_of_le_mul
    have h1 : w * 1 ≤ w * (a + 1) := Nat.mul_le_mul_left _ (by omega)
    have h2 : (w + 1) * (a + 1) = w * (a + 1) + (a + 1) := Nat.succ_mul _ _
    omega

theorem fanout_span_below_serial {workers artifacts flush : Nat} (hw : 2 ≤ workers)
    (ha : 2 ≤ artifacts) (hc : 0 < flush) :
    fanoutSpan workers artifacts flush < serialSpan artifacts flush := by
  unfold fanoutSpan serialSpan
  have hq : (artifacts + workers - 1) / workers < artifacts := by
    apply Nat.div_lt_of_lt_mul
    obtain ⟨w, rfl⟩ : ∃ w, workers = w + 1 := ⟨workers - 1, by omega⟩
    have h1 : 2 * w ≤ artifacts * w := Nat.mul_le_mul_right _ ha
    have h2 : (w + 1) * artifacts = artifacts * w + artifacts := by
      rw [Nat.succ_mul, Nat.mul_comm]
    omega
  obtain ⟨d, hd⟩ : ∃ d, artifacts = (artifacts + workers - 1) / workers + 1 + d :=
    ⟨artifacts - (artifacts + workers - 1) / workers - 1, by omega⟩
  generalize (artifacts + workers - 1) / workers = q at hd ⊢
  rw [hd, Nat.add_mul, Nat.add_mul, Nat.one_mul]
  omega

/-- The measured median publication: 20 artifacts at a 2.49 ms flush. -/
theorem vector_median_publication :
    serialSpan 20 2490 = 49800 ∧ fanoutSpan (workerCount false 20) 20 2490 = 4980 := by
  decide

/-- The measured largest publication: 57 artifacts. -/
theorem vector_largest_publication :
    serialSpan 57 2490 = 141930 ∧ fanoutSpan (workerCount false 57) 57 2490 = 9960 := by
  decide

/-- Under a fault schedule the span is the serial one. -/
theorem vector_ordered_media_is_serial :
    fanoutSpan (workerCount true 20) 20 2490 = serialSpan 20 2490 := by
  decide

end CandidateSynchronizationFanout
