/-
Reusable Bridge request lanes.

Mirrors
  crates/worth-runtime-bridge/src/signal_runtime/idle_lanes.rs
                          `release_decision`               -> `releaseDecision`
                          `IdleRequestLanes::lend`         -> `lend`
                          `LaneLease::release`             -> `release`
  crates/worth-runtime-bridge/src/signal_runtime/declarations.rs
                          `declared_resource_is_idle`,
                          `BridgeSignalState::idle_facts`  -> `admitAtomic`, `facts`
  crates/worth-runtime-bridge/src/execution_basis/managed_declaration.rs
                          `atomic_declaration_identity`    -> `admitAtomic`
  crates/worth-runtime-bridge/src/signal_runtime.rs
                          `Drop for RuntimeLifetime`       -> `release`

Signal execution is runtime-affine, so every managed request lane owns a
Signal runtime while it serves a request. A lane's Signal state (`Lane`) is
lent by its installed Bridge's idle lanes (`Pool`) and offered back when the
lane's custody ends. The atomic execution declaration is lane-level: an
atomic request takes the shared node while it carries no live request; a
concurrent one keeps its own per-attempt node (`foreign`), exactly as every
atomic request once did. Per-attempt correlation stays in the request.

Under `AllClean` (every pooled state is idle, settled and within bounds):

  * `lend_keeps_clean`, `release_keeps_clean`, `release_bounded`: the invariant
    and the pool bound survive every lend and every release, whatever the
    lanes did on loan and in whatever order lanes return (`trace_invariant`);
  * `lend_idle`: an acquired state starts cleanly idle: nothing a finished
    request held reaches the next one;
  * `clean_run_equiv_fresh`: a clean atomic run on a lent state shows its
    request exactly what a fresh `fork_managed_request_lane` state shows;
  * `live_never_pooled`, `unsettled_never_pooled`, `foreign_never_pooled`,
    `poisoned_never_pooled`, `pooled_only_if_clean`: a busy, refused, aborted,
    dirty or poisoned state never returns (fail-closed);
  * `pooled_state_bounded`, `trace_bounded`: across arbitrarily many commits a
    pooled state holds at most one declaration and less than
    `historyCapacity` request history, and the pool at most `idleCapacity`
    states: Signal declarations and history stay O(1);
  * `release_vector`, `commit_vector`, `refusal_vector`: decided traces the Rust
    courts `release_retains_only_verifiably_idle_lanes_within_bounds`,
    `sequential_atomic_lanes_reuse_one_idle_state_with_bounded_declarations_and_history`
    and `lanes_that_are_not_verifiably_idle_are_never_pooled` replay.
-/

-- proof-mirror: crates/worth-runtime-bridge/src/signal_runtime/idle_lanes.rs:15-24 sha256:56f74310e2c77b41f5cf41d0ba96f25fcf709c872843081526df76262cd67602
-- proof-mirror: crates/worth-runtime-bridge/src/signal_runtime/idle_lanes.rs:83-168 sha256:bb1dba803d15fabb1c51ec0bb6f9a6e0097385ce667b35abf2e28d221ecdbbcc
-- proof-mirror: crates/worth-runtime-bridge/src/signal_runtime/declarations.rs:80-133 sha256:115ef971ead59430084b95867c10c19eacc1bfb1e09e8c0bcbc5c238de1c8abb
-- proof-mirror: crates/worth-runtime-bridge/src/execution_basis/managed_declaration.rs:14-47 sha256:ace909371af0bcb8e675fda4b339685d490dc42846c1f599084d9c915eece4b0
-- proof-mirror: crates/worth-runtime-bridge/src/signal_runtime.rs:43-46 sha256:7bf4a5c53e05c1b54c88f8a50972512582818740e7e02bbb7741a3bfa8e36ab9
-- proof-mirror: crates/worth-runtime-bridge/src/signal_runtime.rs:214-231 sha256:065c338eb7eb8efa38a4f6fe28c0252d3cab4904b6d363536f7d92376faf9523

