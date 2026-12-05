/-
Allocation-free scope setup on a request's hot native entries.

Mirrors
  crates/worth-execution/src/backend/meter/activity_cell.rs
                                `ActivityCell::fresh`, `Drop`        -> `fresh`, `release`
  crates/worth-execution/src/authority/memory/lineage.rs
                                `within_parent`                      -> `join`
                                (the unchanged ledger merge)         -> `joinSlow`
                                `resize`, `admit`                    -> `resize`, `check`
                                (the unchanged lineage step)         -> `lineageStep`
  crates/worth-execution/src/backend/meter/cancellation_lineage.rs
                                `with_request`                       -> `withRequest`
                                (the unchanged unconditional link)   -> `withRequestSlow`

Each `TimeM` counts heap allocations, not steps. The cut changes no control a
scope applies; it only stops allocating what a warm scope already had.

Activity cells. A top-level run takes its worker and physical counters from the
thread's vacated cells. `release` vacates a cell only from its last holder and
within the bound; `fresh` resets a reused cell whole:

  * `fresh_counters_are_fresh`, `fresh_independent_of_pool`: whatever the pool
    held, a run starts from fresh counters, so `report_independent_of_pool`:
    its physical report is exactly a fresh-allocation run's;
  * `release_bounded`, `shared_cell_not_vacated`: the bound holds, and a cell
    another holder still reaches is never handed to another run
    (`live_cell_never_reissued`);
  * `release_independent_of_outcome`: a completed, refused, stopped or unwound
    run vacates the same way, so unwinding leaves nothing behind;
  * `warm_fresh_allocates_nothing`: after one release the next run allocates
    no counters;
  * `cell_vector`: the decided trace the Rust activity-cell courts replay.

Serial ledgers. `check` is the unchanged per-ledger admission check. The single-ledger
step locks and updates the one ledger without collecting lock order or guards:

  * `resize_equiv`: every step's outcome (admission, capacity refusal with its
    exact admitted bytes and ancestor, counter overflow) equals the lineage
    step's; `refusal_changes_nothing` holds for both;
  * `single_ledger_allocates_nothing`.

Ledger merge. `join` shares the child's lineage when the parent adds nothing:

  * `join_equiv`, `covered_join_allocates_nothing`.

Cancellation. `withRequest` adds no link for the request already at the head:

  * `with_request_observes_the_same_cancellation`,
    `with_request_same_sources`, `with_request_same_inherited`: cancellation
    observation, the distinct sources a retained view holds, and the charged
    inherited count are the unconditional link's;
  * `nested_same_request_allocates_nothing`.

Controls. `scope_outcome_equiv`: a scope's stop (cancellation, then deadline,
then work ceiling) and memory refusal are decided from limits the cut leaves
equal, so every control decision is unchanged; `warm_scope_allocates_nothing`
composes the four warm paths into a zero-allocation scope setup.

Mutants `mutant_*` show each guard is load-bearing.
-/

-- proof-mirror: crates/worth-execution/src/backend/meter/activity_cell.rs:58-111 sha256:bd2ddee678b8041164aaa844d97958afb273093cbc107df2ce8c52f72ede8c3d
-- proof-mirror: crates/worth-execution/src/authority/memory/lineage.rs:11-26 sha256:67c02f824f36f04db0f1f96ccad676be72cda2507e05f89d460613e583b3fd02
-- proof-mirror: crates/worth-execution/src/authority/memory/lineage.rs:39-64 sha256:e27d04ec679b00cd733f48fe741358311c3db7af39276196cb5c211dd8f8e2e7
-- proof-mirror: crates/worth-execution/src/authority/memory/lineage.rs:81-102 sha256:54e517a410bca832d8927f12398240b56a286f446e461380f54510973bed9781
-- proof-mirror: crates/worth-execution/src/backend/meter/cancellation_lineage.rs:46-57 sha256:5d44bb390f23c22881f32d67febbde634f3390e9c1d3461ed0c36d9bb3cd37e7

namespace ExecutionScopeAllocs

/-- A value and the heap allocations producing it took. -/
structure TimeM (α : Type) where
  val : α
  allocs : Nat

/-! ## Activity cells -/

structure Counters where
  current : Nat
  peak : Nat
  discarded : Nat
