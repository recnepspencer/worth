/-
The candidate synchronizations of one root publication run on several
workers, and the publication replaces its catalog only after every one of
them completed.

Mirrors (worth-store)
  record_serving/publication/director/candidate_synchronization.rs
                                  `take_in_canonical_order` (worker loop + serial drain)
                                                                       -> `Step`, `DeferStep`, `serialDrain`
                                  `every_effect_completed`, `every_taken_and` -> `replacesCatalog`
                                  `candidate_synchronization_workers`, `capacity_worker_bound`
                                                                       -> `boundedWorkerCount`
                                  `fan_out` (every worker joins)        -> `Joined`
  record_serving/publication/director/committed_publication.rs
                                  `publish_taken_chain` finish, `synchronize_touched_artifacts`
                                                                       -> `replacesCatalog`
  record_serving/publication/director/root_candidate_execution.rs
                                  `synchronize_root_publication_candidate`
                                                                       -> `untaken_follows_a_failure`,
                                                                          `deferred_untaken_follows_a_failure`
  worth-store-physical-backend  filesystem_media/qualified.rs
                                  `orders_operations_exactly`          -> `boundedWorkerCount` input

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/candidate_synchronization.rs:33-274 sha256:5d27d15332c597c11d346145aca029e7c22648d66642eac50c47f720bb9b78b2
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication.rs:182-200 sha256:38847688b686232a8dd3fa2270930b452e0de52f971814848916ff50b1e42347
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/committed_publication/frame_writes.rs:151-173 sha256:64dca5fe95ab703c5f44f3cf82bf3ccf58b5290d33f41d78a6a42194652c8d23
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/root_state/root_candidate_execution.rs:131-170 sha256:bf5901c43ef7fc3287061034801958a6b570748725ddc3ac70cc8a473fe01f97
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-backend/src/filesystem_media/qualified.rs:85-90 sha256:51630cddef4cc4ecae02bf7aca1f1fe0c6e13335de8a964dd4fd794d802e2b57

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

/-! ## Capacity-bounded worker count (`capacity_worker_bound`) -/

/-- `capacity_worker_bound`: clamps fan-out to configured work capacity,
    keeping `QUEUE_PROGRESS_HEADROOM = 1` command free when `commands > 1`. -/
def capacityBound (commands permits members totalBytes semanticBytes : Nat) : Nat :=
  let queueSlots := if commands > 1 then commands - 1 else 1
  let byteSlots := totalBytes / max 1 semanticBytes
  let raw := min (min (min queueSlots permits) members) byteSlots
  min maxWorkers (max 1 raw)

/-- `candidate_synchronization_workers`, with `0 | 1` running one worker on
    the calling thread. -/
def boundedWorkerCount (ordersExactly : Bool)
    (artifacts commands permits members totalBytes semanticBytes : Nat) : Nat :=
  if ordersExactly then 1
  else max 1 (min artifacts (capacityBound commands permits members totalBytes semanticBytes))

theorem ordered_media_bounded_runs_one_worker
    (artifacts commands permits members totalBytes semanticBytes : Nat) :
    boundedWorkerCount true artifacts commands permits members totalBytes semanticBytes = 1 := rfl

theorem bounded_worker_count_pos (ordersExactly : Bool)
    (artifacts commands permits members totalBytes semanticBytes : Nat) :
    0 < boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes := by
  cases ordersExactly <;> simp [boundedWorkerCount] <;> omega

theorem bounded_worker_count_le_max (ordersExactly : Bool)
    (artifacts commands permits members totalBytes semanticBytes : Nat) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes ≤
      maxWorkers := by
  cases ordersExactly <;> simp [boundedWorkerCount, capacityBound, maxWorkers] <;> omega

theorem bounded_worker_count_le_queue_headroom (ordersExactly : Bool)
    {artifacts commands permits members totalBytes semanticBytes : Nat} (hc : 1 < commands) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes ≤
      commands - 1 := by
  cases ordersExactly
  · simp [boundedWorkerCount, capacityBound, maxWorkers, hc]; omega
  · simp [boundedWorkerCount]; omega