namespace ReusableBridgeLane

def idleCapacity : Nat := 4
def leaseCapacity : Nat := 64
def historyCapacity : Nat := 64

/-! ## The release rule -/

/-- `LaneIdleFacts`: what a finished lane's state looked like. -/
structure Facts where
  poisoned : Bool
  runtimePresent : Bool
  sealed : Bool
  pendingObservations : Bool
  inFlight : Nat
  unsettled : Bool
  foreign : Bool
  history : Nat
  deriving DecidableEq, Repr

inductive Discard where
  | poisoned | noRuntime | sealedRuntime | pendingObservations | inFlightRequest
  | unsettledRequest | foreignState | leaseCapacity | historyCapacity | poolFull
  deriving DecidableEq, Repr

inductive Release where
  | retained
  | discarded (reason : Discard)
  deriving DecidableEq, Repr

/-- `release_decision`: the first disqualifying fact, else retained. -/
def releaseDecision (f : Facts) (served idle : Nat) : Release :=
  if f.poisoned then .discarded .poisoned
  else if !f.runtimePresent then .discarded .noRuntime
  else if f.sealed then .discarded .sealedRuntime
  else if f.pendingObservations then .discarded .pendingObservations
  else if f.inFlight ≠ 0 then .discarded .inFlightRequest
  else if f.unsettled then .discarded .unsettledRequest
  else if f.foreign then .discarded .foreignState
  else if served ≥ leaseCapacity then .discarded .leaseCapacity
  else if f.history ≥ historyCapacity then .discarded .historyCapacity
  else if idle ≥ idleCapacity then .discarded .poolFull
  else .retained

/-! ## Lane states -/

/-- One lane's Signal state. `shared`: the shared atomic node is declared;
`sharedLive`: a request is live on it; `foreign`/`foreignLive`: per-attempt
declarations (and any live node or observer no declaration accounts for) and
their live requests; `settled`: the shared node's latest request was fulfilled
or none was made; `history`: retained request history; `served`: leases served. -/
structure Lane where
  runtime : Bool
  sealed : Bool
  poisoned : Bool
  pendingObs : Bool
  shared : Bool
  sharedLive : Bool
  foreign : Nat
  foreignLive : Nat
  settled : Bool
  history : Nat
  served : Nat
  deriving DecidableEq, Repr

/-- The state of a fresh `fork_managed_request_lane`: no runtime yet. -/
def fresh : Lane :=
  ⟨false, false, false, false, false, false, 0, 0, true, 0, 0⟩

def live (l : Lane) : Nat := (if l.sharedLive then 1 else 0) + l.foreignLive

/-- `idle_facts`. -/
def facts (l : Lane) : Facts :=
  { poisoned := l.poisoned, runtimePresent := l.runtime, sealed := l.sealed,
    pendingObservations := l.pendingObs, inFlight := live l, unsettled := !l.settled,
    foreign := decide (l.foreign ≠ 0), history := l.history }

def declarations (l : Lane) : Nat := (if l.shared then 1 else 0) + l.foreign

/-- What a request admitted on a lane can observe of it before admission. -/
def Idle (l : Lane) : Prop :=
  l.poisoned = false ∧ l.sealed = false ∧ l.pendingObs = false ∧ l.sharedLive = false ∧
  l.foreign = 0 ∧ l.foreignLive = 0 ∧ l.settled = true

/-- The pool invariant: idle, with a runtime, and within the lease and history bounds. -/
def Clean (l : Lane) : Prop :=
  Idle l ∧ l.runtime = true ∧ l.served < leaseCapacity ∧ l.history < historyCapacity

abbrev Pool := List Lane

def AllClean (pool : Pool) : Prop := ∀ l ∈ pool, Clean l

/-- `lend`: an idle pooled state, or a fresh one. -/
def lend (pool : Pool) : Lane × Pool :=
  match pool with
  | l :: rest => (l, rest)
  | [] => (fresh, [])

