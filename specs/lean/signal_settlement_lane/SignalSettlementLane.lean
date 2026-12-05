/-
Posting WAL-commit settlements to the physical Signal owner instead of
awaiting each one.

Mirrors (worth-store `physical_runtime/instance/signal_owner/`)
  settlement_post.rs
      `apply_posted_settlements`          -> `drain`
  worker/dispatch.rs
      `run_graph_worker`: drain the lane after dequeuing a command and before
      applying it; drain it again before sleeping
                                          -> `laneRun`
      (master: every settlement was its own route command, applied at its
       place in the poster's program order)
                                          -> `syncRun`
  graph/completion.rs
      `record_settlement_batch` (Signal admits a batch in sorted order and
      maps outcomes back by completion identity)
                                          -> `batch`, `order`

The Signal owner thread applies route commands one at a time. On master the
WAL commit path awaited one round trip to request each WAL frame and the
barrier, and a second round trip to settle each of them. Now a settlement is
enqueued on a FIFO settlement lane and the committing thread continues; the
worker applies every queued settlement as one completion batch after it
dequeues any command and before it applies it.

Signal state is modeled per completion identity (request, attempt):
absent, in flight, or retired. Settling an in-flight request commits it and
retires it; settling a retired one is reconciled from physical truth; settling
an unknown one is unavailable. Settlements of distinct identities touch
distinct keys, so the result does not depend on their order, which is why
Signal may sort a batch.

  * `runSeq_outcomes`, `runSeq_state`: settling a duplicate-free list yields
    each envelope's outcome from the initial status at its own key, and the
    final status is determined pointwise, whatever the order;
  * `batch_eq_seq`: a sorted batch (any order with the same members) leaves
    the state and outcomes of settling one at a time in posting order;
  * `lane_observes_like_sync`: for every trace of posts and commands whose
    posted identities are distinct, every command observes under the lane
    exactly what it observed when each settlement was its own round trip;
  * `mutant_idle_only_drain_is_caught`: a worker that drained the lane only
    when idle would let a command observe a settled request still in flight;
  * `commit_round_trips`, `vector_groups_1_3_2`: a commit of `n` WAL frames
    and one barrier makes `n + 1` round trips instead of `2 (n + 1)`; the
    groups of the court test make 9 instead of 18.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/signal_owner/settlement_post.rs:81-99 sha256:94e8b158be06db22ec8bbc5f153baa5d3a4e90e8ae96c7a8ddeb8d594c9d562b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/signal_owner/worker/dispatch.rs:17-66 sha256:a059846d7bf6b9ae7b0ec47c090ddfc043de149df9eec6b325296e7e2faae866
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/instance/signal_owner/graph/completion.rs:46-118 sha256:d1760fd8dadf77e7711b01f1154b7881d4f34189dba6ceb743ce04f7ea17b923

namespace SignalSettlementLane

/-! ## Signal completion state, per completion identity -/

abbrev Key := Nat × Nat

inductive Status | absent | inFlight | retired
  deriving DecidableEq, Repr

inductive Outcome | committed | reconciled | unavailable
  deriving DecidableEq, Repr

abbrev State := Key → Status

def settledStatus : Status → Status
  | .inFlight => .retired
  | s => s

def outcomeOf : Status → Outcome
  | .inFlight => .committed
  | .retired => .reconciled
  | .absent => .unavailable

/-- `record_settlement` for one envelope. -/
def settleOne (s : State) (k : Key) : State × Outcome :=
  (fun j => if j = k then settledStatus (s k) else s j, outcomeOf (s k))

/-- Settling a list one envelope at a time, in list order. -/
def runSeq : State → List Key → State × List Outcome
  | s, [] => (s, [])
  | s, k :: ks =>
    let (s', o) := settleOne s k
    let (s'', os) := runSeq s' ks
    (s'', o :: os)

theorem runSeq_state : ∀ (ks : List Key) (s : State), ks.Nodup →
    (runSeq s ks).1 = fun j => if j ∈ ks then settledStatus (s j) else s j := by
  intro ks
  induction ks with
  | nil => intro s _; funext j; simp [runSeq]
  | cons k ks ih =>
    intro s hnd
    have hk : k ∉ ks := (List.nodup_cons.mp hnd).1
    have hks : ks.Nodup := (List.nodup_cons.mp hnd).2
    simp only [runSeq, settleOne]
    rw [ih _ hks]
    funext j
    by_cases hj : j = k
    · subst hj; simp [hk]
    · simp [hj]

theorem runSeq_outcomes : ∀ (ks : List Key) (s : State), ks.Nodup →
    (runSeq s ks).2 = ks.map (fun k => outcomeOf (s k)) := by
  intro ks
  induction ks with
  | nil => intro s _; simp [runSeq]
  | cons k ks ih =>
    intro s hnd
    have hk : k ∉ ks := (List.nodup_cons.mp hnd).1
    have hks : ks.Nodup := (List.nodup_cons.mp hnd).2
    simp only [runSeq, settleOne]
    rw [ih _ hks]
    simp only [List.map_cons, List.cons.injEq, true_and]
    apply List.map_congr_left
    intro j hj
    have : j ≠ k := fun h => hk (h ▸ hj)
    simp [this]

/-! ## The batch Signal admits -/

/-- `record_settlement_batch`: Signal settles the batch in `order` (sorted)
and reports each envelope's outcome by its identity. -/
def batch (order : List Key → List Key) (s : State) (ks : List Key) :
    State × List Outcome :=
  let (s', _) := runSeq s (order ks)
  (s', ks.map (fun k => outcomeOf (s k)))

theorem batch_eq_seq (order : List Key → List Key)
    (hmem : ∀ ks j, j ∈ order ks ↔ j ∈ ks)
    (hnd : ∀ ks : List Key, ks.Nodup → (order ks).Nodup)
    (s : State) (ks : List Key) (h : ks.Nodup) :
    batch order s ks = runSeq s ks := by
  have hs := runSeq_state (order ks) s (hnd ks h)
  have hs' := runSeq_state ks s h
  have ho := runSeq_outcomes ks s h
  simp only [batch]
  apply Prod.ext
  · simp only
    rw [hs, hs']
    funext j
    simp [hmem]
  · simp only
    rw [ho]

/-! ## Worker traces: synchronous settlements against the settlement lane -/

/-- What callers hand the worker, in the order the worker can observe them. A
command observes the status of one identity (the published observation reads
of the Signal owner are functions of these statuses). -/
inductive Ev | post (k : Key) | cmd (k : Key)

/-- Master: every settlement is its own round trip, applied in order. -/
def syncRun : State → List Ev → List Status
  | _, [] => []
  | s, .post k :: evs => syncRun (settleOne s k).1 evs
  | s, .cmd k :: evs => s k :: syncRun s evs

/-- The lane: posts queue; dequeuing a command first drains the lane. -/
def drain (order : List Key → List Key) (s : State) (lane : List Key) : State :=
  (batch order s lane).1

def laneRun (order : List Key → List Key) : State → List Key → List Ev → List Status
  | _, _, [] => []
  | s, lane, .post k :: evs => laneRun order s (lane ++ [k]) evs
  | s, lane, .cmd k :: evs =>
    let s' := drain order s lane
    s' k :: laneRun order s' [] evs

/-- Keys posted by a trace. -/
def posts : List Ev → List Key
  | [] => []
  | .post k :: evs => k :: posts evs
  | .cmd _ :: evs => posts evs

theorem runSeq_append (s : State) (xs ys : List Key) :
    (runSeq s (xs ++ ys)).1 = (runSeq (runSeq s xs).1 ys).1 := by
  induction xs generalizing s with
  | nil => simp [runSeq]
  | cons x xs ih => simp only [List.cons_append, runSeq]; exact ih _

theorem lane_observes_like_sync (order : List Key → List Key)
    (hmem : ∀ ks j, j ∈ order ks ↔ j ∈ ks)
    (hnd : ∀ ks : List Key, ks.Nodup → (order ks).Nodup) :
    ∀ (evs : List Ev) (s : State) (lane : List Key),
      (lane ++ posts evs).Nodup →
      laneRun order s lane evs = syncRun (runSeq s lane).1 evs := by
  intro evs
  induction evs with
  | nil => intro s lane _; simp [laneRun, syncRun]
  | cons ev evs ih =>
    intro s lane h
    cases ev with
    | post k =>
      simp only [laneRun, syncRun]
      rw [ih s (lane ++ [k]) (by simpa [posts, List.append_assoc] using h)]
      rw [runSeq_append]
      rfl
    | cmd k =>
      have hl : lane.Nodup := (List.nodup_append.mp h).1
      have hp : (posts evs).Nodup := by
        simpa [posts] using (List.nodup_append.mp h).2.1
      simp only [laneRun, syncRun, drain]
      rw [batch_eq_seq order hmem hnd s lane hl]
      rw [ih _ [] (by simpa using hp)]
      rfl

/-! ## The mutant: drain only when the worker is idle -/

/-- A worker that applied the lane only once no command was waiting. -/
def idleOnlyRun : State → List Key → List Ev → List Status
  | _, _, [] => []
  | s, lane, .post k :: evs => idleOnlyRun s (lane ++ [k]) evs
  | s, lane, .cmd k :: evs => s k :: idleOnlyRun s lane evs

def frameInFlight : State := fun k => if k = (7, 1) then .inFlight else .absent

/-- The court scenario: settle the frame, then observe it. -/
def postThenObserve : List Ev := [.post (7, 1), .cmd (7, 1)]

theorem vector_sync_observes_retired :
    syncRun frameInFlight postThenObserve = [.retired] := by decide

theorem mutant_idle_only_drain_is_caught :
    idleOnlyRun frameInFlight [] postThenObserve ≠ syncRun frameInFlight postThenObserve := by
  decide

/-! ## Round trips per commit -/

/-- Steps the committing thread takes for a commit of `n` WAL frames and one
barrier: each is requested (an admission round trip), executed, then settled. -/
inductive Step | request | execute | settle
  deriving DecidableEq

def commitSteps : Nat → List Step
  | 0 => [.request, .execute, .settle]
  | n + 1 => [.request, .execute, .settle] ++ commitSteps n

/-- Round trips the committing thread waits on: on master an admission and a
settlement each; with the lane an admission only. -/
def syncRoundTrips (steps : List Step) : Nat :=
  (steps.filter (fun s => s = .request || s = .settle)).length

def laneRoundTrips (steps : List Step) : Nat :=
  (steps.filter (fun s => s = .request)).length

theorem commit_round_trips (n : Nat) :
    laneRoundTrips (commitSteps n) = n + 1 ∧
      syncRoundTrips (commitSteps n) = 2 * (n + 1) := by
  induction n with
  | zero => decide
  | succ n ih =>
    obtain ⟨hl, hs⟩ := ih
    simp only [laneRoundTrips, syncRoundTrips] at hl hs
    simp only [commitSteps, laneRoundTrips, syncRoundTrips, List.filter_append,
      List.length_append, hl, hs]
    constructor
    · simp; omega
    · simp; omega

/-- `wal_commits_hand_the_signal_worker_only_their_admissions`: groups of one,
three and two members. -/
theorem vector_groups_1_3_2 :
    ([1, 3, 2].map (fun n => laneRoundTrips (commitSteps n))).sum = 9 ∧
      ([1, 3, 2].map (fun n => syncRoundTrips (commitSteps n))).sum = 18 := by
  decide

end SignalSettlementLane
