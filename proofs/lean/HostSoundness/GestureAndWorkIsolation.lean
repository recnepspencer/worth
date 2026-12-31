/- Assumptions & Code-Path Map
System guarantee: work a host has not settled yet never blocks work beside it.
For every reachable interleaving:
* `parent_remains_nonspeculative`: a durable branch that is not a gesture
  stays non-speculative whatever gestures open, write, adopt, cancel or are
  swept by a reopen, so durable dispatch on it is never refused and a lease
  on it is never refused for posture; on main both are admitted.
* `gesture_child_is_speculative`: every open gesture branch is speculative,
  refuses dispatch and leases, and nothing durable was ever sent from a
  speculative branch. `inverted_gesture_check_blocks_parent` refutes asking
  whether a gesture is open over the branch instead of whether the branch is
  one.
* `schedule_fault_isolates_healthy`: a schedule that is refused or panics
  costs its siblings nothing: in the same tick every definition fires what it
  owes, the worker keeps running, and the next tick is at most one retry
  delay away.
* `complete_anchors_before_notify`: after a recoverable failure the retry
  deadline is fixed, from the clock as the attempt left it, before any
  observer runs; a fatal failure returns with no deadline fixed and no clock
  sampled. `notify_before_anchor_breaks_backoff` refutes the other order.

Assumptions:
  B1 A branch is speculative exactly when it is memory-only or is itself a
     gesture. Enforced for effects by `speculative` in
     crates/worth-query-host/src/home/mod.rs, which asks
     `BranchRef::is_gesture` (crates/worth-relational/src/git/branch_ref.rs)
     and is asked before an action that sends effects
     (crates/worth-query-host/src/write/action.rs) and before a durable home
     row (crates/worth-query-host/src/write/record.rs); for leases by
     `lease_for_change` in crates/worth-relational/src/leases.rs. Killed by
     the mutants that ask for the open gesture and that let a memory-only
     branch pass.
  B2 A gesture branch is created memory-only and carries its parent
     (`begin_gesture` in crates/worth-home/src/git.rs). Killed by the mutants
     that fork it durable and that forget its parent.
  B3 One gesture is open over a branch at a time, and closing it, by adopt,
     by cancel or by a reopen, clears the parent's record and removes the
     child in one delta (`begin_gesture`, `cancel_gesture`;
     `CloseRef` with `UpdateGestureLink`, and `RootDelta::Incarnation`
     in crates/worth-relational/src/commit/stage.rs). Killed by the mutants
     that open a second gesture, leave the parent's record, and let a reopen
     keep gestures.
  B4 Closing a gesture never changes its parent's durability or turns the
     parent into a gesture (`transition` in
     crates/worth-relational/src/git/transition.rs). Killed by the mutant
     whose adoption leaves the parent memory-only.
  B5 Branch ids are allocated once and never reused. Environment assumption
     on the home's id allocation.
  B6 Main is durable, is no gesture and cannot be deleted (`deletable` in
     crates/worth-home/src/noted.rs). Killed by the mutant that deletes it.
  B7 A recoverable failure ends only its own definition's catch-up
     (`fire_listed` in crates/worth-home/src/schedules.rs). Killed by the
     mutants that end the tick there and that drop the firings before it.
  B8 A handler's panic is caught and is a recoverable error (the handler
     installed in crates/worth-query-host/src/schedule.rs; `turn` in
     crates/worth-query-host/src/home/worker.rs). Killed by the mutant that
     treats a panic as fatal.
  B9 `HomeWork::complete` in crates/worth-query-host/src/home/work/turn.rs
     finishes the attempt, which samples the clock and fixes the retry,
     before `report_failure`; a fatal error goes to `report_failure` alone.
     `plan` in the same file keeps this order for a failed sample:
     `failed_plan` fixes the retry, then `report_failure` runs, and a fatal
     error returns with neither.
     Killed by the mutants that notify first and that fix a deadline on the
     fatal path.
  B10 An observer may advance the clock by any amount and does nothing else
     to the worker. Environment assumption on the `on_error` callback.
  Reachability: `gesture_and_work_vector` evaluates both machines by `decide`
  on concrete runs: a gesture opened, written, adopted, cancelled and swept,
  a nested gesture orphaned by its parent's adoption, dispatch and leases
  admitted and refused, and ticks that fire, refuse, panic and end fatally.

Modeled Rust paths: crates/worth-home/src/git.rs (`begin_gesture`,
  `cancel_gesture`), crates/worth-home/src/replay.rs (`adopt_gesture`, its
  effect on the two branches), crates/worth-relational/src/commit/stage.rs
  (fork, delete, adopt and incarnation deltas),
  crates/worth-query-host/src/home/mod.rs (`speculative`),
  crates/worth-relational/src/leases.rs (the posture and main checks of
  `lease_for_change`), crates/worth-home/src/schedules.rs (`fire_listed`),
  crates/worth-query-host/src/home/work/turn.rs (`complete`, `finish`),
  crates/worth-query-host/src/home/work.rs (`report_failure`).

Unmodeled Rust paths: lease authority past the main check, branch liveness
  (`require_live`), adoption conflicts and authorization (see
  RestampNonInterference in proofs/lean/relational), the effect outbox after
  dispatch, what a crash leaves of a memory-only branch that is no gesture
  (kept here), and a clock or graph failure inside `finish`. The worker model
  has one lane and no planning event: `plan` in
  crates/worth-query-host/src/home/work.rs has the order of `complete` but
  holds its retry for the whole worker, not for a lane, so
  `complete_anchors_before_notify` covers it by that reading alone.

Conformance: `gestureVector` and `workVector` list operations with the state
  each must leave. crates/worth-home/tests/suite/gesture_vectors.rs replays
  every gesture row on a live home, refused dispatches by posture alone.
  crates/worth-query-host/tests/suite/gesture_vectors.rs replays dispatch
  beside gestures through sessions, where the host refuses it, and
  crates/worth-query-host/tests/suite/worker_vectors.rs replays `workVector`
  through `HomeWork`. Two of its columns are partly the test's own reading:
  once the worker has stopped its `retry` answers zero without asking the
  home, and its `marks` counts each report it observes but infers the anchor
  or fatal return from the attempt having failed. The order of the two is
  seen only in the retry's deadline, which the observer's clock would move.

Rust witnesses:
  crates/worth-home/tests/suite/gesture_vectors.rs::every_step_settles_and_sweeps_gestures_as_the_lean_model_does
  crates/worth-query-host/tests/suite/gesture_vectors.rs::every_dispatch_beside_a_gesture_is_decided_as_the_lean_model_decides_it
  crates/worth-query-host/tests/suite/worker_vectors.rs::every_tick_leaves_the_worker_the_lean_model_computes
-/

/-!
Two isolation boundaries of a host.

Part A: the branches of one home, their gestures, and what may leave the home
from each. The speculation check is a parameter (`Rule`), so the production
predicate and the inverted one run on the same machine.

Part B: one worker lane that fires schedules and settles what they return.
The order of anchoring a retry and telling the observer is a parameter
(`Order`).
-/

namespace GestureAndWorkIsolation

/-! ## Part A: gestures and speculation -/

abbrev MAIN : Nat := 0

inductive Durability where
  | memoryOnly
  | powerLossDurable
  deriving DecidableEq, Repr

/-- A branch: `openGesture` is the gesture open over it, `gestureOf` the
branch it is itself a gesture of. -/
structure Branch where
  durability : Durability
  openGesture : Option Nat
  gestureOf : Option Nat
  head : Nat
  deriving DecidableEq, Repr

/-- What leaves the home and outlives a rewind. -/
inductive Outbound where
  | effect
  | lease
  deriving DecidableEq, Repr

/-- Ghost: one thing sent, and the branch as it stood then. -/
structure Emission where
  kind : Outbound
  branch : Nat
  source : Branch
  deriving DecidableEq, Repr

structure State where
  branches : Nat → Option Branch
  nextBranch : Nat
  nextCommit : Nat
  emitted : List Emission

