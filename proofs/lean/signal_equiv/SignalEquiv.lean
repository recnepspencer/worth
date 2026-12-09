/-!
# Incremental settlement equals evaluation from scratch

Model of `worth-signal` settlement. A node's computation reads keys one at
a time (`Comp`), so which keys it reads depends on what it saw: branch
switching is part of the model. A settled node keeps a `Memo`: its output
and the reads, in order, that produced it (production `Slot::deps`).

A commit reports the keys it wrote. Only nodes whose recorded reads touch a
written key are revisited (production: the reverse indexes seed the dirty
cone). A revisited node keeps its memo if every recorded read still holds
(production `still_holds`), and otherwise recomputes and **always** takes the
new reads, even when its output is unchanged (production `Graph::apply`
relinking on cut-off). A node whose output changed counts as written for the
nodes after it.

`settle_equals_scratch`: from the state a from-scratch evaluation left
under the old inputs, settling a commit whose write set covers every changed
input gives exactly the from-scratch evaluation under the new inputs. A
batch of writes is one commit with the union write set, so batched and
one-at-a-time settlement agree with each other through it.

The hypothesis is load-bearing: `unreported_write_is_missed` shows a
commit that does not report a changed input leaves a wrong output. The
production defect the relink guards against is killed concretely:
`keeping_old_reads_on_cut_off_diverges` shows the mutant that keeps the old
reads on an unchanged output settles to a wrong value.

Conformance: `branchSwitchVector` is the output sequence production must
produce for the branch-switch scenario; the Rust suite
(`tests/suite/lean_vectors.rs`) parses it from this file and replays the
scenario through `worth_signal::Graph`.
-/

/- Assumptions & Code-Path Map
System guarantee: settling a commit whose write set covers every changed
input gives exactly the from-scratch evaluation (`settle_equals_scratch`).

Assumptions:
  A1 Only nodes whose recorded reads touch a written key are revisited: the
     reverse indexes seeding the dirty cone (crates/worth-signal/src/graph/
     apply.rs).
  A2 A revisited node keeps its memo only if every recorded read still holds,
     and otherwise always takes the new reads: the verified `still_holds`
     (crates/worth-signal/src/kernel/check.rs) and relinking in `Graph::apply`
     (graph/apply.rs, graph/slot.rs `Slot` deps).
  A3 Environment: every commit reports every input it changed;
     `unreported_write_is_missed` shows this hypothesis is load-bearing.
  Reachability: `branch_switch_vector` is a concrete branch-switch run
  replayed by crates/worth-signal/tests/suite/lean_vectors.rs.

Modeled Rust paths: crates/worth-signal/src/graph/{apply,slot}.rs,
  kernel/check.rs.