theorem bounded_worker_count_eq_one_when_commands_le_two (ordersExactly : Bool)
    {artifacts commands permits members totalBytes semanticBytes : Nat} (hc : commands ≤ 2) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes =
      1 := by
  cases ordersExactly
  · by_cases h1 : 1 < commands <;> simp [boundedWorkerCount, capacityBound, maxWorkers, h1] <;> omega
  · rfl

theorem bounded_worker_count_le_permits (ordersExactly : Bool)
    {artifacts commands permits members totalBytes semanticBytes : Nat} (hp : 0 < permits) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes ≤
      permits := by
  cases ordersExactly
  · simp [boundedWorkerCount, capacityBound, maxWorkers]; omega
  · simp [boundedWorkerCount]; omega

theorem bounded_worker_count_le_members (ordersExactly : Bool)
    {artifacts commands permits members totalBytes semanticBytes : Nat} (hm : 0 < members) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes ≤
      members := by
  cases ordersExactly
  · simp [boundedWorkerCount, capacityBound, maxWorkers]; omega
  · simp [boundedWorkerCount]; omega

theorem bounded_worker_count_le_bytes (ordersExactly : Bool)
    {artifacts commands permits members totalBytes semanticBytes : Nat}
    (hs : 0 < semanticBytes) (hb : semanticBytes ≤ totalBytes) :
    boundedWorkerCount ordersExactly artifacts commands permits members totalBytes semanticBytes ≤
      totalBytes / semanticBytes := by
  have hdiv : 1 ≤ totalBytes / semanticBytes := by
    have := Nat.div_le_div_right (c := semanticBytes) hb
    simpa [Nat.div_self hs] using this
  have hmax : max 1 semanticBytes = semanticBytes := by omega
  cases ordersExactly
  · simp [boundedWorkerCount, capacityBound, maxWorkers, hmax]; omega
  · simp [boundedWorkerCount]; omega

/-- Mutant kill: the old unbounded `workerCount` oversubscribes a bounded
    `commands = 2` work queue (where `QUEUE_PROGRESS_HEADROOM = 1` leaves only
    1 foreground slot), whereas `boundedWorkerCount` stays within headroom. -/
theorem unbounded_workers_oversubscribe_bounded_capacity :
    workerCount false 6 > 2 - 1 ∧
      boundedWorkerCount false 6 2 2 2 (2 * 1048576) 256 ≤ 2 - 1 := by
  decide

/-! ## Helper pre-effect deferral and serial drain -/

structure DeferState where
  next : Nat
  stopped : Bool
  phase : Nat → Phase
  results : List (Nat × Fate)
  deferred : List Nat

def deferInit : DeferState := ⟨0, false, fun _ => .idle, [], []⟩

/-- Concurrent take loop with pre-effect helper deferral (`can_defer`).
    A worker running `i` may either settle `i` (`finish`) or retreat from a
    pre-effect deferral (`defer`), recording `i` in `deferred` and
    exiting the parallel phase without setting `stopped`. -/
inductive DeferStep (n workers : Nat) (fate : Nat → Fate) : DeferState → DeferState → Prop
  | load (s : DeferState) (w : Nat) (hw : w < workers) (h : s.phase w = .idle) :
      DeferStep n workers fate s
        { s with phase := setPhase s.phase w (if s.stopped then .done else .checked) }
  | fetch (s : DeferState) (w : Nat) (hw : w < workers) (h : s.phase w = .checked) :
      DeferStep n workers fate s
        { s with next := s.next + 1,
                 phase := setPhase s.phase w (if s.next < n then .running s.next else .done) }
  | finish (s : DeferState) (w i : Nat) (hw : w < workers) (h : s.phase w = .running i) :
      DeferStep n workers fate s
        { s with stopped := s.stopped || !(fate i).synchronized,
                 phase := setPhase s.phase w .idle,
                 results := (i, fate i) :: s.results }
  | defer (s : DeferState) (w i : Nat) (hw : w < workers) (h : s.phase w = .running i) :
      DeferStep n workers fate s
        { s with phase := setPhase s.phase w .done,
                 deferred := i :: s.deferred }