def init : State where
  branches := fun b => if b = MAIN then some ⟨.powerLossDurable, none, none, 0⟩ else none
  nextBranch := 1
  nextCommit := 1
  emitted := []

/-- The speculation check in force. -/
abbrev Rule := Branch → Bool

/-- Memory-only, or itself a gesture. -/
def isSpeculative : Rule := fun b => b.durability == .memoryOnly || b.gestureOf.isSome

/-- The inverted check: memory-only, or with a gesture open over it. -/
def invertedSpeculative : Rule := fun b => b.durability == .memoryOnly || b.openGesture.isSome

inductive Refusal where
  | unknownBranch
  | unknownEntity
  | notAGesture
  | gestureActive
  | headMoved
  | mainBranch
  | speculativeEffect
  | effectPosture
  deriving DecidableEq, Repr

inductive Op where
  /-- Fork a named branch. -/
  | fork (source : Nat) (durability : Durability)
  /-- Commit on any branch, with or without a gesture open over it. -/
  | commit (b : Nat)
  | delete (b : Nat)
  | beginGesture (b : Nat)
  | gestureWrite (g : Nat)
  | adoptGesture (g : Nat)
  | cancelGesture (g : Nat)
  /-- A new incarnation; after a clean close, memory-only branches are gone. -/
  | reopen (clean : Bool)
  | durableDispatch (b : Nat)
  | acquireLease (b : Nat)
  deriving DecidableEq, Repr

def upd (m : Nat → Option Branch) (b : Nat) (v : Option Branch) : Nat → Option Branch :=
  fun x => if x = b then v else m x

def openOver (s : State) (b : Nat) (d : Branch) : State :=
  { s with
    branches := upd (upd s.branches b (some { d with openGesture := some s.nextBranch }))
      s.nextBranch (some ⟨.memoryOnly, none, some b, d.head⟩)
    nextBranch := s.nextBranch + 1 }

def advance (s : State) (b : Nat) (d : Branch) : State :=
  { s with
    branches := upd s.branches b (some { d with head := s.nextCommit })
    nextCommit := s.nextCommit + 1 }

/-- Adoption: the parent moves to one new commit and the child is gone. -/
def adopted (s : State) (g p : Nat) (d : Branch) : State :=
  { s with
    branches := upd (upd s.branches p (some { d with openGesture := none, head := s.nextCommit })) g none
    nextCommit := s.nextCommit + 1 }

/-- Removal of a branch; a parent still there forgets it. -/
def removed (s : State) (g : Nat) (parent : Option Nat) : State :=
  { s with branches := fun x =>
      if x = g then none
      else if parent = some x then (s.branches x).map ({ · with openGesture := none })
      else s.branches x }

/-- A new incarnation sweeps the gestures of the one before it. -/
def survives (clean : Bool) (d : Branch) : Option Branch :=
  if d.gestureOf.isSome || (clean && d.durability == .memoryOnly) then none
  else some { d with openGesture := none }

def reopened (s : State) (clean : Bool) : State :=
  { s with branches := fun x => (s.branches x).bind (survives clean) }

def emit (s : State) (kind : Outbound) (b : Nat) (d : Branch) : State :=
  { s with emitted := ⟨kind, b, d⟩ :: s.emitted }

def onBranch (s : State) (b : Nat) (k : Branch → Except Refusal State) : Except Refusal State :=
  match s.branches b with
  | none => .error .unknownBranch
  | some d => k d

def onGesture (s : State) (g : Nat) (k : Branch → Nat → Except Refusal State) : Except Refusal State :=
  onBranch s g fun d =>
    match d.gestureOf with
    | none => .error .notAGesture
    | some p => k d p

def attempt (rule : Rule) (s : State) : Op → Except Refusal State
  | .fork b durability => onBranch s b fun d =>
      .ok { s with
        branches := upd s.branches s.nextBranch (some ⟨durability, none, none, d.head⟩)
        nextBranch := s.nextBranch + 1 }
  | .commit b => onBranch s b fun d => .ok (advance s b d)
  | .delete b => onBranch s b fun d =>
      if b = MAIN then .error .mainBranch
      else if d.openGesture.isSome then .error .gestureActive
      else .ok (removed s b d.gestureOf)
  | .beginGesture b => onBranch s b fun d =>
      if d.openGesture.isSome then .error .gestureActive else .ok (openOver s b d)
  | .gestureWrite g => onGesture s g fun d _ => .ok (advance s g d)
  | .adoptGesture g => onGesture s g fun _ p => onBranch s p fun d =>
      if d.openGesture = some g then .ok (adopted s g p d) else .error .headMoved
  | .cancelGesture g => onGesture s g fun _ p => .ok (removed s g (some p))
  | .reopen clean => .ok (reopened s clean)
  | .durableDispatch b => onBranch s b fun d =>
      if rule d then .error .speculativeEffect else .ok (emit s .effect b d)
  | .acquireLease b => onBranch s b fun d =>
      if rule d then .error .effectPosture
      else if b = MAIN then .ok (emit s .lease b d)
      else .error .unknownEntity

def step (rule : Rule) (s : State) (op : Op) : State :=
  match attempt rule s op with
  | .ok next => next
  | .error _ => s

def refusal (rule : Rule) (s : State) (op : Op) : Option Refusal :=
  match attempt rule s op with
  | .ok _ => none
  | .error r => some r

def runFrom (rule : Rule) (s : State) (ops : List Op) : State := ops.foldl (step rule) s

def run (rule : Rule) (ops : List Op) : State := runFrom rule init ops

/-- The inductive invariant of the production rule. -/
structure Good (s : State) : Prop where
  main : ∃ m, s.branches MAIN = some m ∧ m.durability = .powerLossDurable ∧ m.gestureOf = none
  bound : ∀ b d, s.branches b = some d → b < s.nextBranch
  above : ∀ b d p, s.branches b = some d → d.gestureOf = some p → p < s.nextBranch
  memory : ∀ b d p, s.branches b = some d → d.gestureOf = some p → d.durability = .memoryOnly
  child : ∀ p d g, s.branches p = some d → d.openGesture = some g →
    ∃ c, s.branches g = some c ∧ c.gestureOf = some p
  parent : ∀ g c p d, s.branches g = some c → c.gestureOf = some p → s.branches p = some d →
    d.openGesture = some g
  sent : ∀ e ∈ s.emitted, isSpeculative e.source = false

theorem good_init : Good init := by
  constructor <;> simp [init]
  all_goals grind

theorem good_fork {s : State} (g : Good s) (durability : Durability) (head : Nat) :
    Good { s with
      branches := upd s.branches s.nextBranch (some ⟨durability, none, none, head⟩)
      nextBranch := s.nextBranch + 1 } := by
  obtain ⟨main, bound, above, memory, child, parent, sent⟩ := g
  constructor <;> simp only [upd] <;> grind

theorem good_advance {s : State} (g : Good s) {b : Nat} {d : Branch} (h : s.branches b = some d) :
    Good (advance s b d) := by
  obtain ⟨main, bound, above, memory, child, parent, sent⟩ := g
  constructor <;> simp only [advance, upd] <;> grind

theorem good_openOver {s : State} (g : Good s) {b : Nat} {d : Branch}
    (h : s.branches b = some d) (none_open : d.openGesture = none) : Good (openOver s b d) := by
  obtain ⟨main, bound, above, memory, child, parent, sent⟩ := g
  have hb := bound b d h
  have fresh : s.branches s.nextBranch = none := by
    cases e : s.branches s.nextBranch with
    | none => rfl
    | some x => exact absurd (bound _ _ e) (Nat.lt_irrefl _)
  constructor <;> simp only [openOver, upd] <;> grind