/-- `release` (from the custody's last owner): pool a retained state after
counting its lease; drop any other. -/
def release (pool : Pool) (l : Lane) : Pool :=
  match releaseDecision (facts l) (l.served + 1) pool.length with
  | .retained => { l with served := l.served + 1 } :: pool
  | .discarded _ => pool

/-! ## Requests on a lane -/

/-- `atomic_declaration_identity`: the shared node unless a request is live on
it, then a per-attempt node. -/
def admitAtomic (l : Lane) : Lane :=
  if l.sharedLive then
    { l with runtime := true, foreign := l.foreign + 1, foreignLive := l.foreignLive + 1 }
  else
    { l with runtime := true, shared := true, sharedLive := true }

/-- The shared node's request ends fulfilled, or otherwise (refused, cancelled,
rejected, timed out, superseded); either way a terminal record is retained. -/
def finish (fulfilled : Bool) (l : Lane) : Lane :=
  { l with sharedLive := false, settled := fulfilled, history := l.history + 1 }

/-- A per-attempt request ends; its declaration stays. -/
def finishForeign (l : Lane) : Lane :=
  { l with foreignLive := l.foreignLive - 1, history := l.history + 1 }

/-- What the admitted request observes: its own node is the shared node, no
other declaration and no other live request. -/
def requestView (l : Lane) : Bool × Bool × Nat × Nat :=
  (l.shared, l.sharedLive, l.foreign, l.foreignLive)

/-! ## Theorems -/

theorem retained_iff (f : Facts) (served idle : Nat) :
    releaseDecision f served idle = .retained ↔
      f.poisoned = false ∧ f.runtimePresent = true ∧ f.sealed = false ∧
      f.pendingObservations = false ∧ f.inFlight = 0 ∧ f.unsettled = false ∧
      f.foreign = false ∧ served < leaseCapacity ∧ f.history < historyCapacity ∧
      idle < idleCapacity := by
  unfold releaseDecision
  repeat' split
  all_goals simp_all
  all_goals omega

theorem pooled_only_if_clean (pool : Pool) (l : Lane) :
    release pool l = pool ∨
      (release pool l = { l with served := l.served + 1 } :: pool ∧
        Clean { l with served := l.served + 1 } ∧ pool.length < idleCapacity) := by
  unfold release
  split
  · rename_i h
    obtain ⟨hp, hr, hs, ho, hi, hu, hf, hserved, hh, hidle⟩ := (retained_iff _ _ _).mp h
    simp only [facts] at hp hr hs ho hi hu hf hh
    have hsl : l.sharedLive = false := by
      unfold live at hi
      cases h' : l.sharedLive <;> simp_all
    have hfl : l.foreignLive = 0 := by
      unfold live at hi
      cases h' : l.sharedLive <;> simp_all
    right
    refine ⟨rfl, ?_, hidle⟩
    simp only [Clean, Idle]
    simp_all
  · left; rfl

theorem release_keeps_clean (pool : Pool) (l : Lane) (h : AllClean pool) :
    AllClean (release pool l) := by
  rcases pooled_only_if_clean pool l with hk | ⟨hk, hc, _⟩
  · rw [hk]; exact h
  · rw [hk]
    intro x hx
    cases hx with
    | head => exact hc
    | tail _ hx => exact h x hx

theorem release_bounded (pool : Pool) (l : Lane) (h : pool.length ≤ idleCapacity) :
    (release pool l).length ≤ idleCapacity := by
  rcases pooled_only_if_clean pool l with hk | ⟨hk, _, hlt⟩
  · rw [hk]; exact h
  · rw [hk]; simp only [List.length_cons]; omega

theorem lend_keeps_clean (pool : Pool) (h : AllClean pool) : AllClean (lend pool).2 := by
  cases pool with
  | nil => intro x hx; cases hx
  | cons l rest => exact fun x hx => h x (List.mem_cons_of_mem l hx)