inductive DeferReach (n workers : Nat) (fate : Nat → Fate) : DeferState → Prop
  | init : DeferReach n workers fate deferInit
  | step {s t : DeferState} : DeferReach n workers fate s → DeferStep n workers fate s t →
      DeferReach n workers fate t

def DeferJoined (workers : Nat) (s : DeferState) : Prop :=
  ∀ w, w < workers → s.phase w = .done

/-- Insertion sort used to model `deferred_entries.sort_unstable_by_key`. -/
def insertSorted (x : Nat) : List Nat → List Nat
  | [] => [x]
  | y :: ys => if x ≤ y then x :: y :: ys else y :: insertSorted x ys

def sortNat : List Nat → List Nat
  | [] => []
  | x :: xs => insertSorted x (sortNat xs)

theorem mem_insertSorted (x a : Nat) (l : List Nat) :
    a ∈ insertSorted x l ↔ a = x ∨ a ∈ l := by
  induction l with
  | nil => simp [insertSorted]
  | cons y ys ih =>
    simp only [insertSorted]
    split
    · simp [List.mem_cons]
    · simp only [List.mem_cons, ih]
      exact ⟨fun h => by rcases h with h | h | h <;> simp [h],
        fun h => by rcases h with h | h | h <;> simp [h]⟩

theorem mem_sortNat (a : Nat) (l : List Nat) : a ∈ sortNat l ↔ a ∈ l := by
  induction l with
  | nil => simp [sortNat]
  | cons x xs ih => simp [sortNat, mem_insertSorted, ih]

def IsSorted : List Nat → Prop
  | [] => True
  | x :: xs => (∀ y ∈ xs, x ≤ y) ∧ IsSorted xs

theorem isSorted_insertSorted {x : Nat} {l : List Nat} (hl : IsSorted l) :
    IsSorted (insertSorted x l) := by
  induction l with
  | nil => simp [insertSorted, IsSorted]
  | cons y ys ih =>
    simp only [insertSorted]
    split
    · rename_i hxy
      refine ⟨?_, hl⟩
      intro z hz
      simp only [List.mem_cons] at hz
      rcases hz with rfl | hz
      · exact hxy
      · exact Nat.le_trans hxy (hl.1 z hz)
    · rename_i hxy
      refine ⟨?_, ih hl.2⟩
      intro z hz
      rw [mem_insertSorted] at hz
      rcases hz with rfl | hz
      · omega
      · exact hl.1 z hz

theorem isSorted_sortNat (l : List Nat) : IsSorted (sortNat l) := by
  induction l with
  | nil => trivial
  | cons x xs ih => exact isSorted_insertSorted ih

/-- Serial retry of sorted deferred indices, stopping at the first failure. -/
def retryDeferred (fate : Nat → Fate) : List Nat → List (Nat × Fate) × Bool
  | [] => ([], false)
  | i :: rest =>
    if (fate i).synchronized then
      let (more, stopped) := retryDeferred fate rest
      ((i, fate i) :: more, stopped)
    else
      ([(i, fate i)], true)

/-- Post-`fan_out` serial drain in `take_in_canonical_order`. -/
def serialDrain (n : Nat) (fate : Nat → Fate) (s : DeferState) : List (Nat × Fate) :=
  if s.stopped then
    s.deferred.map (fun i => (i, .denied)) ++ s.results
  else
    let (retried, retryStopped) := retryDeferred fate (sortNat s.deferred)
    if retryStopped then
      retried ++ s.results
    else
      serialLoop fate s.next (n - s.next) ++ retried ++ s.results