theorem good_adopted {s : State} (g : Good s) {c p : Nat} {d x : Branch}
    (hx : s.branches c = some x) (hp : x.gestureOf = some p) (h : s.branches p = some d) :
    Good (adopted s c p d) := by
  obtain ⟨main, bound, above, memory, child, parent, sent⟩ := g
  constructor <;> simp only [adopted, upd]
  case child =>
    intro q e k hq hk
    have nc : q ≠ c := by grind
    have old : ∃ e', s.branches q = some e' ∧ e'.openGesture = some k ∧ q ≠ p := by grind
    obtain ⟨e', he', hk', np⟩ := old
    obtain ⟨y, hy, hyq⟩ := child q e' k he' hk'
    have kc : k ≠ c := by grind
    by_cases kp : k = p
    · subst kp
      exact ⟨_, by rw [ite_eq_right kc, ite_eq_left rfl], by grind⟩
    · exact ⟨y, by rw [ite_eq_right kc, ite_eq_right kp]; exact hy, hyq⟩
  all_goals grind

theorem removed_cases {s : State} {b x : Nat} {o : Option Nat} {e : Branch}
    (h : (removed s b o).branches x = some e) :
    x ≠ b ∧ ∃ d, s.branches x = some d ∧ e.durability = d.durability ∧ e.gestureOf = d.gestureOf ∧
      ((o = some x ∧ e.openGesture = none) ∨ (o ≠ some x ∧ e.openGesture = d.openGesture)) := by
  simp only [removed] at h
  split at h
  · simp at h
  · next ne =>
    refine ⟨ne, ?_⟩
    split at h
    · next own =>
      obtain ⟨d, hd, rfl⟩ := Option.map_eq_some_iff.mp h
      exact ⟨d, hd, rfl, rfl, .inl ⟨own, rfl⟩⟩
    · next other => exact ⟨e, h, rfl, rfl, .inr ⟨other, rfl⟩⟩

theorem removed_keeps {s : State} {b x : Nat} {d : Branch} (o : Option Nat) (ne : x ≠ b)
    (h : s.branches x = some d) :
    ∃ e, (removed s b o).branches x = some e ∧ e.durability = d.durability ∧
      e.gestureOf = d.gestureOf := by
  simp only [removed, ne, ite_false]
  split
  · exact ⟨{ d with openGesture := none }, by rw [h]; rfl, rfl, rfl⟩
  · exact ⟨d, h, rfl, rfl⟩