Unmodeled Rust paths: async obligations and temporal gates (Quint
  AsyncAndTemporalLifecycle.qnt), effect delivery (crates/worth-signal/src/
  delivery/**), range dependencies over the shared tree
  (composition/relational_signal), concurrency of settlement.
-/

namespace SignalEquiv

inductive Key where
  | input (index : Nat)
  | node (index : Nat)
  deriving DecidableEq, Repr

/-- A computation: an answer, or one read and what to do with the value. -/
inductive Comp where
  | ret (value : Nat)
  | read (key : Key) (next : Nat → Comp)

abbrev Env := Key → Nat

abbrev Trace := List (Key × Nat)

structure Memo where
  value : Nat
  trace : Trace
  deriving DecidableEq, Repr

/-- The output and the reads of running `c` against `env`. -/
def run : Comp → Env → Memo
  | .ret value, _ => ⟨value, []⟩
  | .read key next, env =>
    let rest := run (next (env key)) env
    ⟨rest.value, (key, env key) :: rest.trace⟩

/-- Every recorded read sees the same value in `env` (production `still_holds`). -/
def holds (env : Env) : Trace → Bool
  | [] => true
  | (key, seen) :: rest => env key == seen && holds env rest

/-- A write to `written` reaches the memo through its recorded reads. -/
def touches (written : List Key) (memo : Memo) : Bool :=
  memo.trace.any (fun read => written.contains read.1)

/-- Production: verify, else recompute and always take the new reads. -/
def refresh (c : Comp) (env : Env) (memo : Memo) : Memo :=
  if holds env memo.trace then memo else run c env

/-- The mutant: an unchanged output keeps its old reads. -/
def refreshKeepingReads (c : Comp) (env : Env) (memo : Memo) : Memo :=
  if holds env memo.trace then memo
  else if (run c env).value = memo.value then memo else run c env

def commitWith (step : Comp → Env → Memo → Memo) (c : Comp) (written : List Key) (env : Env)
    (memo : Memo) : Memo :=
  if touches written memo then step c env memo else memo

theorem run_stable (c : Comp) (old new : Env) (h : holds new (run c old).trace = true) :
    run c new = run c old := by
  induction c with
  | ret value => rfl
  | read key next ih =>
    simp only [run, holds, Bool.and_eq_true, beq_iff_eq] at h ⊢
    rw [h.1, ih (old key) h.2]

theorem holds_of_unwritten (env₀ env₁ : Env) (written : List Key) (trace : Trace)
    (seen : ∀ read ∈ trace, env₀ read.1 = read.2)
    (unwritten : ∀ key, key ∉ written → env₁ key = env₀ key)
    (untouched : trace.any (fun read => written.contains read.1) = false) :
    holds env₁ trace = true := by
  induction trace with
  | nil => rfl
  | cons read rest ih =>
    simp only [List.any_cons, Bool.or_eq_false_iff] at untouched
    simp only [holds, Bool.and_eq_true, beq_iff_eq]
    refine ⟨?_, ih (fun r hr => seen r (List.mem_cons_of_mem _ hr)) ?_⟩
    · rw [unwritten _ (by simpa using untouched.1)]
      exact seen read List.mem_cons_self
    · simpa using untouched.2

theorem run_trace_seen (c : Comp) (env : Env) : ∀ read ∈ (run c env).trace, env read.1 = read.2 := by
  induction c with
  | ret value => simp [run]
  | read key next ih =>
    intro read h
    simp only [run, List.mem_cons] at h
    rcases h with h | h
    · subst h; rfl
    · exact ih _ read h

/-- One node: a commit reporting every key it changed keeps the memo equal
to evaluation from scratch. -/
theorem commit_consistent (c : Comp) (env₀ env₁ : Env) (written : List Key)
    (unwritten : ∀ key, key ∉ written → env₁ key = env₀ key) :
    commitWith refresh c written env₁ (run c env₀) = run c env₁ := by
  unfold commitWith refresh
  by_cases ht : touches written (run c env₀) = true
  · rw [ite_eq_left ht]
    split
    · next hh => exact (run_stable c env₀ env₁ hh).symm
    · rfl
  · rw [ite_eq_right ht]
    have hh := holds_of_unwritten env₀ env₁ written _ (run_trace_seen c env₀) unwritten
      (by simpa [touches] using ht)
    exact (run_stable c env₀ env₁ hh).symm

/-! ## A sequence of nodes -/

def blank : Memo := ⟨0, []⟩

def put (memos : Nat → Memo) (index : Nat) (memo : Memo) : Nat → Memo :=
  fun j => if j = index then memo else memos j

/-- What node `index` reads: the inputs, and the nodes before it. -/
def envAt (inputs : Nat → Nat) (memos : Nat → Memo) (index : Nat) : Env
  | .input n => inputs n
  | .node j => if j < index then (memos j).value else 0

/-- Evaluation from scratch of the first `count` nodes. -/
def scratch (nodes : Nat → Comp) (inputs : Nat → Nat) : Nat → Nat → Memo
  | 0 => fun _ => blank
  | count + 1 =>
    let memos := scratch nodes inputs count
    put memos count (run (nodes count) (envAt inputs memos count))

structure Pass where
  memos : Nat → Memo
  written : List Key

/-- Incremental settlement of the first `count` nodes, in place over `old`. -/
def settleWith (step : Comp → Env → Memo → Memo) (nodes : Nat → Comp) (inputs : Nat → Nat)
    (old : Nat → Memo) (written : List Key) : Nat → Pass
  | 0 => ⟨old, written⟩
  | count + 1 =>
    let pass := settleWith step nodes inputs old written count
    let memo := commitWith step (nodes count) pass.written (envAt inputs pass.memos count) (pass.memos count)
    ⟨put pass.memos count memo,
      if memo.value = (pass.memos count).value then pass.written else .node count :: pass.written⟩

theorem scratch_beyond (nodes : Nat → Comp) (inputs : Nat → Nat) :
    ∀ count j, count ≤ j → scratch nodes inputs count j = blank := by
  intro count
  induction count with
  | zero => intro j _; rfl
  | succ count ih =>
    intro j h
    simp only [scratch, put]
    rw [ite_eq_right (by omega)]
    exact ih j (by omega)

theorem scratch_stable (nodes : Nat → Comp) (inputs : Nat → Nat) :
    ∀ extra count j, j < count → scratch nodes inputs (count + extra) j = scratch nodes inputs count j := by
  intro extra
  induction extra with
  | zero => intro count j _; rfl
  | succ extra ih =>
    intro count j h
    rw [← Nat.add_assoc]
    simp only [scratch, put]
    rw [ite_eq_right (by omega)]
    exact ih count j h

theorem envAt_congr (inputs : Nat → Nat) (a b : Nat → Memo) (index : Nat)
    (same : ∀ j, j < index → (a j).value = (b j).value) : envAt inputs a index = envAt inputs b index := by
  funext key
  cases key with
  | input n => rfl
  | node j =>
    simp only [envAt]
    split
    · next h => exact same j h
    · rfl

/-- The pass invariant after `count` nodes. -/
structure Invariant (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat) (total count : Nat)
    (pass : Pass) : Prop where
  settled : ∀ j, j < count → pass.memos j = scratch nodes inputs₁ count j
  pending : ∀ j, count ≤ j → pass.memos j = scratch nodes inputs₀ total j
  covered : ∀ key, key ∉ pass.written →
    envAt inputs₁ pass.memos count key = envAt inputs₀ (scratch nodes inputs₀ count) count key

theorem settle_invariant (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat) (written : List Key)
    (total : Nat)
    (reported : ∀ n, inputs₁ n ≠ inputs₀ n → Key.input n ∈ written) :
    ∀ count, count ≤ total →
      Invariant nodes inputs₀ inputs₁ total count
        (settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count) := by
  intro count
  induction count with
  | zero =>
    intro _
    refine ⟨fun j h => absurd h (Nat.not_lt_zero j), fun j _ => rfl, ?_⟩
    intro key hk
    simp only [settleWith] at hk
    cases key with
    | input n =>
      exact Classical.byContradiction fun hne => hk (reported n hne)
    | node j => simp [envAt]
  | succ count ih =>
    intro hle
    have inv := ih (by omega)
    generalize hpass : settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count = pass at inv
    have old_memo : pass.memos count =
        run (nodes count) (envAt inputs₀ (scratch nodes inputs₀ count) count) := by
      rw [inv.pending count (Nat.le_refl _)]
      have := scratch_stable nodes inputs₀ (total - (count + 1)) (count + 1) count (by omega)
      rw [show count + 1 + (total - (count + 1)) = total by omega] at this
      rw [this]
      simp [scratch, put]
    have new_env : envAt inputs₁ pass.memos count = envAt inputs₁ (scratch nodes inputs₁ count) count :=
      envAt_congr _ _ _ _ (fun j h => by rw [inv.settled j h])
    have memo_eq : commitWith refresh (nodes count) pass.written (envAt inputs₁ pass.memos count)
        (pass.memos count) = run (nodes count) (envAt inputs₁ (scratch nodes inputs₁ count) count) := by
      rw [old_memo, ← new_env]
      exact commit_consistent _ _ _ _ (fun key hk => inv.covered key hk)
    simp only [settleWith, hpass]
    refine ⟨?_, ?_, ?_⟩
    · intro j hj
      simp only [scratch, put]
      by_cases hc : j = count
      · subst hc; simp [memo_eq]
      · rw [ite_eq_right hc, ite_eq_right hc]
        rw [inv.settled j (by omega)]
    · intro j hj
      simp only [put]
      rw [ite_eq_right (by omega)]
      exact inv.pending j (by omega)
    · intro key hk
      have hk' : key ∉ pass.written := by
        intro hm
        apply hk
        dsimp only
        split
        · exact hm
        · exact List.mem_cons_of_mem _ hm
      cases key with
      | input n => simpa [envAt] using inv.covered (.input n) hk'
      | node j =>
        simp only [envAt]
        by_cases hj : j < count + 1
        · rw [ite_eq_left hj, ite_eq_left hj]
          by_cases hc : j = count
          · subst hc
            simp only [put, scratch]
            dsimp only at hk
            split at hk
            · next same =>
              rw [memo_eq, old_memo] at same
              simpa [memo_eq] using same
            · simp at hk
          · have hlt : j < count := by omega
            simp only [put, scratch]
            rw [ite_eq_right hc, ite_eq_right hc]
            have := inv.covered (.node j) hk'
            simpa [envAt, hlt] using this
        · rw [ite_eq_right hj, ite_eq_right hj]

/-- Settling a commit that reports every changed input yields exactly the
from-scratch evaluation under the new inputs. -/
theorem settle_equals_scratch (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat) (written : List Key)
    (total : Nat) (reported : ∀ n, inputs₁ n ≠ inputs₀ n → Key.input n ∈ written) :
    (settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written total).memos =
      scratch nodes inputs₁ total := by
  have inv := settle_invariant nodes inputs₀ inputs₁ written total reported total (Nat.le_refl _)
  funext j
  by_cases hj : j < total
  · exact inv.settled j hj
  · rw [inv.pending j (by omega), scratch_beyond _ _ _ _ (by omega), scratch_beyond _ _ _ _ (by omega)]

/-! ## The branch-switch scenario, concretely -/

/-- `chosen = if flag = 1 then x else y`, then `below = chosen * 10`. -/
def scenario : Nat → Comp
  | 0 => .read (.input 0) fun flag =>
      if flag = 1 then .read (.input 1) .ret else .read (.input 2) .ret
  | _ => .read (.node 0) fun chosen => .ret (chosen * 10)

/-- Inputs `[flag, x, y]`. -/
def inputsOf (flag x y : Nat) : Nat → Nat
  | 0 => flag
  | 1 => x
  | 2 => y
  | _ => 0

def outputs (memos : Nat → Memo) : List Nat := [(memos 0).value, (memos 1).value]

/-- Commits of the scenario: each step's inputs and write set. -/
def steps : List ((Nat → Nat) × List Key) :=
  [(inputsOf 0 7 7, [.input 0]), (inputsOf 0 7 8, [.input 2]), (inputsOf 0 100 8, [.input 1])]

def replay (step : Comp → Env → Memo → Memo) : List (List Nat) :=
  let start := scratch scenario (inputsOf 1 7 7) 2
  let rec go (memos : Nat → Memo) : List ((Nat → Nat) × List Key) → List (List Nat)
    | [] => []
    | (inputs, written) :: rest =>
      let next := (settleWith step scenario inputs memos written 2).memos
      outputs next :: go next rest
  outputs start :: go start steps

/-- The outputs `[chosen, below]` after the initial settle and each commit. -/
def branchSwitchVector : List (List Nat) := [[7, 70], [7, 70], [8, 80], [8, 80]]

theorem branch_switch_vector : replay refresh = branchSwitchVector := by decide

theorem keeping_old_reads_on_cut_off_diverges :
    replay refreshKeepingReads ≠ branchSwitchVector := by decide

/-- A commit that does not report its changed input misses it. -/
theorem unreported_write_is_missed :
    (settleWith refresh scenario (inputsOf 1 9 7) (scratch scenario (inputsOf 1 7 7) 2) [] 2).memos 0 ≠
      scratch scenario (inputsOf 1 9 7) 2 0 := by decide

end SignalEquiv