structure DeferInv (n workers : Nat) (fate : Nat → Fate) (s : DeferState) : Prop where
  stopped_iff : s.stopped = s.results.any (fun r => !r.2.synchronized)
  fate_of : ∀ r ∈ s.results, r.2 = fate r.1
  taken_lt : ∀ r ∈ s.results, r.1 < s.next ∧ r.1 < n
  deferred_lt : ∀ i ∈ s.deferred, i < s.next ∧ i < n
  running_lt : ∀ w i, s.phase w = .running i → w < workers ∧ i < s.next ∧ i < n
  covered : ∀ i, i < s.next → i < n →
    (∃ r ∈ s.results, r.1 = i) ∨ i ∈ s.deferred ∨ ∃ w, s.phase w = .running i

theorem defer_inv_init (n workers : Nat) (fate : Nat → Fate) :
    DeferInv n workers fate deferInit where
  stopped_iff := rfl
  fate_of := by simp [deferInit]
  taken_lt := by simp [deferInit]
  deferred_lt := by simp [deferInit]
  running_lt := by simp [deferInit]
  covered := by simp [deferInit]

theorem defer_inv_step {n workers : Nat} {fate : Nat → Fate} {s t : DeferState}
    (I : DeferInv n workers fate s) (hstep : DeferStep n workers fate s t) :
    DeferInv n workers fate t := by
  cases hstep with
  | load w hw h =>
    refine ⟨I.stopped_iff, I.fate_of, I.taken_lt, I.deferred_lt, ?_, ?_⟩
    · intro v i hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw; cases hs : s.stopped <;> simp [hs] at hv
      · simp only [hvw, ite_false] at hv; exact I.running_lt v i hv
    · intro i hi hn
      rcases I.covered i hi hn with hT | hD | ⟨v, hv⟩
      · exact Or.inl hT
      · exact Or.inr (Or.inl hD)
      · have hvw : v ≠ w := by intro e; subst e; rw [h] at hv; cases hv
        exact Or.inr (Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩)
  | fetch w hw h =>
    refine ⟨I.stopped_iff, I.fate_of, ?_, ?_, ?_, ?_⟩
    · intro r hr; have := I.taken_lt r hr; exact ⟨by simp; omega, this.2⟩
    · intro i hi; have := I.deferred_lt i hi; exact ⟨by simp; omega, this.2⟩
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
      · rcases I.covered i hlt hn with hT | hD | ⟨v, hv⟩
        · exact Or.inl hT
        · exact Or.inr (Or.inl hD)
        · have hvw : v ≠ w := by intro e; subst e; rw [h] at hv; cases hv
          exact Or.inr (Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩)
      · have hi' : i = s.next := by simp at hi; omega
        subst hi'
        exact Or.inr (Or.inr ⟨w, by simp [setPhase, hn]⟩)
  | finish w i hw h =>
    have hi := I.running_lt w i h
    refine ⟨?_, ?_, ?_, I.deferred_lt, ?_, ?_⟩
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
      rcases I.covered j hj hn with ⟨r, hr, hrj⟩ | hD | ⟨v, hv⟩
      · exact Or.inl ⟨r, List.mem_cons_of_mem _ hr, hrj⟩
      · exact Or.inr (Or.inl hD)
      · by_cases hvw : v = w
        · subst hvw; rw [h] at hv; cases hv
          exact Or.inl ⟨_, List.mem_cons_self, rfl⟩
        · exact Or.inr (Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩)
  | defer w i hw h =>
    have hi := I.running_lt w i h
    refine ⟨I.stopped_iff, I.fate_of, I.taken_lt, ?_, ?_, ?_⟩
    · intro j hj
      simp only [List.mem_cons] at hj
      rcases hj with rfl | hj
      · exact ⟨hi.2.1, hi.2.2⟩
      · exact I.deferred_lt j hj
    · intro v j hv
      simp only [setPhase] at hv
      by_cases hvw : v = w
      · subst hvw; simp at hv
      · simp only [hvw, ite_false] at hv; exact I.running_lt v j hv
    · intro j hj hn
      rcases I.covered j hj hn with hT | hD | ⟨v, hv⟩
      · exact Or.inl hT
      · exact Or.inr (Or.inl (List.mem_cons_of_mem _ hD))
      · by_cases hvw : v = w
        · subst hvw; rw [h] at hv; cases hv
          exact Or.inr (Or.inl List.mem_cons_self)
        · exact Or.inr (Or.inr ⟨v, by simp [setPhase, hvw, hv]⟩)