deriving DecidableEq, Repr

def Counters.zero : Counters := ⟨0, 0, 0⟩

structure Cell where
  id : Nat
  counters : Counters
deriving DecidableEq, Repr

/-- `VACATED_CELLS`. -/
def bound : Nat := 32

/-- `ActivityCell::fresh`: reuse the last vacated cell reset whole, or
allocate cell `next`. -/
def fresh (pool : List Cell) (next : Nat) : TimeM (Cell × List Cell) :=
  match pool with
  | [] => ⟨(⟨next, Counters.zero⟩, []), 1⟩
  | c :: rest => ⟨({ c with counters := Counters.zero }, rest), 0⟩

/-- `Drop for ActivityCell`: only the last of `holders` vacates, within the bound. -/
def release (pool : List Cell) (c : Cell) (holders : Nat) : List Cell :=
  if holders = 1 ∧ pool.length < bound then c :: pool else pool

theorem fresh_counters_are_fresh (pool : List Cell) (next : Nat) :
    (fresh pool next).val.1.counters = Counters.zero := by
  cases pool <;> rfl

theorem fresh_independent_of_pool (p q : List Cell) (m n : Nat) :
    (fresh p m).val.1.counters = (fresh q n).val.1.counters := by
  rw [fresh_counters_are_fresh, fresh_counters_are_fresh]

/-- What a run does to its counters: enter or leave memory, discard work. -/
inductive Op where
  | enter (bytes : Nat)
  | leave (bytes : Nat)
  | discard (units : Nat)

def step (c : Counters) : Op → Counters
  | .enter b => ⟨c.current + b, max c.peak (c.current + b), c.discarded⟩
  | .leave b => ⟨c.current - b, c.peak, c.discarded⟩
  | .discard u => ⟨c.current, c.peak, c.discarded + u⟩

/-- The physical report a run's counters yield. -/
def report (start : Counters) (ops : List Op) : Nat × Nat :=
  let final := ops.foldl step start
  (final.peak, final.discarded)

theorem report_independent_of_pool (p : List Cell) (n : Nat) (ops : List Op) :
    report (fresh p n).val.1.counters ops = report Counters.zero ops := by
  rw [fresh_counters_are_fresh]

theorem release_bounded (pool : List Cell) (c : Cell) (h : Nat) (hb : pool.length ≤ bound) :
    (release pool c h).length ≤ bound := by
  unfold release
  split
  · rename_i hc; simp only [List.length_cons]; omega
  · exact hb

theorem shared_cell_not_vacated (pool : List Cell) (c : Cell) (h : Nat) (hh : h ≠ 1) :
    release pool c h = pool := by
  simp [release, hh]

/-- A cell a live holder still reaches is never the next run's cell. -/
theorem live_cell_never_reissued (c : Cell) (h n : Nat) (hh : h ≠ 1) (hn : n ≠ c.id) :
    (fresh (release [] c h) n).val.1.id ≠ c.id := by
  rw [shared_cell_not_vacated _ _ _ hh]; exact hn

/-- How a run ended; vacating never reads it. -/
inductive Outcome where
  | completed | refused | stopped | unwound

def finish (_ : Outcome) (pool : List Cell) (c : Cell) (holders : Nat) : List Cell :=
  release pool c holders

theorem release_independent_of_outcome (o p : Outcome) (pool : List Cell) (c : Cell) (h : Nat) :
    finish o pool c h = finish p pool c h := rfl

theorem warm_fresh_allocates_nothing (pool : List Cell) (c : Cell) (n : Nat) :
    (fresh (release pool c 1) n).allocs = 0 := by
  unfold release
  split
  · rfl
  · rename_i hc
    cases pool with
    | nil => simp [bound] at hc
    | cons _ _ => rfl

/-- Thirty-three sole holders releasing in turn. -/
def releaseMany : Nat → List Cell → List Cell
  | 0, pool => pool
  | k + 1, pool => releaseMany k (release pool ⟨k, Counters.zero⟩ 1)