theorem lend_bounded (pool : Pool) (h : pool.length ≤ idleCapacity) :
    (lend pool).2.length ≤ idleCapacity := by
  cases pool with
  | nil => simp [lend]
  | cons l rest => simp only [lend, List.length_cons] at h ⊢; omega

theorem fresh_idle : Idle fresh := by
  simp [Idle, fresh]

/-- An acquired state starts cleanly idle. -/
theorem lend_idle (pool : Pool) (h : AllClean pool) : Idle (lend pool).1 := by
  cases pool with
  | nil => exact fresh_idle
  | cons l rest => exact (h l (by simp)).1

/-- A clean run on an idle state shows its request what a fresh state shows,
and finishing it fulfilled leaves the request-visible state a fresh lane's
fulfilled run leaves. Only `history` and `served` differ, both bounded. -/
theorem clean_run_equiv_fresh (l : Lane) (h : Idle l) :
    requestView (admitAtomic l) = requestView (admitAtomic fresh) ∧
      requestView (finish true (admitAtomic l)) = requestView (finish true (admitAtomic fresh)) ∧
      (finish true (admitAtomic l)).settled = (finish true (admitAtomic fresh)).settled := by
  obtain ⟨_, _, _, hsl, hf, hfl, _⟩ := h
  simp [requestView, admitAtomic, finish, fresh, hsl, hf, hfl]

theorem live_never_pooled (pool : Pool) (l : Lane) (h : live l ≠ 0) :
    release pool l = pool := by
  rcases pooled_only_if_clean pool l with hk | ⟨_, ⟨⟨_, _, _, hsl, _, hfl, _⟩, _⟩, _⟩
  · exact hk
  · simp [live] at h hsl hfl; simp_all

theorem unsettled_never_pooled (pool : Pool) (l : Lane) (h : l.settled = false) :
    release pool l = pool := by
  rcases pooled_only_if_clean pool l with hk | ⟨_, ⟨⟨_, _, _, _, _, _, hs⟩, _⟩, _⟩
  · exact hk
  · simp_all

theorem foreign_never_pooled (pool : Pool) (l : Lane) (h : l.foreign ≠ 0) :
    release pool l = pool := by
  rcases pooled_only_if_clean pool l with hk | ⟨_, ⟨⟨_, _, _, _, hf, _, _⟩, _⟩, _⟩
  · exact hk
  · simp_all

theorem poisoned_never_pooled (pool : Pool) (l : Lane) (h : l.poisoned = true) :
    release pool l = pool := by
  rcases pooled_only_if_clean pool l with hk | ⟨_, ⟨⟨hp, _⟩, _⟩, _⟩
  · exact hk
  · simp_all

/-- A pooled state holds at most the shared declaration and bounded history. -/
theorem pooled_state_bounded (l : Lane) (h : Clean l) :
    declarations l ≤ 1 ∧ l.history < historyCapacity ∧ l.served < leaseCapacity := by
  obtain ⟨⟨_, _, _, _, hf, _, _⟩, _, hs, hh⟩ := h
  refine ⟨?_, hh, hs⟩
  simp only [declarations, hf]
  split <;> omega

/-! ## Arbitrary traces -/

/-- Lanes borrow and return in any order; `run` is anything a lane did on loan. -/
inductive Op where
  | borrow
  | giveBack (l : Lane)

def step (pool : Pool) : Op → Pool
  | .borrow => (lend pool).2
  | .giveBack l => release pool l

def trace (pool : Pool) (ops : List Op) : Pool := ops.foldl step pool

theorem trace_invariant (ops : List Op) :
    ∀ pool : Pool, AllClean pool → pool.length ≤ idleCapacity →
      AllClean (trace pool ops) ∧ (trace pool ops).length ≤ idleCapacity := by
  induction ops with
  | nil => intro pool h hl; exact ⟨h, hl⟩
  | cons op ops ih =>
    intro pool h hl
    cases op with
    | borrow => exact ih _ (lend_keeps_clean pool h) (lend_bounded pool hl)
    | giveBack l => exact ih _ (release_keeps_clean pool l h) (release_bounded pool l hl)