theorem defer_reach_inv {n workers : Nat} {fate : Nat → Fate} {s : DeferState}
    (h : DeferReach n workers fate s) : DeferInv n workers fate s := by
  induction h with
  | init => exact defer_inv_init n workers fate
  | step _ hstep ih => exact defer_inv_step ih hstep

theorem retryDeferred_fate {fate : Nat → Fate} (l : List Nat) :
    ∀ r ∈ (retryDeferred fate l).1, r.2 = fate r.1 := by
  induction l with
  | nil => simp [retryDeferred]
  | cons x xs ih =>
    intro r hr
    simp only [retryDeferred] at hr
    split at hr
    · simp only [List.mem_cons] at hr
      rcases hr with rfl | hr
      · rfl
      · exact ih r hr
    · simp only [List.mem_singleton] at hr
      subst hr; rfl

theorem retryDeferred_all_sync {fate : Nat → Fate} (l : List Nat)
    (h : ∀ i ∈ l, (fate i).synchronized = true) :
    (retryDeferred fate l).2 = false ∧ ∀ i ∈ l, (i, fate i) ∈ (retryDeferred fate l).1 := by
  induction l with
  | nil => simp [retryDeferred]
  | cons x xs ih =>
    have hx : (fate x).synchronized = true := h x List.mem_cons_self
    have ⟨hs, hmem⟩ := ih (fun i hi => h i (List.mem_cons_of_mem _ hi))
    refine ⟨by simp [retryDeferred, hx, hs], ?_⟩
    intro i hi
    simp only [List.mem_cons] at hi
    rcases hi with rfl | hi
    · simp [retryDeferred, hx]
    · simp [retryDeferred, hx, hmem i hi]

theorem retryDeferred_unstopped_covers {fate : Nat → Fate} (l : List Nat)
    (hs : (retryDeferred fate l).2 = false) :
    ∀ i ∈ l, (i, fate i) ∈ (retryDeferred fate l).1 := by
  induction l with
  | nil => intro i hi; cases hi
  | cons x xs ih =>
    simp only [retryDeferred] at hs ⊢
    split at hs
    · rename_i hx
      intro i hi
      simp only [hx, ite_true, List.mem_cons] at hi ⊢
      rcases hi with rfl | hi
      · exact Or.inl rfl
      · exact Or.inr (ih hs i hi)
    · cases hs

theorem retryDeferred_stopped_has_failure_before {fate : Nat → Fate} (l : List Nat)
    (hsorted : IsSorted l) (hs : (retryDeferred fate l).2 = true) :
    (∃ r ∈ (retryDeferred fate l).1, r.1 ∈ l ∧ r.2.synchronized = false) ∧
    (∀ i ∈ l, (∀ r ∈ (retryDeferred fate l).1, r.1 ≠ i) →
      ∃ r ∈ (retryDeferred fate l).1, r.1 < i ∧ r.2.synchronized = false) := by
  induction l with
  | nil => simp [retryDeferred] at hs
  | cons x xs ih =>
    simp only [retryDeferred] at hs ⊢
    split at hs
    · rename_i hx
      have ⟨⟨r, hr, hrmem, hrfail⟩, hmiss⟩ := ih hsorted.2 hs
      refine ⟨⟨r, by simp [hx, hr], List.mem_cons_of_mem _ hrmem, hrfail⟩, ?_⟩
      intro i hi hnot
      simp only [List.mem_cons] at hi
      rcases hi with rfl | hi
      · exfalso; exact hnot (i, fate i) (by simp [hx]) rfl
      · have hnot' : ∀ q ∈ (retryDeferred fate xs).1, q.1 ≠ i := fun q hq =>
          hnot q (by simp [hx, hq])
        obtain ⟨q, hq, hqi, hqfail⟩ := hmiss i hi hnot'
        exact ⟨q, by simp [hx, hq], hqi, hqfail⟩
    · rename_i hx
      have hxf : (fate x).synchronized = false := by
        cases h : (fate x).synchronized <;> simp_all
      refine ⟨⟨(x, fate x), by simp [hx], List.mem_cons_self, hxf⟩, ?_⟩
      intro i hi hnot
      simp only [List.mem_cons] at hi
      rcases hi with rfl | hi
      · exfalso; exact hnot (i, fate i) (by simp [hx]) rfl
      · have hle : x ≤ i := hsorted.1 i hi
        have hne : x ≠ i := fun e => hnot (x, fate x) (by simp [hx]) e
        exact ⟨(x, fate x), by simp [hx], by omega, hxf⟩