/-- The decided trace the Rust courts
`only_the_last_holder_vacates_and_the_next_run_takes_the_cell_reset` and
`a_thread_vacates_at_most_its_bound_of_cells` replay. -/
theorem cell_vector :
    release [] ⟨0, ⟨5, 9, 3⟩⟩ 2 = [] ∧
    release [] ⟨0, ⟨5, 9, 3⟩⟩ 1 = [⟨0, ⟨5, 9, 3⟩⟩] ∧
    (fresh [⟨0, ⟨5, 9, 3⟩⟩] 1).val = (⟨0, Counters.zero⟩, []) ∧
    (fresh [⟨0, ⟨5, 9, 3⟩⟩] 1).allocs = 0 ∧
    (releaseMany (bound + 1) []).length = bound := by
  decide

/-- Mutant: reuse without resetting leaks the previous run's peak. -/
def freshNoReset (pool : List Cell) (next : Nat) : Cell :=
  match pool with
  | [] => ⟨next, Counters.zero⟩
  | c :: _ => c

theorem mutant_no_reset_leaks :
    report (freshNoReset [⟨0, ⟨0, 9, 3⟩⟩] 1).counters [] ≠ report Counters.zero [] := by
  decide

/-- Mutant: vacating a shared cell hands a live holder's counters to another run. -/
def releaseShared (pool : List Cell) (c : Cell) (_ : Nat) : List Cell := c :: pool

theorem mutant_shared_vacate_reissues :
    (fresh (releaseShared [] ⟨7, Counters.zero⟩ 2) 5).val.1.id = 7 := rfl

/-! ## Serial ledgers -/

structure Ledger where
  ceiling : Option Nat
  charged : Nat
deriving DecidableEq, Repr

/-- `u64::MAX`. -/
def MAX : Nat := 2 ^ 64 - 1

inductive Denial where
  | capacity (requested admitted ancestor : Nat)
  | overflow (requested charged ancestor : Nat)
deriving DecidableEq, Repr

/-- Rust `admit`: whether the ledger at `ancestor` admits moving a hold of `held`
bytes to `want`. -/
def check (l : Ledger) (ancestor held want : Nat) : Option Denial :=
  let charged := l.charged - held
  let counter := if charged + want > MAX then some (.overflow want charged ancestor) else none
  match l.ceiling with
  | some c => if want > c - charged then some (.capacity want (c - charged) ancestor) else counter
  | none => counter

/-- The innermost refusal across a lineage. -/
def firstRefusal : List Ledger → Nat → Nat → Nat → Option Denial
  | [], _, _, _ => none
  | l :: ls, i, held, want =>
    match check l i held want with
    | some d => some d
    | none => firstRefusal ls (i + 1) held want

def apply (ls : List Ledger) (held want : Nat) : List Ledger :=
  ls.map fun l => { l with charged := l.charged - held + want }

inductive Step where
  | refused (d : Denial)
  | admitted (ls : List Ledger)
deriving DecidableEq, Repr

/-- The unchanged lineage step: it collects lock order and guards. -/
def lineageStep (ls : List Ledger) (held want : Nat) : TimeM Step :=
  ⟨match firstRefusal ls 0 held want with
    | some d => .refused d
    | none => .admitted (apply ls held want), 2⟩

/-- `resize`: one ledger is checked and updated in place. -/
def resize (ls : List Ledger) (held want : Nat) : TimeM Step :=
  match ls with
  | [l] =>
    ⟨match check l 0 held want with
      | some d => .refused d
      | none => .admitted [{ l with charged := l.charged - held + want }], 0⟩
  | _ => lineageStep ls held want

theorem resize_equiv (ls : List Ledger) (held want : Nat) :
    (resize ls held want).val = (lineageStep ls held want).val := by
  match ls with
  | [] => rfl
  | [l] =>
    simp only [resize, lineageStep, firstRefusal, apply, List.map]
    cases check l 0 held want <;> rfl
  | _ :: _ :: _ => rfl

/-- The ledgers after a step: a refusal keeps them. -/
def after (ls : List Ledger) (s : Step) : List Ledger :=
  match s with
  | .refused _ => ls
  | .admitted ls' => ls'

theorem refusal_changes_nothing (ls : List Ledger) (held want : Nat) (d : Denial)
    (h : firstRefusal ls 0 held want = some d) :
    after ls (resize ls held want).val = ls := by
  rw [resize_equiv]; simp [lineageStep, h, after]