/-- Over any number of commits, every pooled state holds at most one Signal
declaration and less than `historyCapacity` history, and the pool at most
`idleCapacity` states. -/
theorem trace_bounded (ops : List Op) :
    (trace [] ops).length ≤ idleCapacity ∧
      ∀ l ∈ trace [] ops, declarations l ≤ 1 ∧ l.history < historyCapacity := by
  have h := trace_invariant ops [] (fun _ hx => by cases hx) (by decide)
  exact ⟨h.2, fun l hl => let b := pooled_state_bounded l (h.1 l hl); ⟨b.1, b.2.1⟩⟩

/-! ## Decided vectors -/

def idleFacts : Facts :=
  ⟨false, true, false, false, 0, false, false, 1⟩

/-- `release_retains_only_verifiably_idle_lanes_within_bounds`. -/
def releaseVector : List Release :=
  [ releaseDecision idleFacts 1 0,
    releaseDecision idleFacts 63 3,
    releaseDecision { idleFacts with inFlight := 1 } 1 0,
    releaseDecision { idleFacts with unsettled := true } 1 0,
    releaseDecision { idleFacts with foreign := true } 1 0,
    releaseDecision idleFacts 64 0,
    releaseDecision { idleFacts with history := 64 } 1 0,
    releaseDecision idleFacts 1 4,
    releaseDecision { idleFacts with poisoned := true, inFlight := 1 } 1 0,
    releaseDecision { idleFacts with pendingObservations := true } 1 0,
    releaseDecision { idleFacts with runtimePresent := false } 1 0,
    releaseDecision { idleFacts with sealed := true } 1 0 ]

theorem release_vector :
    releaseVector =
      [ .retained, .retained, .discarded .inFlightRequest, .discarded .unsettledRequest,
        .discarded .foreignState, .discarded .leaseCapacity, .discarded .historyCapacity,
        .discarded .poolFull, .discarded .poisoned, .discarded .pendingObservations,
        .discarded .noRuntime, .discarded .sealedRuntime ] := by decide

/-- One sequential commit: borrow, one fulfilled atomic request, give back. -/
def commit (pool : Pool) : Nat × Pool :=
  let (l, rest) := lend pool
  (l.served, release rest (finish true (admitAtomic l)))

def commits : Nat → Pool → List Nat × Pool
  | 0, pool => ([], pool)
  | n + 1, pool =>
    let (served, pool') := commit pool
    let (rest, final) := commits n pool'
    (served :: rest, final)

set_option maxRecDepth 100000 in
/-- `sequential_atomic_lanes_reuse_one_idle_state_with_bounded_declarations_and_history`:
199 commits borrow the one idle state with leases served `commit % 64`. -/
theorem commit_vector :
    (commits 199 []).1 = (List.range 199).map (· % 64) ∧ (commits 199 []).2.length = 1 := by
  decide

/-- `lanes_that_are_not_verifiably_idle_are_never_pooled`: an aborted and a
cancelled request, a busy lane, a managed (per-attempt) lane and a held
request return nothing; once the held request ends its state returns; six
concurrent lanes leave the pool at its bound. -/
def refusalVector : List Nat :=
  let aborted := release [] (finish false (admitAtomic (lend []).1))
  let busy := release [] (finishForeign (finish true (admitAtomic (admitAtomic (lend []).1))))
  let managed := release [] { (finish true (admitAtomic (lend []).1)) with foreign := 1 }
  let held := release [] (finish true (admitAtomic (lend []).1))
  let concurrent := (List.replicate 6 (finish true (admitAtomic fresh))).foldl release held
  [aborted.length, busy.length, managed.length, held.length, concurrent.length]

theorem refusal_vector : refusalVector = [0, 0, 0, 1, 4] := by decide

end ReusableBridgeLane