theorem serialLoop_fate (fate : Nat → Fate) : ∀ (k s : Nat) (r : Nat × Fate),
    r ∈ serialLoop fate s k → r.2 = fate r.1
  | 0, _, _, hr => by simp [serialLoop] at hr
  | k + 1, s, r, hr => by
    simp only [serialLoop, List.mem_cons] at hr
    rcases hr with rfl | hr
    · rfl
    · split at hr
      · exact serialLoop_fate fate k (s + 1) r hr
      · cases hr

theorem serialLoop_untaken_follows_failure (fate : Nat → Fate) : ∀ (k s i : Nat),
    s ≤ i → i < s + k → (∀ r ∈ serialLoop fate s k, r.1 ≠ i) →
    ∃ r ∈ serialLoop fate s k, r.1 < i ∧ r.2.synchronized = false
  | 0, s, i, h1, h2, _ => by omega
  | k + 1, s, i, h1, h2, hnot => by
    by_cases hi : i = s
    · subst hi; exfalso; exact hnot (i, fate i) (by simp [serialLoop]) rfl
    · cases hs : (fate s).synchronized
      · exact ⟨(s, fate s), by simp [serialLoop], by omega, hs⟩
      · have hnot' : ∀ r ∈ serialLoop fate (s + 1) k, r.1 ≠ i := fun r hr =>
          hnot r (by simp [serialLoop, hs, hr])
        obtain ⟨r, hr, hri, hrf⟩ :=
          serialLoop_untaken_follows_failure fate k (s + 1) i (by omega) (by omega) hnot'
        exact ⟨r, by simp [serialLoop, hs, hr], hri, hrf⟩

/-- Replacing the catalog after the deferred serial drain still implies every
    artifact's fate synchronized. -/
theorem deferred_replaces_only_if_every_synchronized {n workers : Nat}
    {fate : Nat → Fate} {s : DeferState} (hr : DeferReach n workers fate s)
    (h : replacesCatalog n (serialDrain n fate s) = true) :
    ∀ i, i < n → (fate i).synchronized = true := by
  have I := defer_reach_inv hr
  intro i hi
  simp only [replacesCatalog, List.all_eq_true, List.mem_range, List.any_eq_true,
    Bool.and_eq_true, beq_iff_eq] at h
  obtain ⟨r, hrmem, hri, hsync⟩ := h i hi
  unfold serialDrain at hrmem
  cases hstop : s.stopped
  · simp only [hstop, Bool.false_eq_true, ite_false] at hrmem
    cases hretry : (retryDeferred fate (sortNat s.deferred)).2
    · simp only [hretry, Bool.false_eq_true, ite_false, List.mem_append] at hrmem
      rcases hrmem with (hrmem | hrmem) | hrmem
      · rw [← hri, ← serialLoop_fate fate _ _ r hrmem]; exact hsync
      · rw [← hri, ← retryDeferred_fate (sortNat s.deferred) r hrmem]; exact hsync
      · rw [← hri, ← I.fate_of r hrmem]; exact hsync
    · simp only [hretry, ite_true, List.mem_append] at hrmem
      rcases hrmem with hrmem | hrmem
      · rw [← hri, ← retryDeferred_fate (sortNat s.deferred) r hrmem]; exact hsync
      · rw [← hri, ← I.fate_of r hrmem]; exact hsync
  · simp only [hstop, ite_true, List.mem_append, List.mem_map] at hrmem
    rcases hrmem with ⟨d, -, rfl⟩ | hrmem
    · simp [Fate.synchronized] at hsync
    · rw [← hri, ← I.fate_of r hrmem]; exact hsync