theorem single_ledger_allocates_nothing (l : Ledger) (held want : Nat) :
    (resize [l] held want).allocs = 0 := rfl

/-- The decided trace `the_single_ledger_step_matches_the_lineage_step` replays. -/
theorem ledger_vector :
    (resize [⟨some 100, 60⟩] 0 50).val = .refused (.capacity 50 40 0) ∧
    (resize [⟨none, 60⟩, ⟨some 100, 60⟩] 0 50).val = .refused (.capacity 50 40 1) ∧
    (resize [⟨some 100, 60⟩] 60 100).val = .admitted [⟨some 100, 100⟩] ∧
    (resize [⟨none, MAX⟩] 0 1).val = .refused (.overflow 1 MAX 0) := by
  decide

/-- Mutant: checking only the innermost ledger misses the parent's ceiling. -/
def resizeHeadOnly (ls : List Ledger) (held want : Nat) : Step :=
  match ls with
  | l :: _ =>
    match check l 0 held want with
    | some d => .refused d
    | none => .admitted (apply ls held want)
  | [] => .admitted []

theorem mutant_head_only_admits_past_the_parent :
    resizeHeadOnly [⟨none, 0⟩, ⟨some 10, 0⟩] 0 20 ≠ (resize [⟨none, 0⟩, ⟨some 10, 0⟩] 0 20).val := by
  decide

/-- Mutant: ignoring the hold being moved refuses a shrink. -/
def checkIgnoringHeld (l : Ledger) (ancestor _held want : Nat) : Option Denial :=
  check l ancestor 0 want

theorem mutant_ignoring_held_refuses_a_shrink :
    checkIgnoringHeld ⟨some 100, 100⟩ 0 100 50 ≠ check ⟨some 100, 100⟩ 0 100 50 := by
  decide

/-! ## Ledger merge -/

/-- The unchanged merge: own ledgers, then each parent ledger not yet held. -/
def joinSlow (own parent : List Nat) : List Nat :=
  parent.foldl (fun acc l => if acc.contains l then acc else acc ++ [l]) own

/-- `within_parent`: a covered parent shares the child's lineage. -/
def join (own parent : List Nat) : TimeM (List Nat) :=
  if parent.all own.contains then ⟨own, 0⟩ else ⟨joinSlow own parent, 2⟩

theorem foldl_covered (own parent : List Nat) (h : parent.all own.contains = true) :
    joinSlow own parent = own := by
  induction parent with
  | nil => rfl
  | cons l ps ih =>
    simp only [List.all_cons, Bool.and_eq_true] at h
    simp only [joinSlow, List.foldl_cons, h.1, ite_true]
    exact ih h.2

theorem join_equiv (own parent : List Nat) : (join own parent).val = joinSlow own parent := by
  unfold join
  split
  · rename_i h; exact (foldl_covered own parent h).symm
  · rfl

theorem covered_join_allocates_nothing (own parent : List Nat)
    (h : parent.all own.contains = true) : (join own parent).allocs = 0 := by
  simp [join, h]

/-- Mutant: always sharing drops an uncovered parent's ledger. -/
theorem mutant_always_shared_drops_the_parent : [1] ≠ joinSlow [1] [2] := by decide

/-! ## Cancellation -/

structure Lineage where
  chain : List Nat
  inherited : Nat
deriving DecidableEq, Repr

/-- The unchanged link: every request source is pushed, sharing the old head. -/
def withRequestSlow (c : Lineage) (t : Nat) : TimeM Lineage :=
  ⟨⟨t :: c.chain, c.inherited + 1⟩, if c.chain = [] then 0 else 1⟩

/-- `with_request`: the request already at the head adds no link. -/
def withRequest (c : Lineage) (t : Nat) : TimeM Lineage :=
  match c.chain with
  | h :: _ => if h = t then ⟨⟨c.chain, c.inherited + 1⟩, 0⟩ else ⟨⟨t :: c.chain, c.inherited + 1⟩, 1⟩
  | [] => ⟨⟨[t], c.inherited + 1⟩, 0⟩

def isCancelled (cancelled : Nat → Bool) (chain : List Nat) : Bool := chain.any cancelled