theorem good_removed {s : State} (g : Good s) {b : Nat} {d : Branch} (h : s.branches b = some d)
    (ne : b ≠ MAIN) : Good (removed s b d.gestureOf) where
  main := by
    obtain ⟨m, hm, m1, m2⟩ := g.main
    obtain ⟨e, he, e1, e2⟩ := removed_keeps d.gestureOf (Ne.symm ne) hm
    exact ⟨e, he, e1.trans m1, e2.trans m2⟩
  bound := by
    intro x e hx
    obtain ⟨_, d', hd, _⟩ := removed_cases hx
    exact g.bound x d' hd
  above := by
    intro x e p hx hp
    obtain ⟨_, d', hd, _, same, _⟩ := removed_cases hx
    exact g.above x d' p hd (same ▸ hp)
  memory := by
    intro x e p hx hp
    obtain ⟨_, d', hd, dur, same, _⟩ := removed_cases hx
    exact dur.trans (g.memory x d' p hd (same ▸ hp))
  child := by
    intro x e k hx hk
    obtain ⟨nx, d', hd, _, _, own | ⟨other, same⟩⟩ := removed_cases hx
    · rw [own.2] at hk; simp at hk
    · obtain ⟨c, hc, hp⟩ := g.child x d' k hd (same ▸ hk)
      have nk : k ≠ b := by
        intro e; subst e
        rw [h] at hc; cases hc; exact other hp
      obtain ⟨e', he, _, e2⟩ := removed_keeps d.gestureOf nk hc
      exact ⟨e', he, e2.trans hp⟩
  parent := by
    intro k c p e hk hp he
    obtain ⟨nk, c', hc, _, same, _⟩ := removed_cases hk
    obtain ⟨_, d', hd, _, _, own⟩ := removed_cases he
    have was := g.parent k c' p d' hc (same ▸ hp) hd
    cases own with
    | inl own => exact absurd (Option.some.inj ((g.parent b d p d' h own.1 hd).symm.trans was)) (Ne.symm nk)
    | inr other => exact other.2.trans was
  sent := g.sent

theorem reopened_cases {s : State} {clean : Bool} {x : Nat} {e : Branch}
    (h : (reopened s clean).branches x = some e) :
    ∃ d, s.branches x = some d ∧ e.gestureOf = none ∧ e.openGesture = none := by
  simp only [reopened, Option.bind_eq_some_iff] at h
  obtain ⟨d, hd, hs⟩ := h
  unfold survives at hs
  split at hs
  · simp at hs
  · next out =>
    simp only [Option.some.injEq] at hs
    subst hs
    exact ⟨d, hd, by simp_all, rfl⟩

theorem reopened_keeps {s : State} (clean : Bool) {x : Nat} {d : Branch} (h : s.branches x = some d)
    (durable : d.durability = .powerLossDurable) (plain : d.gestureOf = none) :
    (reopened s clean).branches x = some { d with openGesture := none } := by
  simp [reopened, survives, h, durable, plain]

theorem good_reopened {s : State} (g : Good s) (clean : Bool) : Good (reopened s clean) where
  main := by
    obtain ⟨m, hm, m1, m2⟩ := g.main
    exact ⟨_, reopened_keeps clean hm m1 m2, m1, m2⟩
  bound := by
    intro x e hx
    obtain ⟨d, hd, _⟩ := reopened_cases hx
    exact g.bound x d hd
  above := by
    intro x e p hx hp
    obtain ⟨_, _, no, _⟩ := reopened_cases hx
    rw [no] at hp; simp at hp
  memory := by
    intro x e p hx hp
    obtain ⟨_, _, no, _⟩ := reopened_cases hx
    rw [no] at hp; simp at hp
  child := by
    intro x e k hx hk
    obtain ⟨_, _, _, no⟩ := reopened_cases hx
    rw [no] at hk; simp at hk
  parent := by
    intro k c p e hk hp _
    obtain ⟨_, _, no, _⟩ := reopened_cases hk
    rw [no] at hp; simp at hp
  sent := g.sent

theorem good_emit {s : State} (g : Good s) {kind : Outbound} {b : Nat} {d : Branch}
    (h : isSpeculative d = false) : Good (emit s kind b d) := by
  obtain ⟨main, bound, above, memory, child, parent, sent⟩ := g
  constructor <;> simp only [emit] <;> grind

/-- A gesture is never main. -/
theorem gesture_not_main {s : State} (g : Good s) {c p : Nat} {x : Branch}
    (hx : s.branches c = some x) (hp : x.gestureOf = some p) : c ≠ MAIN := by
  obtain ⟨m, hm, _, hn⟩ := g.main
  grind

theorem good_attempt {s next : State} (g : Good s) (op : Op)
    (h : attempt isSpeculative s op = .ok next) : Good next := by
  cases op <;> simp only [attempt, onBranch, onGesture] at h
  case fork b durability =>
    split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
    subst h; exact good_fork g _ _
  case commit b =>
    split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
    subst h; exact good_advance g (by assumption)
  case delete b =>
    split at h
    · simp at h
    · split at h
      · simp at h
      · split at h
        · simp at h
        · simp only [Except.ok.injEq] at h
          subst h; exact good_removed g (by assumption) (by assumption)
  case beginGesture b =>
    split at h
    · simp at h
    · split at h
      · simp at h
      · simp only [Except.ok.injEq] at h
        subst h; exact good_openOver g (by assumption) (by simp_all)
  case gestureWrite b =>
    split at h
    · simp at h
    · split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
      subst h; exact good_advance g (by assumption)
  case adoptGesture b =>
    split at h
    · simp at h
    · split at h
      · simp at h
      · split at h
        · simp at h
        · split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
          subst h; exact good_adopted g (by assumption) (by assumption) (by assumption)
  case cancelGesture b =>
    split at h
    · simp at h
    · next x hx =>
      split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
      next p hp =>
        subst h; rw [← hp]; exact good_removed g hx (gesture_not_main g hx hp)
  case reopen clean =>
    simp only [Except.ok.injEq] at h
    subst h; exact good_reopened g clean
  case durableDispatch b =>
    split at h
    · simp at h
    · split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
      subst h; exact good_emit g (by simp_all)
  case acquireLease b =>
    split at h
    · simp at h
    · split at h
      · simp at h
      · split at h <;> simp only [Except.ok.injEq, reduceCtorEq] at h
        subst h; exact good_emit g (by simp_all)

theorem good_step {s : State} (g : Good s) (op : Op) : Good (step isSpeculative s op) := by
  unfold step
  split
  · next h => exact good_attempt g op h
  · exact g

theorem good_runFrom : ∀ (ops : List Op) {s : State}, Good s → Good (runFrom isSpeculative s ops)
  | [], _, g => g
  | op :: ops, _, g => good_runFrom ops (good_step g op)

theorem reachable_good (ops : List Op) : Good (run isSpeculative ops) := good_runFrom ops good_init

/-- A branch that is there, durable and no gesture. -/
def PlainDurable (x : Option Branch) : Prop :=
  ∃ d, x = some d ∧ d.durability = .powerLossDurable ∧ d.gestureOf = none

def Settled (s : State) (b : Nat) : Prop := PlainDurable (s.branches b)

theorem plain_upd {m : Nat → Option Branch} {x b : Nat} {v : Option Branch}
    (h : PlainDurable (m b)) (hv : b = x → PlainDurable v) : PlainDurable (upd m x v b) := by
  unfold upd
  split
  · next e => exact hv e
  · exact h

theorem settled_attempt {s next : State} (g : Good s) {b : Nat} (h : Settled s b) (op : Op)
    (keeps : b = MAIN ∨ op ≠ .delete b) (ok : attempt isSpeculative s op = .ok next) :
    Settled next b := by
  have was := h
  obtain ⟨d, hd, durable, plain⟩ := h
  have old : b ≠ s.nextBranch := Nat.ne_of_lt (g.bound b d hd)
  have gone : ∀ x o, b ≠ x → Settled (removed s x o) b := by
    intro x o ne
    obtain ⟨e, he, e1, e2⟩ := removed_keeps o ne hd
    exact ⟨e, he, e1.trans durable, e2.trans plain⟩
  have moved : ∀ x c, s.branches x = some c → Settled (advance s x c) b := by
    intro x c hx
    refine plain_upd was fun e => ?_
    subst e; rw [hd] at hx; cases hx
    exact ⟨_, rfl, durable, plain⟩
  cases op <;> simp only [attempt, onBranch, onGesture] at ok
  case reopen clean =>
    simp only [Except.ok.injEq] at ok
    subst ok; exact ⟨_, reopened_keeps clean hd durable plain, durable, plain⟩
  case delete => split at ok <;> grind
  case cancelGesture => split at ok <;> grind
  case commit => split at ok <;> grind
  case gestureWrite => split at ok <;> grind
  case fork =>
    split at ok <;> simp only [Except.ok.injEq, reduceCtorEq] at ok
    subst ok; exact plain_upd was fun e => absurd e old
  case beginGesture x =>
    split at ok
    · simp at ok
    · next c hx =>
      split at ok <;> simp only [Except.ok.injEq, reduceCtorEq] at ok
      subst ok
      refine plain_upd (plain_upd was fun e => ?_) fun e => absurd e old
      subst e; rw [hd] at hx; cases hx
      exact ⟨_, rfl, durable, plain⟩
  case adoptGesture x =>
    split at ok
    · simp at ok
    · next c hc =>
      split at ok
      · simp at ok
      · split at ok
        · simp at ok
        · next hx =>
          split at ok <;> simp only [Except.ok.injEq, reduceCtorEq] at ok
          subst ok
          refine plain_upd (plain_upd was fun e => ?_) fun e => ?_
          · subst e; rw [hd] at hx; cases hx
            exact ⟨_, rfl, durable, plain⟩
          · subst e; rw [hd] at hc; cases hc; simp_all
  case durableDispatch =>
    split at ok
    · simp at ok
    · split at ok <;> simp only [Except.ok.injEq, reduceCtorEq] at ok
      subst ok; exact was
  case acquireLease =>
    split at ok
    · simp at ok
    · split at ok
      · simp at ok
      · split at ok <;> simp only [Except.ok.injEq, reduceCtorEq] at ok
        subst ok; exact was

theorem settled_step {s : State} (g : Good s) {b : Nat} (h : Settled s b) (op : Op)
    (keeps : b = MAIN ∨ op ≠ .delete b) : Settled (step isSpeculative s op) b := by
  unfold step
  split
  · next ok => exact settled_attempt g h op keeps ok
  · exact h

theorem settled_runFrom {b : Nat} : ∀ (ops : List Op) {s : State}, Good s → Settled s b →
    (b = MAIN ∨ ∀ op ∈ ops, op ≠ .delete b) → Settled (runFrom isSpeculative s ops) b
  | [], _, _, h, _ => h
  | op :: ops, _, g, h, keeps =>
    settled_runFrom ops (good_step g op)
      (settled_step g h op (keeps.imp_right fun all => all op (List.mem_cons_self ..)))
      (keeps.imp_right fun all x hx => all x (List.mem_cons_of_mem _ hx))

theorem settled_main : Settled init MAIN := ⟨_, rfl, rfl, rfl⟩

/-- **An open child gesture never makes its parent speculative.** From any
reachable state where `b` is a durable branch and no gesture, every later
interleaving that does not delete `b` leaves it there and not speculative:
dispatch on it is admitted, and a lease is never refused for posture. On main,
which nothing deletes, both are always admitted. -/
theorem parent_remains_nonspeculative (before after : List Op) (b : Nat) (d : Branch)
    (there : (run isSpeculative before).branches b = some d)
    (durable : d.durability = .powerLossDurable) (plain : d.gestureOf = none)
    (kept : b = MAIN ∨ ∀ op ∈ after, op ≠ .delete b) :
    (∃ e, (run isSpeculative (before ++ after)).branches b = some e ∧ isSpeculative e = false) ∧
    refusal isSpeculative (run isSpeculative (before ++ after)) (.durableDispatch b) = none ∧
    refusal isSpeculative (run isSpeculative (before ++ after)) (.acquireLease b) ≠
      some .effectPosture ∧
    refusal isSpeculative (run isSpeculative (before ++ after)) (.durableDispatch MAIN) = none ∧
    refusal isSpeculative (run isSpeculative (before ++ after)) (.acquireLease MAIN) = none := by
  have split : run isSpeculative (before ++ after) =
      runFrom isSpeculative (run isSpeculative before) after := by
    simp only [run, runFrom, List.foldl_append]
  obtain ⟨e, he, h1, h2⟩ : Settled (run isSpeculative (before ++ after)) b := by
    rw [split]
    exact settled_runFrom after (reachable_good before) ⟨d, there, durable, plain⟩ kept
  obtain ⟨m, hm, m1, m2⟩ := settled_runFrom (before ++ after) good_init settled_main (.inl rfl)
  have not_spec : isSpeculative e = false := by simp [isSpeculative, h1, h2]
  have main_not : isSpeculative m = false := by simp [isSpeculative, m1, m2]
  have hm' : (run isSpeculative (before ++ after)).branches MAIN = some m := hm
  refine ⟨⟨e, he, not_spec⟩, ?_, ?_, ?_, ?_⟩
  · simp [refusal, attempt, onBranch, he, not_spec]
  · by_cases hb : b = MAIN
    · subst hb; simp [refusal, attempt, onBranch, hm', main_not]
    · simp [refusal, attempt, onBranch, he, not_spec, hb]
  · simp [refusal, attempt, onBranch, hm', main_not]
  · simp [refusal, attempt, onBranch, hm', main_not]

/-- **Every open gesture is speculative.** In every reachable state a gesture
branch is memory-only, speculative, and refused both dispatch and leases; the
gesture recorded open over a branch is there and is that branch's gesture; and
nothing was ever sent from a branch that was speculative at the time. -/
theorem gesture_child_is_speculative (ops : List Op) :
    (∀ g d p, (run isSpeculative ops).branches g = some d → d.gestureOf = some p →
      d.durability = .memoryOnly ∧ isSpeculative d = true ∧
      refusal isSpeculative (run isSpeculative ops) (.durableDispatch g) = some .speculativeEffect ∧
      refusal isSpeculative (run isSpeculative ops) (.acquireLease g) = some .effectPosture) ∧
    (∀ b d g, (run isSpeculative ops).branches b = some d → d.openGesture = some g →
      ∃ c, (run isSpeculative ops).branches g = some c ∧ c.gestureOf = some b) ∧
    (∀ e ∈ (run isSpeculative ops).emitted, isSpeculative e.source = false) := by
  have g := reachable_good ops
  refine ⟨?_, g.child, g.sent⟩
  intro b d p hd hp
  have spec : isSpeculative d = true := by simp [isSpeculative, hp]
  exact ⟨g.memory b d p hd hp, spec, by simp [refusal, attempt, onBranch, hd, spec],
    by simp [refusal, attempt, onBranch, hd, spec]⟩

/-- **The inverted check blocks the parent.** Open a gesture over any durable
branch of any reachable state: the inverted check then refuses both dispatch
and leases on that branch as speculative, while the production check still
admits the dispatch. On a fresh home one gesture over main is enough, and it
blocks main until it closes. -/
theorem inverted_gesture_check_blocks_parent :
    (∀ (ops : List Op) (b : Nat) (d : Branch), (run isSpeculative ops).branches b = some d →
      d.durability = .powerLossDurable → d.gestureOf = none → d.openGesture = none →
      refusal invertedSpeculative (run isSpeculative (ops ++ [.beginGesture b]))
        (.durableDispatch b) = some .speculativeEffect ∧
      refusal invertedSpeculative (run isSpeculative (ops ++ [.beginGesture b]))
        (.acquireLease b) = some .effectPosture ∧
      refusal isSpeculative (run isSpeculative (ops ++ [.beginGesture b]))
        (.durableDispatch b) = none) ∧
    refusal invertedSpeculative (run invertedSpeculative []) (.durableDispatch MAIN) = none ∧
    refusal invertedSpeculative (run invertedSpeculative [.beginGesture MAIN])
      (.durableDispatch MAIN) = some .speculativeEffect ∧
    refusal invertedSpeculative (run invertedSpeculative [.beginGesture MAIN])
      (.acquireLease MAIN) = some .effectPosture ∧
    refusal invertedSpeculative (run invertedSpeculative [.beginGesture MAIN, .cancelGesture 1])
      (.durableDispatch MAIN) = none := by
  refine ⟨?_, by decide, by decide, by decide, by decide⟩
  intro ops b d hd durable plain idle
  have hb := (reachable_good ops).bound b d hd
  have after : (run isSpeculative (ops ++ [.beginGesture b])).branches b =
      some { d with openGesture := some (run isSpeculative ops).nextBranch } := by
    have ne : b ≠ (run isSpeculative ops).nextBranch := Nat.ne_of_lt hb
    have last : run isSpeculative (ops ++ [.beginGesture b]) =
        step isSpeculative (run isSpeculative ops) (.beginGesture b) := by
      simp [run, runFrom]
    rw [last]
    simp [step, attempt, onBranch, hd, idle, openOver, upd, ne]
  refine ⟨?_, ?_, ?_⟩
  · simp [refusal, attempt, onBranch, after, invertedSpeculative]
  · simp [refusal, attempt, onBranch, after, invertedSpeculative]
  · simp [refusal, attempt, onBranch, after, isSpeculative, durable, plain]

/-! ## Part B: schedules and settlement -/

/-- The retry delay, in microseconds. -/
def RETRY : Nat := 250000

/-- The most occurrences one definition catches up on in one tick. -/
def MAX_CATCH_UP : Nat := 1024

/-- What one attempt at a definition's next occurrence does. -/
inductive Attempt where
  | fired
  | idle
  | refused
  | panicked
  | fatal
  deriving DecidableEq, Repr

/-- A schedule and what its successive attempts in one tick would do. -/
structure Definition where
  id : Nat
  attempts : List Attempt
  deriving DecidableEq, Repr

inductive Ending where
  | settled
  | failed
  | fatal
  deriving DecidableEq, Repr

/-- One definition's catch-up: how often it fired and how it ended. -/
def fireOne : Nat → List Attempt → Nat × Ending
  | 0, _ => (0, .settled)
  | _ + 1, [] => (0, .settled)
  | n + 1, a :: rest =>
    match a with
    | .fired => ((fireOne n rest).1 + 1, (fireOne n rest).2)
    | .idle => (0, .settled)
    | .refused => (0, .failed)
    | .panicked => (0, .failed)
    | .fatal => (0, .fatal)

structure Failure where
  schedule : Nat
  fatal : Bool
  deriving DecidableEq, Repr

/-- One tick: per definition reached, how often it fired; and the failures. -/
structure Tick where
  fired : List (Nat × Nat)
  failures : List Failure
  deriving DecidableEq, Repr

/-- Every listed definition in turn; only a fatal error ends the tick. -/
def tick : List Definition → Tick
  | [] => ⟨[], []⟩
  | d :: rest =>
    match fireOne MAX_CATCH_UP d.attempts with
    | (n, .settled) => ⟨(d.id, n) :: (tick rest).fired, (tick rest).failures⟩
    | (n, .failed) => ⟨(d.id, n) :: (tick rest).fired, ⟨d.id, false⟩ :: (tick rest).failures⟩
    | (n, .fatal) => ⟨[(d.id, n)], [⟨d.id, true⟩]⟩

/-- What a definition owes, read off its own attempts alone: the occurrences
before its first attempt that does not fire, up to the catch-up limit. -/
def owed (d : Definition) : Nat :=
  min MAX_CATCH_UP (d.attempts.takeWhile (· == .fired)).length

/-- The error a lane's job returned. `refused` says whether it backs off. -/
inductive Fault where
  | schedules (failures : List Failure)
  | refused (backoff : Bool)
  | fatal
  deriving DecidableEq, Repr

def Fault.isFatal : Fault → Bool
  | .schedules failures => failures.any (·.fatal)
  | .refused _ => false
  | .fatal => true

def Fault.needsBackoff : Fault → Bool
  | .schedules _ => true
  | .refused backoff => backoff
  | .fatal => true

/-- What an outside witness sees, in order. `notified` holds the retry
deadline in force while the observer runs. -/
inductive Mark where
  | anchored (deadline : Nat)
  | notified (schedule : Option Nat) (retryAt : Option Nat)
  | returned
  deriving DecidableEq, Repr

/-- How far the observer of a failure advances the clock. -/
abbrev Observer := Option Nat → Nat

structure Worker where
  clock : Nat
  /-- The backoff in force, none while an attempt is out. -/
  retryAt : Option Nat
  issued : Bool
  running : Bool
  fired : List (Nat × Nat)
  trace : List Mark
  deriving DecidableEq, Repr

def started : Worker := ⟨0, none, false, true, [], []⟩

def notify (obs : Observer) (w : Worker) (schedule : Option Nat) : Worker :=
  { w with clock := w.clock + obs schedule, trace := w.trace ++ [.notified schedule w.retryAt] }

def stopped (w : Worker) : Worker := { w with running := false, trace := w.trace ++ [.returned] }

def reportEach (obs : Observer) : Worker → List Failure → Worker
  | w, [] => w
  | w, f :: rest => if f.fatal then stopped w else reportEach obs (notify obs w (some f.schedule)) rest

/-- Tell the observer each recoverable failure; return a fatal one. -/
def report (obs : Observer) (w : Worker) : Fault → Worker
  | .schedules failures => reportEach obs w failures
  | .refused _ => notify obs w none
  | .fatal => stopped w

/-- Finish the attempt: sample the clock and, for a failure, fix the retry. -/
def settle (w : Worker) (backoff : Bool) : Worker :=
  if backoff then
    { w with issued := false, retryAt := some (w.clock + RETRY),
             trace := w.trace ++ [.anchored (w.clock + RETRY)] }
  else { w with issued := false, retryAt := none }

inductive Order where
  | anchorFirst
  | notifyFirst
  deriving DecidableEq, Repr

def complete (order : Order) (obs : Observer) (w : Worker) : Option Fault → Worker
  | none => settle w false
  | some fault =>
    if fault.isFatal then report obs w fault
    else match order with
      | .anchorFirst => report obs (settle w fault.needsBackoff) fault
      | .notifyFirst => settle (report obs w fault) fault.needsBackoff

def due (w : Worker) : Bool :=
  match w.retryAt with
  | none => true
  | some t => decide (t ≤ w.clock)

inductive WorkEvent where
  | elapse (n : Nat)
  /-- Fire the listed schedules, if the lane is due. -/
  | turn (defs : List Definition) (obs : Observer)
  /-- Any other job of the lane, with the error it returned. -/
  | work (result : Option Fault) (obs : Observer)

def issue (w : Worker) : Worker := { w with issued := true, retryAt := none }

def verdict (t : Tick) : Option Fault :=
  if t.failures.isEmpty then none else some (.schedules t.failures)

def workStep (order : Order) (w : Worker) (e : WorkEvent) : Worker :=
  if w.running then
    match e with
    | .elapse n => { w with clock := w.clock + n }
    | .turn defs obs =>
      if due w then
        complete order obs (issue { w with fired := w.fired ++ (tick defs).fired }) (verdict (tick defs))
      else w
    | .work result obs => if due w then complete order obs (issue w) result else w
  else w

def runWork (order : Order) (events : List WorkEvent) : Worker := events.foldl (workStep order) started

/-- An event in which nothing fatal happens. -/
def WorkEvent.Recoverable : WorkEvent → Prop
  | .elapse _ => True
  | .turn defs _ => ∀ d ∈ defs, Attempt.fatal ∉ d.attempts
  | .work (some fault) _ => fault.isFatal = false
  | .work none _ => True

theorem fireOne_owed : ∀ n attempts,
    (fireOne n attempts).1 = min n (attempts.takeWhile (· == .fired)).length
  | 0, _ => by simp [fireOne]
  | _ + 1, [] => by simp [fireOne]
  | n + 1, a :: rest => by
    cases a <;> simp [fireOne, fireOne_owed n rest]

theorem fireOne_recoverable : ∀ n attempts, Attempt.fatal ∉ attempts →
    (fireOne n attempts).2 ≠ .fatal
  | 0, _, _ => by simp [fireOne]
  | _ + 1, [], _ => by simp [fireOne]
  | n + 1, a :: rest, h => by
    have tail : Attempt.fatal ∉ rest := fun m => h (List.mem_cons_of_mem _ m)
    cases a with
    | fatal => exact absurd (List.mem_cons_self ..) h
    | fired => simpa [fireOne] using fireOne_recoverable n rest tail
    | idle => simp [fireOne]
    | refused => simp [fireOne]
    | panicked => simp [fireOne]

/-- Without a fatal error a tick reaches every definition, each fires what it
owes, and no failure is fatal. -/
theorem tick_isolates : ∀ defs : List Definition, (∀ d ∈ defs, Attempt.fatal ∉ d.attempts) →
    (tick defs).fired = defs.map (fun d => (d.id, owed d)) ∧
    (tick defs).failures.any (·.fatal) = false
  | [], _ => by simp [tick]
  | d :: rest, h => by
    obtain ⟨all, none_fatal⟩ := tick_isolates rest fun x hx => h x (List.mem_cons_of_mem _ hx)
    have count := fireOne_owed MAX_CATCH_UP d.attempts
    have ending := fireOne_recoverable MAX_CATCH_UP d.attempts (h d (List.mem_cons_self ..))
    unfold tick
    split
    · next n e => rw [e] at count; simp_all [owed]
    · next n e => rw [e] at count; simp_all [owed]
    · next n e => rw [e] at ending; exact absurd rfl ending

/-- What reporting leaves alone, and what it appends. -/
theorem reportEach_recoverable (obs : Observer) : ∀ (failures : List Failure) (w : Worker),
    failures.any (·.fatal) = false →
    (reportEach obs w failures).running = w.running ∧
    (reportEach obs w failures).retryAt = w.retryAt ∧
    (reportEach obs w failures).issued = w.issued ∧
    (reportEach obs w failures).fired = w.fired ∧
    w.clock ≤ (reportEach obs w failures).clock ∧
    (reportEach obs w failures).trace =
      w.trace ++ failures.map (fun f => .notified (some f.schedule) w.retryAt)
  | [], w, _ => by simp [reportEach]
  | f :: rest, w, h => by
    simp only [List.any_cons, Bool.or_eq_false_iff] at h
    have ih := reportEach_recoverable obs rest (notify obs w (some f.schedule)) h.2
    simp only [reportEach, h.1, Bool.false_eq_true, ite_false]
    simp only [notify] at ih ⊢
    refine ⟨ih.1, ih.2.1, ih.2.2.1, ih.2.2.2.1, ?_, ?_⟩
    · omega
    · rw [ih.2.2.2.2.2]; simp

theorem reportEach_fatal (obs : Observer) : ∀ (failures : List Failure) (w : Worker),
    failures.any (·.fatal) = true →
    (reportEach obs w failures).running = false ∧
    (reportEach obs w failures).retryAt = w.retryAt ∧
    (reportEach obs w failures).issued = w.issued ∧
    ∃ told, (reportEach obs w failures).trace =
      w.trace ++ told.map (fun id => .notified (some id) w.retryAt) ++ [.returned] ∧
      (∀ id ∈ told, ⟨id, false⟩ ∈ failures) ∧
      (told = [] → (reportEach obs w failures).clock = w.clock)
  | [], w, h => by simp at h
  | f :: rest, w, h => by
    cases hf : f.fatal with
    | true =>
      simp only [reportEach, hf, ite_true, stopped]
      exact ⟨trivial, trivial, trivial, [], by simp⟩
    | false =>
      simp only [List.any_cons, hf, Bool.false_or] at h
      have ih := reportEach_fatal obs rest (notify obs w (some f.schedule)) h
      simp only [reportEach, hf, Bool.false_eq_true, ite_false]
      simp only [notify] at ih ⊢
      obtain ⟨r, t, i, told, trace, from_failures, _⟩ := ih
      refine ⟨r, t, i, f.schedule :: told, ?_, ?_, by simp⟩
      · rw [trace]; simp
      · intro id hid
        cases List.mem_cons.mp hid with
        | inl e =>
          subst e
          have : (⟨f.schedule, false⟩ : Failure) = f := by cases f; simp_all
          rw [this]; exact List.mem_cons_self ..
        | inr e => exact List.mem_cons_of_mem _ (from_failures id e)

/-- The worker between events: running, and never further from its next
attempt than one retry delay. -/
structure Awake (w : Worker) : Prop where
  running : w.running = true
  near : ∀ t, w.retryAt = some t → t ≤ w.clock + RETRY

theorem awake_complete {w : Worker} (running : w.running = true) (obs : Observer)
    (result : Option Fault) (ok : ∀ fault, result = some fault → fault.isFatal = false) :
    Awake (complete .anchorFirst obs w result) ∧
    (complete .anchorFirst obs w result).fired = w.fired := by
  cases result with
  | none => exact ⟨⟨by simp [complete, settle, running], by simp [complete, settle]⟩, by simp [complete, settle]⟩
  | some fault =>
    have recoverable := ok fault rfl
    simp only [complete, recoverable, Bool.false_eq_true, ite_false]
    have base : (settle w fault.needsBackoff).running = true ∧
        (settle w fault.needsBackoff).fired = w.fired ∧
        (settle w fault.needsBackoff).clock = w.clock ∧
        ∀ t, (settle w fault.needsBackoff).retryAt = some t → t = w.clock + RETRY := by
      cases fault.needsBackoff <;> simp [settle, running]
    obtain ⟨r, f, c, n⟩ := base
    cases fault with
    | schedules failures =>
      have told := reportEach_recoverable obs failures
        (settle w (Fault.schedules failures).needsBackoff) recoverable
      simp only [report]
      refine ⟨⟨by rw [told.1, r], fun t h => ?_⟩, by rw [told.2.2.2.1, f]⟩
      rw [told.2.1] at h
      have := n t h
      have := told.2.2.2.2.1
      omega
    | refused backoff =>
      simp only [report, notify]
      refine ⟨⟨r, fun t h => ?_⟩, f⟩
      have := n t h
      simp only
      omega
    | fatal => simp [Fault.isFatal] at recoverable

theorem verdict_recoverable {defs : List Definition} (h : ∀ d ∈ defs, Attempt.fatal ∉ d.attempts) :
    ∀ fault, verdict (tick defs) = some fault → fault.isFatal = false := by
  intro fault e
  unfold verdict at e
  split at e
  · simp at e
  · simp only [Option.some.injEq] at e
    subst e; exact (tick_isolates defs h).2

theorem awake_step {w : Worker} (a : Awake w) {e : WorkEvent} (ok : e.Recoverable) :
    Awake (workStep .anchorFirst w e) := by
  unfold workStep
  rw [ite_eq_left a.running]
  cases e with
  | elapse n => exact ⟨a.running, fun t h => by have := a.near t h; simp only; omega⟩
  | turn defs obs =>
    simp only
    split
    · refine (awake_complete ?_ obs _ (verdict_recoverable ok)).1
      exact a.running
    · exact a
  | work result obs =>
    simp only
    split
    · refine (awake_complete ?_ obs _ ?_).1
      · exact a.running
      · intro fault e; subst e; exact ok
    · exact a

theorem awake_run : ∀ (events : List WorkEvent) {w : Worker}, Awake w →
    (∀ e ∈ events, e.Recoverable) → Awake (events.foldl (workStep .anchorFirst) w)
  | [], _, a, _ => a
  | e :: rest, _, a, h =>
    awake_run rest (awake_step a (h e (List.mem_cons_self ..)))
      fun x hx => h x (List.mem_cons_of_mem _ hx)

/-- **A faulty schedule costs its siblings nothing.** After any run of ticks,
waits and other jobs in which nothing was fatal, however many schedules were
refused or panicked, the worker is running and its next tick is due after at
most one retry delay. That tick, again with any refusals and panics in it,
fires for every listed definition exactly what the definition owes by its own
attempts alone, and the worker runs on. -/
theorem schedule_fault_isolates_healthy (before : List WorkEvent)
    (recoverable : ∀ e ∈ before, e.Recoverable) (defs : List Definition) (obs : Observer)
    (none_fatal : ∀ d ∈ defs, Attempt.fatal ∉ d.attempts) :
    (runWork .anchorFirst before).running = true ∧
    (∀ n, RETRY ≤ n → due (workStep .anchorFirst (runWork .anchorFirst before) (.elapse n)) = true) ∧
    (due (runWork .anchorFirst before) = true →
      (workStep .anchorFirst (runWork .anchorFirst before) (.turn defs obs)).running = true ∧
      (workStep .anchorFirst (runWork .anchorFirst before) (.turn defs obs)).fired =
        (runWork .anchorFirst before).fired ++ defs.map (fun d => (d.id, owed d))) := by
  have a : Awake (runWork .anchorFirst before) :=
    awake_run before ⟨rfl, by simp [started]⟩ recoverable
  refine ⟨a.running, fun n hn => ?_, fun is_due => ⟨(awake_step a (e := .turn defs obs) none_fatal).running, ?_⟩⟩
  · simp only [workStep, a.running, ite_true, due]
    split
    · rfl
    · next t h =>
      have := a.near t h
      simp only [decide_eq_true_eq]; omega
  · simp only [workStep, a.running, ite_true, is_due]
    rw [(awake_complete (by exact rfl) obs _ (verdict_recoverable none_fatal)).2]
    simp [issue, (tick_isolates defs none_fatal).1]

/-- **The retry is anchored before anyone hears of the failure.** Completing
any worker's attempt with a recoverable fault that backs off marks the
deadline first, one delay after the clock the attempt left, and every observer
then runs with that deadline in force, however far it moves the clock. With a
fatal fault no deadline is marked and the retry, the issued attempt and, when
no recoverable sibling was reported first, the clock are as they were; the
fatal error is the last thing the worker does. -/
theorem complete_anchors_before_notify (w : Worker) (obs : Observer) (fault : Fault) :
    (fault.isFatal = false → fault.needsBackoff = true →
      (complete .anchorFirst obs w (some fault)).retryAt = some (w.clock + RETRY) ∧
      (complete .anchorFirst obs w (some fault)).running = w.running ∧
      (complete .anchorFirst obs w (some fault)).issued = false ∧
      ∃ told : List (Option Nat), (complete .anchorFirst obs w (some fault)).trace =
        w.trace ++ .anchored (w.clock + RETRY) ::
          told.map (fun id => .notified id (some (w.clock + RETRY)))) ∧
    (fault.isFatal = true →
      (complete .anchorFirst obs w (some fault)).retryAt = w.retryAt ∧
      (complete .anchorFirst obs w (some fault)).issued = w.issued ∧
      (complete .anchorFirst obs w (some fault)).running = false ∧
      ∃ told, (complete .anchorFirst obs w (some fault)).trace =
        w.trace ++ told.map (fun id => .notified (some id) w.retryAt) ++ [.returned] ∧
        (told = [] → (complete .anchorFirst obs w (some fault)).clock = w.clock)) := by
  constructor
  · intro recoverable backoff
    simp only [complete, recoverable, backoff, Bool.false_eq_true, ite_false]
    cases fault with
    | schedules failures =>
      have told := reportEach_recoverable obs failures (settle w true) recoverable
      simp only [report]
      refine ⟨by rw [told.2.1]; simp [settle], by rw [told.1]; simp [settle],
        by rw [told.2.2.1]; simp [settle], failures.map (fun f => some f.schedule), ?_⟩
      rw [told.2.2.2.2.2]; simp [settle]
    | refused b => exact ⟨rfl, rfl, rfl, [none], by simp [report, notify, settle]⟩
    | fatal => simp [Fault.isFatal] at recoverable
  · intro fatal
    simp only [complete, fatal, ite_true]
    cases fault with
    | schedules failures =>
      obtain ⟨r, t, i, told, trace, _, clock⟩ := reportEach_fatal obs failures w fatal
      exact ⟨t, i, r, told, trace, clock⟩
    | refused b => simp [Fault.isFatal] at fatal
    | fatal => exact ⟨rfl, rfl, rfl, [], by simp [report, stopped]⟩

/-- A schedule that is refused once, then nothing. -/
def oneRefusal : List Definition := [⟨1, [.refused]⟩]

/-- An observer that waits out the retry delay it was just told about. -/
def waitsOneDelay : Observer := fun _ => RETRY

/-- **Notifying first breaks the backoff.** Told before the anchor, every
observer of a first failure runs with no retry in force; an observer that then
moves the clock by one full delay finds the lane still not due, because the
deadline is fixed from the clock it moved. In the production order the same
observer sees the deadline and leaves the lane due. -/
theorem notify_before_anchor_breaks_backoff :
    (∀ (w : Worker) (obs : Observer) (schedule : Nat), w.retryAt = none →
      (complete .notifyFirst obs w (some (.schedules [⟨schedule, false⟩]))).trace =
        w.trace ++ [.notified (some schedule) none,
          .anchored (w.clock + obs (some schedule) + RETRY)]) ∧
    (runWork .notifyFirst [.turn oneRefusal waitsOneDelay]).trace =
      [.notified (some 1) none, .anchored (RETRY + RETRY)] ∧
    due (runWork .notifyFirst [.turn oneRefusal waitsOneDelay]) = false ∧
    (runWork .anchorFirst [.turn oneRefusal waitsOneDelay]).trace =
      [.anchored RETRY, .notified (some 1) (some RETRY)] ∧
    due (runWork .anchorFirst [.turn oneRefusal waitsOneDelay]) = true := by
  refine ⟨?_, by decide, by decide, by decide, by decide⟩
  intro w obs schedule idle
  simp [complete, Fault.isFatal, Fault.needsBackoff, report, reportEach, notify, settle, idle]

/-! ## Executable vectors -/

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | _ + 1, [] => []
  | n + 1, flat => flat.take width :: rowsWithin width n (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) := rowsWithin width flat.length flat

def refusalCode : Option Refusal → Nat
  | none => 0
  | some .unknownBranch => 1
  | some .unknownEntity => 2
  | some .notAGesture => 3
  | some .gestureActive => 4
  | some .headMoved => 5
  | some .mainBranch => 6
  | some .speculativeEffect => 7
  | some .effectPosture => 8

def opOf (op b : Nat) : Op :=
  match op with
  | 0 => .fork b .powerLossDurable
  | 1 => .fork b .memoryOnly
  | 2 => .commit b
  | 3 => .delete b
  | 4 => .beginGesture b
  | 5 => .gestureWrite b
  | 6 => .adoptGesture b
  | 7 => .cancelGesture b
  | 8 => .reopen (b == 1)
  | 9 => .durableDispatch b
  | _ => .acquireLease b

def optionCode : Option Nat → Nat
  | none => 0
  | some n => n + 1

/-- How branch `b` reads: 0 when gone, 1 when settled, 2 when speculative. -/
def posture (s : State) (b : Nat) : Nat :=
  match s.branches b with
  | none => 0
  | some d => if isSpeculative d then 2 else 1

/-- The refusal, main's head and open gesture, the posture of branches 0 to 4
and how many things have been sent. -/
def observe (s : State) (op : Op) : List Nat :=
  let next := step isSpeculative s op
  let main := next.branches MAIN
  [refusalCode (refusal isSpeculative s op), optionCode (main.map (·.head)),
    optionCode (main.bind (·.openGesture)), posture next 0, posture next 1, posture next 2,
    posture next 3, posture next 4, next.emitted.length]

def replayGestures : State → List (List Nat) → Bool
  | _, [] => true
  | s, (op :: b :: expected) :: rest =>
    observe s (opOf op b) == expected && replayGestures (step isSpeculative s (opOf op b)) rest
  | _, _ => false

/-- Operation and branch, then what `observe` must read. -/
def gestureVector : Array Nat :=
  #[4, 0,   0, 1, 2, 1, 2, 0, 0, 0, 0,
    9, 0,   0, 1, 2, 1, 2, 0, 0, 0, 1,
    10, 0,  0, 1, 2, 1, 2, 0, 0, 0, 2,
    9, 1,   7, 1, 2, 1, 2, 0, 0, 0, 2,
    10, 1,  8, 1, 2, 1, 2, 0, 0, 0, 2,
    5, 1,   0, 1, 2, 1, 2, 0, 0, 0, 2,
    4, 0,   4, 1, 2, 1, 2, 0, 0, 0, 2,
    2, 0,   0, 3, 2, 1, 2, 0, 0, 0, 2,
    4, 1,   0, 3, 2, 1, 2, 2, 0, 0, 2,
    6, 1,   0, 4, 0, 1, 0, 2, 0, 0, 2,
    6, 2,   1, 4, 0, 1, 0, 2, 0, 0, 2,
    9, 2,   7, 4, 0, 1, 0, 2, 0, 0, 2,
    7, 2,   0, 4, 0, 1, 0, 0, 0, 0, 2,
    0, 0,   0, 4, 0, 1, 0, 0, 1, 0, 2,
    4, 3,   0, 4, 0, 1, 0, 0, 1, 2, 2,
    9, 3,   0, 4, 0, 1, 0, 0, 1, 2, 3,
    10, 3,  2, 4, 0, 1, 0, 0, 1, 2, 3,
    3, 3,   4, 4, 0, 1, 0, 0, 1, 2, 3,
    8, 0,   0, 4, 0, 1, 0, 0, 1, 0, 3,
    7, 4,   1, 4, 0, 1, 0, 0, 1, 0, 3,
    7, 3,   3, 4, 0, 1, 0, 0, 1, 0, 3,
    3, 3,   0, 4, 0, 1, 0, 0, 0, 0, 3,
    3, 0,   6, 4, 0, 1, 0, 0, 0, 0, 3,
    1, 0,   0, 4, 0, 1, 0, 0, 0, 0, 3,
    9, 5,   7, 4, 0, 1, 0, 0, 0, 0, 3,
    10, 5,  8, 4, 0, 1, 0, 0, 0, 0, 3,
    8, 1,   0, 4, 0, 1, 0, 0, 0, 0, 3,
    9, 5,   1, 4, 0, 1, 0, 0, 0, 0, 3]

/-- Attempts as base-6 digits, the first attempt lowest. -/
def attemptsOf : Nat → Nat → List Attempt
  | 0, _ => []
  | n + 1, code =>
    match code % 6 with
    | 1 => .fired :: attemptsOf n (code / 6)
    | 2 => .idle :: attemptsOf n (code / 6)
    | 3 => .refused :: attemptsOf n (code / 6)
    | 4 => .panicked :: attemptsOf n (code / 6)
    | 5 => .fatal :: attemptsOf n (code / 6)
    | _ => []

/-- A tick of schedules 1 to 3, or a wait. -/
def workOf (kind a b c moved : Nat) : WorkEvent :=
  match kind with
  | 0 => .elapse a
  | _ => .turn [⟨1, attemptsOf 8 a⟩, ⟨2, attemptsOf 8 b⟩, ⟨3, attemptsOf 8 c⟩] (fun _ => moved)

def firedBy (w : Worker) (id : Nat) : Nat := ((w.fired.filter (·.1 == id)).map (·.2)).sum

/-- The clock, the retry in force, whether the worker runs, how often each
schedule has fired and how many marks the trace holds. -/
def observeWork (w : Worker) : List Nat :=
  [w.clock, optionCode w.retryAt, if w.running then 1 else 0,
    firedBy w 1, firedBy w 2, firedBy w 3, w.trace.length]

def replayWork : Worker → List (List Nat) → Bool
  | _, [] => true
  | w, (kind :: a :: b :: c :: moved :: expected) :: rest =>
    let next := workStep .anchorFirst w (workOf kind a b c moved)
    observeWork next == expected && replayWork next rest
  | _, _ => false

/-- Event kind, three arguments and the observer's clock move, then what
`observeWork` must read. Schedule attempts are in `attemptsOf`'s code: 1 fires
once, 7 twice, 19 fires and is refused, 4 panics, 5 is fatal. -/
def workVector : Array Nat :=
  #[1, 1, 7, 2, 0,        0, 0, 1,            1, 2, 0, 0,
    0, 100, 0, 0, 0,      100, 0, 1,          1, 2, 0, 0,
    1, 19, 7, 1, 0,       100, 250101, 1,     2, 4, 1, 2,
    1, 1, 1, 1, 0,        100, 250101, 1,     2, 4, 1, 2,
    0, 250000, 0, 0, 0,   250100, 250101, 1,  2, 4, 1, 2,
    1, 4, 1, 3, 250000,   750100, 500101, 1,  2, 5, 1, 5,
    1, 1, 1, 1, 0,        750100, 0, 1,       3, 6, 2, 5,
    1, 4, 5, 1, 10,       750110, 0, 0,       3, 6, 2, 7,
    0, 5, 0, 0, 0,        750110, 0, 0,       3, 6, 2, 7]

/-- **Non-vacuity.** Both machines compute every listed observation: main
dispatches and leases under an open gesture, the gesture is refused both, it
is adopted with a nested one left behind, cancelled and swept by a reopen, and
a memory-only branch is refused both until a clean close drops it;
schedules fire past a refused and a panicking sibling, back off, recover, and
stop at a fatal error. -/
theorem gesture_and_work_vector :
    replayGestures init (rows 11 gestureVector.toList) = true ∧
    replayWork started (rows 12 workVector.toList) = true := by
  constructor <;> decide +kernel

end GestureAndWorkIsolation