/-- When all artifacts succeed serially, even if concurrent helpers deferred
    some of them, `serialDrain` finishes every artifact and replaces the catalog. -/
theorem deferred_all_synchronized_replaces {n workers : Nat}
    {fate : Nat → Fate} {s : DeferState} (hr : DeferReach n workers fate s)
    (hj : DeferJoined workers s) (hall : ∀ i, i < n → (fate i).synchronized = true) :
    replacesCatalog n (serialDrain n fate s) = true := by
  have I := defer_reach_inv hr
  have hstop : s.stopped = false := by
    rw [I.stopped_iff]
    cases h : s.results.any (fun r => !r.2.synchronized)
    · rfl
    · rw [List.any_eq_true] at h
      obtain ⟨r, hmem, hfail⟩ := h
      rw [I.fate_of r hmem, hall r.1 (I.taken_lt r hmem).2] at hfail
      cases hfail
  have hdef : ∀ j ∈ sortNat s.deferred, (fate j).synchronized = true := by
    intro j hj'
    rw [mem_sortNat] at hj'
    exact hall j (I.deferred_lt j hj').2
  obtain ⟨hretry_stop, hretry_mem⟩ := retryDeferred_all_sync (sortNat s.deferred) hdef
  simp only [replacesCatalog, List.all_eq_true, List.mem_range, List.any_eq_true,
    Bool.and_eq_true, beq_iff_eq]
  intro i hi
  simp only [serialDrain, hstop, Bool.false_eq_true, ite_false, hretry_stop]
  by_cases hlt : i < s.next
  · rcases I.covered i hlt hi with ⟨r, hrmem, hri⟩ | hD | ⟨v, hv⟩
    · refine ⟨r, by simp [hrmem], hri, ?_⟩
      rw [I.fate_of r hrmem, hri]; exact hall i hi
    · have hD' : i ∈ sortNat s.deferred := (mem_sortNat i s.deferred).2 hD
      exact ⟨(i, fate i), by simp [hretry_mem i hD'], rfl, hall i hi⟩
    · have hd := hj v (I.running_lt v i hv).1
      rw [hd] at hv; cases hv
  · have hser : ∃ f, (i, f) ∈ serialLoop fate s.next (n - s.next) := by
      rw [serial_mem]
      exact ⟨by omega, by omega, fun j _ hj' => hall j (by omega)⟩
    obtain ⟨f, hf⟩ := hser
    refine ⟨(i, f), by simp [hf], rfl, ?_⟩
    have hfate := serialLoop_fate fate (n - s.next) s.next (i, f) hf
    rw [hfate]; exact hall i hi

/-- Canonical-walk safety with deferral: any artifact absent from `serialDrain`
    strictly follows a recorded failure, so `synchronize_root_publication_candidate`
    never hits `None` before the first failure. -/
theorem deferred_untaken_follows_a_failure {n workers : Nat}
    {fate : Nat → Fate} {s : DeferState} (hr : DeferReach n workers fate s)
    (hj : DeferJoined workers s) {i : Nat} (hi : i < n)
    (hnot : ∀ r ∈ serialDrain n fate s, r.1 ≠ i) :
    ∃ r ∈ serialDrain n fate s, r.1 < i ∧ r.2.synchronized = false := by
  have I := defer_reach_inv hr
  unfold serialDrain at hnot ⊢
  cases hstop : s.stopped
  · simp only [hstop, Bool.false_eq_true, ite_false] at hnot ⊢
    cases hretry : (retryDeferred fate (sortNat s.deferred)).2
    · simp only [hretry, Bool.false_eq_true, ite_false] at hnot ⊢
      by_cases hlt : i < s.next
      · rcases I.covered i hlt hi with ⟨r, hrmem, hri⟩ | hD | ⟨v, hv⟩
        · exfalso; exact hnot r (by simp [hrmem]) hri
        · have hD' : i ∈ sortNat s.deferred := (mem_sortNat i s.deferred).2 hD
          have hcov := retryDeferred_unstopped_covers (sortNat s.deferred) hretry i hD'
          exfalso; exact hnot (i, fate i) (by simp [hcov]) rfl
        · have hd := hj v (I.running_lt v i hv).1
          rw [hd] at hv; cases hv
      · have hnot_ser : ∀ r ∈ serialLoop fate s.next (n - s.next), r.1 ≠ i := fun r hr' =>
          hnot r (by simp [hr'])
        obtain ⟨r, hr', hri, hrf⟩ :=
          serialLoop_untaken_follows_failure fate (n - s.next) s.next i (by omega) (by omega) hnot_ser
        exact ⟨r, by simp [hr'], hri, hrf⟩
    · simp only [hretry, ite_true] at hnot ⊢
      have ⟨⟨r0, hr0, hr0mem, hr0fail⟩, hmiss⟩ :=
        retryDeferred_stopped_has_failure_before (sortNat s.deferred) (isSorted_sortNat s.deferred) hretry
      by_cases hlt : i < s.next
      · rcases I.covered i hlt hi with ⟨r, hrmem, hri⟩ | hD | ⟨v, hv⟩
        · exfalso; exact hnot r (by simp [hrmem]) hri
        · have hD' : i ∈ sortNat s.deferred := (mem_sortNat i s.deferred).2 hD
          have hnot_r : ∀ r ∈ (retryDeferred fate (sortNat s.deferred)).1, r.1 ≠ i := fun r hr' =>
            hnot r (by simp [hr'])
          obtain ⟨r, hr', hri, hrf⟩ := hmiss i hD' hnot_r
          exact ⟨r, by simp [hr'], hri, hrf⟩
        · have hd := hj v (I.running_lt v i hv).1
          rw [hd] at hv; cases hv
      · have hr0_lt : r0.1 < s.next :=
          (I.deferred_lt r0.1 ((mem_sortNat r0.1 s.deferred).1 hr0mem)).1
        exact ⟨r0, by simp [hr0], by omega, hr0fail⟩
  · simp only [hstop, ite_true] at hnot ⊢
    by_cases hlt : i < s.next
    · rcases I.covered i hlt hi with ⟨r, hrmem, hri⟩ | hD | ⟨v, hv⟩
      · exfalso; exact hnot r (by simp [hrmem]) hri
      · exfalso
        exact hnot (i, .denied) (List.mem_append_left _ (List.mem_map_of_mem hD)) rfl
      · have hd := hj v (I.running_lt v i hv).1
        rw [hd] at hv; cases hv
    · rw [I.stopped_iff, List.any_eq_true] at hstop
      obtain ⟨r, hrmem, hfail⟩ := hstop
      have hr_lt := (I.taken_lt r hrmem).1
      exact ⟨r, List.mem_append_right _ hrmem, by omega, by simpa using hfail⟩

/-- Mutant kill: dropping `deferred` entries when `s.stopped = true` leaves
    index `0` absent before the recorded failure at index `1`, breaking the
    canonical-walk invariant (`synchronize_root_publication_candidate` panics). -/
theorem dropping_deferred_on_stopped_leaves_hole_before_failure :
    let results : List (Nat × Fate) := [(1, .denied)]
    (∀ r ∈ results, r.1 ≠ 0) ∧ ¬ (∃ r ∈ results, r.1 < 0 ∧ r.2.synchronized = false) := by
  decide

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