theorem with_request_observes_the_same_cancellation (cancelled : Nat → Bool) (c : Lineage)
    (t : Nat) :
    isCancelled cancelled (withRequest c t).val.chain =
      isCancelled cancelled (withRequestSlow c t).val.chain := by
  obtain ⟨chain, n⟩ := c
  cases chain with
  | nil => rfl
  | cons h rest =>
    simp only [withRequest, withRequestSlow, isCancelled]
    split
    · rename_i e; subst e; simp [List.any_cons]
    · rfl

theorem with_request_same_sources (c : Lineage) (t x : Nat) :
    x ∈ (withRequest c t).val.chain ↔ x ∈ (withRequestSlow c t).val.chain := by
  obtain ⟨chain, n⟩ := c
  cases chain with
  | nil => exact Iff.rfl
  | cons h rest =>
    simp only [withRequest, withRequestSlow]
    split
    · rename_i e; subst e; simp
    · exact Iff.rfl

theorem with_request_same_inherited (c : Lineage) (t : Nat) :
    (withRequest c t).val.inherited = (withRequestSlow c t).val.inherited := by
  obtain ⟨chain, n⟩ := c
  cases chain with
  | nil => rfl
  | cons h rest => simp only [withRequest, withRequestSlow]; split <;> rfl

theorem nested_same_request_allocates_nothing (rest : List Nat) (n t : Nat) :
    (withRequest ⟨t :: rest, n⟩ t).allocs = 0 := by
  simp [withRequest]

/-- Mutant: dropping every request link once a chain exists misses a distinct
request's cancellation. -/
def withRequestSkipAll (c : Lineage) (t : Nat) : Lineage :=
  match c.chain with
  | [] => ⟨[t], c.inherited + 1⟩
  | _ => ⟨c.chain, c.inherited + 1⟩

theorem mutant_skip_all_misses_a_distinct_cancellation :
    isCancelled (· == 2) (withRequestSkipAll ⟨[1], 0⟩ 2).chain ≠
      isCancelled (· == 2) (withRequestSlow ⟨[1], 0⟩ 2).val.chain := by
  decide

/-! ## Controls -/

/-- What a scope's controls read. The cell a run counts in is not among them. -/
structure Limits where
  ceiling : Option Nat
  deadline : Option Nat
  chain : List Nat
  memory : List Ledger

inductive Stop where
  | cancelled | deadlineElapsed | workCeiling
deriving DecidableEq, Repr

/-- A scope's stop at a checkpoint charging `work` at time `now`: cancellation,
then deadline, then the work ceiling, as `RunLimits::safe_point` and the meter. -/
def stopAt (l : Limits) (cancelled : Nat → Bool) (now work : Nat) : Option Stop :=
  if isCancelled cancelled l.chain then some .cancelled
  else if l.deadline.any (· ≤ now) then some .deadlineElapsed
  else if l.ceiling.any (· < work) then some .workCeiling
  else none

theorem scope_outcome_equiv (ceiling deadline : Option Nat) (memory : List Ledger) (c : Lineage)
    (t : Nat) (cancelled : Nat → Bool) (now work held want : Nat) :
    stopAt ⟨ceiling, deadline, (withRequest c t).val.chain, memory⟩ cancelled now work =
        stopAt ⟨ceiling, deadline, (withRequestSlow c t).val.chain, memory⟩ cancelled now work ∧
      (resize memory held want).val = (lineageStep memory held want).val := by
  refine ⟨?_, resize_equiv memory held want⟩
  simp only [stopAt, with_request_observes_the_same_cancellation]

/-- A warm nested scope of the same serial request: counters from a vacated
cell, a covered memory lineage, the request at the cancellation head, and one
single-ledger admission. -/
theorem warm_scope_allocates_nothing (pool : List Cell) (cell : Cell) (n : Nat) (l : Ledger)
    (rest : List Nat) (k t held want : Nat) :
    (fresh (release pool cell 1) n).allocs + (join [k] [k]).allocs +
        (withRequest ⟨t :: rest, 0⟩ t).allocs + (resize [l] held want).allocs = 0 := by
  rw [warm_fresh_allocates_nothing, covered_join_allocates_nothing _ _ (by simp),
    nested_same_request_allocates_nothing, single_ledger_allocates_nothing]

end ExecutionScopeAllocs
