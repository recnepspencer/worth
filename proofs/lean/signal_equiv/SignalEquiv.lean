import SignalEquiv.Causal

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

Necessity (`evaluated_necessary`): under push-on-change with early cutoff,
every node a pass evaluates reads a key whose value really moved, and a node
it does not reach keeps its memo (`swept_keeps_memo`). Produced keys
(`produced_settle_sound`, `acyclic_never_cycles`): a read of a dirty
producer's key waits on it and pulls it first, so a chain of producers of any
depth settles in one pass and only a cycle through produced keys is refused.
Dynamic edges (`recreated_edges_read_current`, `recreated_edges_stay_clean`):
verified by change stamp, an edge a recomputation recreates is bound to the
upstream's value and stamp now, never to what the dropped edge saw, so the
node is never clean over a missed write and never recomputes needlessly.

Conformance: `branchSwitchVector` is the output sequence production must
produce for the branch-switch scenario; the Rust suite
(`crates/worth-signal/tests/suite/lean_vectors.rs`) parses it from this file and
replays the scenario through `worth_signal::Graph`. `cutoffVector`,
`producedChainVector`, `producedCycleVector` and `resubscribeVector` are replayed
the same way by `crates/worth-signal/tests/suite/lean_scheduler_vectors.rs`.
-/

/- Assumptions & Code-Path Map
System guarantee: settling a commit whose write set covers every changed
input gives exactly the from-scratch evaluation (`settle_equals_scratch`).

Projection guarantee: observed_cutoff_is_scratch includes a second change
at the same stamp. The observation is an equivalence class identifier, e.g.
the scalar returned by the caller of Reads::producer_value. Purity and respect
for equivalence are caller obligations. Change::settle and Graph::push_moved in
crates/worth-signal/src/graph/apply.rs implement the equality and force cases.
The same-revision test in crates/worth-signal/tests/suite/observed_cutoff.rs::same_revision_refresh_obeys_the_recorded_projection and
the composition condition vector exercise both cases. Mutants drop the force
or suppress the observed change. This projection lemma excludes held values.

Assumptions:
  A1 Only nodes whose recorded reads touch a written key are revisited: the
     reverse indexes seeding the dirty cone
     (crates/worth-signal/src/graph/apply.rs).
  A2 A revisited node keeps its memo only if every recorded read still holds,
     and otherwise always takes the new reads: the verified `still_holds`
     (crates/worth-signal/src/kernel/check.rs) and relinking in `Graph::apply`
     (crates/worth-signal/src/graph/apply.rs, crates/worth-signal/src/graph/slot.rs
     `Slot` deps).
  A3 Every commit reports every input it changed: proved for every commit
     route by `route_reports_every_change` in
     proofs/lean/composition/relational_signal/RouteWriteSets.lean;
     `unreported_write_is_missed` shows this hypothesis is load-bearing.
  A4 A node's readers are pushed to the frontier only when its output moved
     past early cutoff (crates/worth-signal/src/graph/apply.rs `push_dependents`),
     and marked nodes the frontier never reaches are swept without evaluation
     (crates/worth-signal/src/graph/schedule.rs `sweep`).
  A5 A row read of a produced key whose producer is dirty answers `Blocked`
     with the producer (crates/worth-signal/src/graph/reads.rs,
     crates/worth-signal/src/graph/produced.rs); the scheduler pulls it first and
     refuses a producer already on the pull stack as a cycle
     (crates/worth-signal/src/graph/settle.rs `pull_stack`). Advisory heights only
     order the frontier and are not modeled: they change cost, never results.
  A6 A recomputation records each read with the change stamp it saw, read
     together with the value (crates/worth-signal/src/graph/reads.rs `Reads::get`),
     and a clean node's every edge matches its upstream's current stamp (checked by
     crates/worth-signal/src/graph/invariants.rs in debug builds). Stamps are
     honest (`Honest`): an output whose stamp did not move kept its value.
     Production stamps a change with its commit's revision
     (crates/worth-signal/src/graph/apply.rs), so an output that changes again
     within one revision (a producer declared between commits) keeps its stamp;
     there every reader reading through that stamp is owed a recomputation
     (crates/worth-signal/src/graph/apply.rs `push_moved`, `Slot::recompute`),
     which is all the model takes `Honest` for.
  Reachability: `branch_switch_vector` is a concrete branch-switch run
  replayed by crates/worth-signal/tests/suite/lean_vectors.rs;
  `cutoff_vector`, `produced_chain_vector`, `produced_cycle_vector` and
  `resubscribe_vector` are replayed by
  crates/worth-signal/tests/suite/lean_scheduler_vectors.rs.

Modeled Rust paths:
  crates/worth-signal/src/graph/apply.rs, crates/worth-signal/src/graph/slot.rs,
  crates/worth-signal/src/graph/schedule.rs,
  crates/worth-signal/src/graph/settle.rs, crates/worth-signal/src/graph/reads.rs,
  crates/worth-signal/src/graph/produced.rs,
  crates/worth-signal/src/kernel/check.rs.

Unmodeled Rust paths: async obligations and temporal gates (Quint
  AsyncAndTemporalLifecycle.qnt), effect delivery
  (crates/worth-signal/src/delivery/**), range dependencies over the shared tree
  (composition/relational_signal), concurrency of settlement, the advisory
  height order (crates/worth-signal/src/graph/frontier.rs) and the hot/cold slot
  split (crates/worth-signal/src/graph/hot.rs), which carry no semantics of their
  own. Lazy nodes are not modeled either: a dirty lazy node the frontier reaches is
  not evaluated but forwards its dirtiness to its readers once and stays dirty until
  read (crates/worth-signal/src/graph/schedule.rs `visit`), and the sweep clears an
  unreached lazy mark only above an eager node it clears (`sweep`), so the dirty
  cone stays closed under readers.

Rust witnesses:
  crates/worth-signal/tests/suite/lean_vectors.rs::branch_switch_replay_matches_the_lean_model_vector
  crates/worth-signal/tests/suite/lean_scheduler_vectors.rs::mutually_producing_nodes_refuse_at_the_lean_cycle_vector_node
  crates/worth-signal/tests/suite/lean_scheduler_vectors.rs::pulling_the_last_produced_link_settles_the_lean_chain_vector
  crates/worth-signal/tests/suite/lean_scheduler_vectors.rs::recreated_edge_replay_matches_the_lean_resubscribe_vector
  crates/worth-signal/tests/suite/lean_scheduler_vectors.rs::early_cutoff_evaluates_exactly_the_nodes_the_lean_frontier_reaches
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

/-! ## Necessity: only a change pushed past early cutoff is evaluated

Production settles push-on-change: a node is evaluated only when a write
reaches one of its recorded reads (`touches`), and a node's output joins the
write set only when it moved past early cutoff (`settleWith`). Every other
dirty node keeps its memo unevaluated (production `Graph::sweep`). -/

/-- The nodes a pass evaluates, in order (production: the frontier). -/
def evaluatedWith (step : Comp → Env → Memo → Memo) (nodes : Nat → Comp) (inputs : Nat → Nat)
    (old : Nat → Memo) (written : List Key) : Nat → List Nat
  | 0 => []
  | count + 1 =>
    let pass := settleWith step nodes inputs old written count
    let rest := evaluatedWith step nodes inputs old written count
    if touches pass.written (pass.memos count) then rest ++ [count] else rest

/-- A key whose value really moved between the old and the new evaluation. -/
def moved (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat) (total : Nat) : Key → Prop
  | .input n => inputs₁ n ≠ inputs₀ n
  | .node j => j < total ∧
      (scratch nodes inputs₁ total j).value ≠ (scratch nodes inputs₀ total j).value

/-- Every key a pass writes really moved, given a precise commit. -/
theorem written_moved (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat) (written : List Key)
    (total : Nat) (reported : ∀ n, inputs₁ n ≠ inputs₀ n → Key.input n ∈ written)
    (precise : ∀ key ∈ written, moved nodes inputs₀ inputs₁ total key) :
    ∀ count, count ≤ total → ∀ key ∈
      (settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count).written,
      moved nodes inputs₀ inputs₁ total key := by
  intro count
  induction count with
  | zero => intro _ key hk; exact precise key hk
  | succ count ih =>
    intro hle key hk
    have settled := (settle_invariant nodes inputs₀ inputs₁ written total reported (count + 1)
      hle).settled count (Nat.lt_succ_self count)
    have pending := (settle_invariant nodes inputs₀ inputs₁ written total reported count
      (by omega)).pending count (Nat.le_refl _)
    simp only [settleWith] at hk settled
    generalize settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count = pass
      at hk settled pending ih
    simp only [put, ite_true] at settled
    split at hk
    · exact ih (by omega) key hk
    · next differs =>
      rcases List.mem_cons.mp hk with h | h
      · subst h
        refine ⟨by omega, ?_⟩
        have stable := scratch_stable nodes inputs₁ (total - (count + 1)) (count + 1) count (by omega)
        rw [show count + 1 + (total - (count + 1)) = total by omega] at stable
        rw [stable, ← settled, ← pending]
        exact differs
      · exact ih (by omega) key h

/-- `evaluated ⊆ semantic frontier`: under push-on-change with early
cutoff, a node is evaluated only if a read it recorded really moved. -/
theorem evaluated_necessary (nodes : Nat → Comp) (inputs₀ inputs₁ : Nat → Nat)
    (written : List Key) (total : Nat)
    (reported : ∀ n, inputs₁ n ≠ inputs₀ n → Key.input n ∈ written)
    (precise : ∀ key ∈ written, moved nodes inputs₀ inputs₁ total key) :
    ∀ count, count ≤ total → ∀ i ∈
      evaluatedWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count,
      ∃ read ∈ (scratch nodes inputs₀ total i).trace, moved nodes inputs₀ inputs₁ total read.1 := by
  intro count
  induction count with
  | zero => intro _ i hi; simp [evaluatedWith] at hi
  | succ count ih =>
    intro hle i hi
    have pending := (settle_invariant nodes inputs₀ inputs₁ written total reported count
      (by omega)).pending count (Nat.le_refl _)
    have writes := written_moved nodes inputs₀ inputs₁ written total reported precise count (by omega)
    simp only [evaluatedWith] at hi
    generalize settleWith refresh nodes inputs₁ (scratch nodes inputs₀ total) written count = pass
      at hi pending writes
    split at hi
    · next reached =>
      rcases List.mem_append.mp hi with h | h
      · exact ih (by omega) i h
      · have hc : i = count := by simpa using h
        subst hc
        simp only [touches, List.any_eq_true, List.contains_iff_mem] at reached
        obtain ⟨read, hread, hw⟩ := reached
        rw [pending] at hread
        exact ⟨read, hread, writes read.1 hw⟩
    · exact ih (by omega) i hi

/-- A pass of `count` nodes leaves every later node as it was. -/
theorem settle_beyond (step : Comp → Env → Memo → Memo) (nodes : Nat → Comp)
    (inputs : Nat → Nat) (old : Nat → Memo) (written : List Key) :
    ∀ count j, count ≤ j → (settleWith step nodes inputs old written count).memos j = old j := by
  intro count
  induction count with
  | zero => intro j _; rfl
  | succ count ih =>
    intro j h
    simp only [settleWith, put]
    rw [ite_eq_right (by omega)]
    exact ih j (by omega)

/-- The sweep: a node the pass does not evaluate keeps its memo as it was. -/
theorem swept_keeps_memo (nodes : Nat → Comp) (inputs : Nat → Nat) (old : Nat → Memo)
    (written : List Key) :
    ∀ count i, i < count → i ∉ evaluatedWith refresh nodes inputs old written count →
      (settleWith refresh nodes inputs old written count).memos i = old i := by
  intro count
  induction count with
  | zero => intro i h; omega
  | succ count ih =>
    intro i hi hn
    simp only [evaluatedWith] at hn
    simp only [settleWith, put]
    have beyond := settle_beyond refresh nodes inputs old written count count (Nat.le_refl _)
    generalize settleWith refresh nodes inputs old written count = pass at hn beyond ih
    by_cases hc : i = count
    · subst hc
      rw [ite_eq_left rfl]
      cases ht : touches pass.written (pass.memos i)
      · simp only [commitWith, ht]
        exact beyond
      · simp [ht] at hn
    · rw [ite_eq_right hc]
      refine ih i (by omega) ?_
      intro h
      apply hn
      split
      · exact List.mem_append_left _ h
      · exact h

/-- `clamp = min input 10`, then three readers in a chain, each adding one. -/
def cutoffScenario : Nat → Comp
  | 0 => .read (.input 0) fun v => .ret (min v 10)
  | i + 1 => .read (.node i) fun v => .ret (v + 1)

/-- The nodes evaluated when the input moves from 20 to `now`. -/
def cutoffEvaluated (now : Nat) : List Nat :=
  evaluatedWith refresh cutoffScenario (fun _ => now) (scratch cutoffScenario (fun _ => 20) 4)
    [.input 0] 4

/-- Each new input, and the nodes production must evaluate for it. -/
def cutoffVector : List (Nat × List Nat) := [(30, [0]), (5, [0, 1, 2, 3])]

theorem cutoff_vector : cutoffVector.map (fun (now, _) => (now, cutoffEvaluated now)) = cutoffVector := by
  decide

/-! ## Produced keys: one pass of any depth, pulled through `Blocked`

A key a node produces reads that node (`Key.node j`). Production does not
settle in index order: it evaluates the frontier by advisory height, and a
read of a dirty producer's key is `Blocked(p)`, which pulls `p` first and
retries (`Graph::pull_stack`); a producer already being pulled is a cycle.
For an acyclic graph numbered in topological order (`ReadsBelow`), every
value this ever settles equals evaluation from scratch, whatever order the
nodes are pulled in, and no cycle is ever reported. -/

/-- A computation read against the producers settled so far. -/
inductive Resolved where
  | done (value : Nat)
  | blocked (producer : Nat)
  deriving DecidableEq, Repr

/-- Production `Reads::row` on a produced key: the producer's settled
output, or `Blocked` on a dirty producer, never the stale snapshot row. -/
def resolve (inputs : Nat → Nat) (settled : Nat → Option Nat) : Comp → Resolved
  | .ret value => .done value
  | .read (.input n) next => resolve inputs settled (next (inputs n))
  | .read (.node j) next =>
    match settled j with
    | some value => resolve inputs settled (next value)
    | none => .blocked j

structure Puller where
  settled : Nat → Option Nat
  stack : List Nat
  cycle : Option Nat

def settleAt (settled : Nat → Option Nat) (node value : Nat) : Nat → Option Nat :=
  fun j => if j = node then some value else settled j

/-- One step of production `pull_stack`. -/
def pullStep (nodes : Nat → Comp) (inputs : Nat → Nat) (s : Puller) : Puller :=
  match s.stack with
  | [] => s
  | top :: rest =>
    match s.settled top with
    | some _ => { s with stack := rest }
    | none =>
      match resolve inputs s.settled (nodes top) with
      | .done value => { s with settled := settleAt s.settled top value, stack := rest }
      | .blocked p =>
        if p ∈ s.stack then { s with stack := [], cycle := some p }
        else { s with stack := p :: s.stack }

def pullFuel (nodes : Nat → Comp) (inputs : Nat → Nat) : Nat → Puller → Puller
  | 0, s => s
  | fuel + 1, s => pullFuel nodes inputs fuel (pullStep nodes inputs s)

/-- Pull each node of `order` in turn, stopping at a cycle. -/
def settlePulled (nodes : Nat → Comp) (inputs : Nat → Nat) (fuel : Nat) (order : List Nat)
    (s : Puller) : Puller :=
  order.foldl (fun s node =>
    if s.cycle.isSome then s else pullFuel nodes inputs fuel { s with stack := [node] }) s

def unsettled : Puller := ⟨fun _ => none, [], none⟩

/-- Every produced key `c` reads belongs to a node below `index`. -/
inductive ReadsBelow (index : Nat) : Comp → Prop where
  | ret (value : Nat) : ReadsBelow index (.ret value)
  | input (n : Nat) (next : Nat → Comp) (rest : ∀ v, ReadsBelow index (next v)) :
      ReadsBelow index (.read (.input n) next)
  | node (j : Nat) (next : Nat → Comp) (below : j < index) (rest : ∀ v, ReadsBelow index (next v)) :
      ReadsBelow index (.read (.node j) next)

/-- Every value settled so far is the from-scratch value. -/
def Sound (nodes : Nat → Comp) (inputs : Nat → Nat) (settled : Nat → Option Nat) : Prop :=
  ∀ j v, settled j = some v → v = (scratch nodes inputs (j + 1) j).value

theorem resolve_sound (nodes : Nat → Comp) (inputs : Nat → Nat) (settled : Nat → Option Nat)
    (sound : Sound nodes inputs settled) (index : Nat) (c : Comp) (below : ReadsBelow index c) :
    ∀ v, resolve inputs settled c = .done v →
      v = (run c (envAt inputs (scratch nodes inputs index) index)).value := by
  induction below with
  | ret value => intro v h; simp [resolve] at h; simp [run, h]
  | input n next _ ih =>
    intro v h
    simp only [resolve] at h
    simp only [run]
    exact ih (inputs n) v h
  | node j next lt _ ih =>
    intro v h
    simp only [resolve] at h
    split at h
    · next w hw =>
      have hv := ih w v h
      simp only [run]
      have env : envAt inputs (scratch nodes inputs index) index (.node j) = w := by
        simp only [envAt, lt, ite_true]
        have stable := scratch_stable nodes inputs (index - (j + 1)) (j + 1) j (by omega)
        rw [show j + 1 + (index - (j + 1)) = index by omega] at stable
        rw [stable, sound j w hw]
      rw [env]
      exact hv
    · simp at h

theorem resolve_blocked_below (inputs : Nat → Nat) (settled : Nat → Option Nat) (index : Nat)
    (c : Comp) (below : ReadsBelow index c) :
    ∀ p, resolve inputs settled c = .blocked p → p < index := by
  induction below with
  | ret value => intro p h; simp [resolve] at h
  | input n next _ ih => intro p h; exact ih (inputs n) p h
  | node j next lt _ ih =>
    intro p h
    simp only [resolve] at h
    split at h
    · next w _ => exact ih w p h
    · simp at h; omega

/-- What every pulling step keeps: sound values, no cycle, and a stack
whose top is below everything under it. -/
def Pulling (nodes : Nat → Comp) (inputs : Nat → Nat) (s : Puller) : Prop :=
  Sound nodes inputs s.settled ∧ s.cycle = none ∧ s.stack.Pairwise (· < ·)

theorem pullStep_keeps (nodes : Nat → Comp) (inputs : Nat → Nat)
    (acyclic : ∀ i, ReadsBelow i (nodes i)) (s : Puller) (h : Pulling nodes inputs s) :
    Pulling nodes inputs (pullStep nodes inputs s) := by
  obtain ⟨sound, clear, sorted⟩ := h
  unfold pullStep
  split
  · exact ⟨sound, clear, sorted⟩
  · next top rest hstack =>
    rw [hstack] at sorted
    split
    · exact ⟨sound, clear, (List.pairwise_cons.mp sorted).2⟩
    · split
      · next value hv =>
        refine ⟨?_, clear, (List.pairwise_cons.mp sorted).2⟩
        intro j w hj
        simp only [settleAt] at hj
        split at hj
        · next heq =>
          subst heq
          simp only [Option.some.injEq] at hj
          subst hj
          have := resolve_sound nodes inputs s.settled sound j (nodes j) (acyclic j) value hv
          simpa [scratch, put] using this
        · exact sound j w hj
      · next p hp =>
        have lt := resolve_blocked_below inputs s.settled top (nodes top) (acyclic top) p hp
        have fresh : p ∉ s.stack := by
          rw [hstack]
          intro hm
          rcases List.mem_cons.mp hm with h | h
          · omega
          · have := (List.pairwise_cons.mp sorted).1 p h; omega
        rw [ite_eq_right fresh]
        refine ⟨sound, clear, ?_⟩
        rw [hstack]
        refine List.pairwise_cons.mpr ⟨?_, sorted⟩
        intro q hq
        rcases List.mem_cons.mp hq with h | h
        · omega
        · have := (List.pairwise_cons.mp sorted).1 q h; omega

theorem pullFuel_keeps (nodes : Nat → Comp) (inputs : Nat → Nat)
    (acyclic : ∀ i, ReadsBelow i (nodes i)) :
    ∀ fuel s, Pulling nodes inputs s → Pulling nodes inputs (pullFuel nodes inputs fuel s) := by
  intro fuel
  induction fuel with
  | zero => intro s h; exact h
  | succ fuel ih => intro s h; exact ih _ (pullStep_keeps nodes inputs acyclic s h)

theorem settlePulled_keeps (nodes : Nat → Comp) (inputs : Nat → Nat)
    (acyclic : ∀ i, ReadsBelow i (nodes i)) (fuel : Nat) :
    ∀ order s, Pulling nodes inputs s → Pulling nodes inputs (settlePulled nodes inputs fuel order s) := by
  intro order
  induction order with
  | nil => intro s h; exact h
  | cons node rest ih =>
    intro s h
    simp only [settlePulled, List.foldl_cons]
    apply ih
    obtain ⟨sound, clear, _⟩ := h
    rw [clear]
    exact pullFuel_keeps nodes inputs acyclic fuel _ ⟨sound, rfl, List.pairwise_singleton _ _⟩

/-- Glitch-free produced keys: whatever order nodes are pulled in and
however deep the chain, every value settled is the from-scratch value. -/
theorem produced_settle_sound (nodes : Nat → Comp) (inputs : Nat → Nat)
    (acyclic : ∀ i, ReadsBelow i (nodes i)) (fuel : Nat) (order : List Nat) :
    Sound nodes inputs (settlePulled nodes inputs fuel order unsettled).settled :=
  (settlePulled_keeps nodes inputs acyclic fuel order unsettled
    ⟨fun _ _ h => by simp [unsettled] at h, rfl, List.Pairwise.nil⟩).1

/-- An acyclic graph is never refused as a cycle. -/
theorem acyclic_never_cycles (nodes : Nat → Comp) (inputs : Nat → Nat)
    (acyclic : ∀ i, ReadsBelow i (nodes i)) (fuel : Nat) (order : List Nat) :
    (settlePulled nodes inputs fuel order unsettled).cycle = none :=
  (settlePulled_keeps nodes inputs acyclic fuel order unsettled
    ⟨fun _ _ h => by simp [unsettled] at h, rfl, List.Pairwise.nil⟩).2.1

/-- A chain of producers: link 0 reads input 0, link `i + 1` reads link `i`'s key, each adding one. -/
def producedChain : Nat → Comp
  | 0 => .read (.input 0) fun v => .ret (v + 1)
  | i + 1 => .read (.node i) fun v => .ret (v + 1)

/-- Pulling the last of eight links, input 1: every link settles in one pass. -/
def producedChainVector : List Nat := [2, 3, 4, 5, 6, 7, 8, 9]

theorem produced_chain_vector :
    (List.range 8).map (settlePulled producedChain (fun _ => 1) 40 [7] unsettled).settled =
      producedChainVector.map some := by
  decide

/-- Two producers, each reading the other's key. -/
def producedCycle : Nat → Comp
  | 0 => .read (.node 1) fun v => .ret (v + 1)
  | _ => .read (.node 0) fun v => .ret (v + 1)

/-- The node the cycle is reported at: the first declared. -/
def producedCycleVector : Option Nat := some 0

theorem produced_cycle_vector :
    (settlePulled producedCycle (fun _ => 0) 10 [0, 1] unsettled).cycle = producedCycleVector := by
  decide

/-! ## Recreated edges bind to the current revision

Production verifies an edge by change stamp, not by value: `Dep::Node.seen`
against the upstream's change stamp now (`still_holds`). A node whose branch
switch drops an edge misses every later write through it. When a later
switch recreates the edge, the recomputation reads the upstream's value and
change stamp now, together (`Reads::get`), and binds the edge to that stamp,
whatever the dropped edge was bound to. Two production defects break this.
Binding the stale value under the current stamp leaves the node looking
clean over the write it missed, for good. Binding the dropped edge's stale
stamp makes it recompute again although nothing it reads moved.

The model carries both: a revision gives each key a value and a change
stamp, `dropped` is what each edge the node made before last saw, and the
correct `rebind` reads the revision alone. -/

/-- A revision: each key's value and change stamp. -/
abbrev Rev := Key → Nat × Nat

/-- Change stamps are honest: a key whose stamp did not move kept its value.
Production stamps a change with its revision and, for a second change
within one revision, makes the readers recompute instead (`push_moved`). -/
def Honest (old new : Rev) : Prop := ∀ key, (new key).2 = (old key).2 → (new key).1 = (old key).1

/-- A settled node: its output and each edge with the stamp it is bound to. -/
structure Bound where
  value : Nat
  edges : List (Key × Nat)
  deriving DecidableEq, Repr

/-- Runs `c`, binding each edge to the upstream's value and stamp in `rev`. -/
def bindAt : Comp → Rev → Bound
  | .ret value, _ => ⟨value, []⟩
  | .read key next, rev =>
    let rest := bindAt (next (rev key).1) rev
    ⟨rest.value, (key, (rev key).2) :: rest.edges⟩

/-- Every edge is bound to its upstream's current stamp (`still_holds`). -/
def bound (rev : Rev) : List (Key × Nat) → Bool
  | [] => true
  | (key, seen) :: rest => (rev key).2 == seen && bound rev rest

/-- A recomputation at `rev`: every edge it (re)creates reads the revision,
whatever `dropped`, the value and stamp each earlier edge saw, says. -/
def rebind (c : Comp) (rev : Rev) (_dropped : List (Key × (Nat × Nat))) : Bound := bindAt c rev

/-- Production settlement of one node: clean while every edge is bound,
otherwise recomputed. -/
def refreshBound (c : Comp) (rev : Rev) (dropped : List (Key × (Nat × Nat))) (b : Bound) : Bound :=
  if bound rev b.edges then b else rebind c rev dropped

theorem bindAt_stable (c : Comp) (old new : Rev) (honest : Honest old new)
    (h : bound new (bindAt c old).edges = true) : bindAt c new = bindAt c old := by
  induction c with
  | ret value => rfl
  | read key next ih =>
    simp only [bindAt, bound, Bool.and_eq_true, beq_iff_eq] at h ⊢
    rw [honest key h.1, ih (old key).1 h.2, h.1]

theorem bound_congr (rev₁ rev₂ : Rev) (same : ∀ key, (rev₂ key).2 = (rev₁ key).2)
    (edges : List (Key × Nat)) : bound rev₂ edges = bound rev₁ edges := by
  induction edges with
  | nil => rfl
  | cons edge rest ih => simp only [bound, same, ih]

theorem bound_fresh (c : Comp) (rev : Rev) : bound rev (bindAt c rev).edges = true := by
  induction c with
  | ret value => rfl
  | read key next ih => simp [bindAt, bound, ih]

/-- Whatever was missed while an edge was dropped, and whatever the dropped
edge saw, settling at the current revision yields the evaluation there,
edges bound to the current stamps. -/
theorem recreated_edges_read_current (c : Comp) (rev₀ rev₁ : Rev) (honest : Honest rev₀ rev₁)
    (dropped : List (Key × (Nat × Nat))) :
    refreshBound c rev₁ dropped (bindAt c rev₀) = bindAt c rev₁ := by
  unfold refreshBound
  split
  · next h => exact (bindAt_stable c rev₀ rev₁ honest h).symm
  · rfl

/-- After it, a revision that moves no stamp leaves the node clean: no
recomputation. -/
theorem recreated_edges_stay_clean (c : Comp) (rev₀ rev₁ rev₂ : Rev) (honest : Honest rev₀ rev₁)
    (same : ∀ key, (rev₂ key).2 = (rev₁ key).2) (dropped dropped' : List (Key × (Nat × Nat))) :
    refreshBound c rev₂ dropped' (refreshBound c rev₁ dropped (bindAt c rev₀))
      = bindAt c rev₁ := by
  rw [recreated_edges_read_current c rev₀ rev₁ honest dropped]
  unfold refreshBound
  rw [bound_congr rev₁ rev₂ same, bound_fresh, ite_eq_left rfl]

/-- The revision after commit `stamp` sets `inputs`: an input that changed
value takes the commit's stamp. -/
def advance (rev : Rev) (stamp : Nat) (inputs : Nat → Nat) : Rev := fun key =>
  match key with
  | .input n => if inputs n = (rev (.input n)).1 then rev (.input n) else (inputs n, stamp)
  | .node n => rev (.node n)

/-- `chosen` drops `x` (flag 0), misses a write to it, recreates it, then
sees a write to `y`, which it no longer reads. -/
def resubscribeSteps : List (Nat → Nat) :=
  [inputsOf 0 7 7, inputsOf 0 9 7, inputsOf 1 9 7, inputsOf 1 9 8]

/-- One commit of the replay: the revision, the node, what each edge it
ever made last saw, and the outputs so far with whether each recomputed. -/
structure Replay where
  rev : Rev
  node : Bound
  seen : List (Key × (Nat × Nat))
  out : List (Nat × Nat)

def replayStep (acc : Replay × Nat) (inputs : Nat → Nat) : Replay × Nat :=
  let (r, stamp) := acc
  let rev := advance r.rev (stamp + 1) inputs
  let clean := bound rev r.node.edges
  let node := refreshBound (scenario 0) rev r.seen r.node
  let seen := node.edges.map (fun edge => (edge.1, rev edge.1)) ++ r.seen
  (⟨rev, node, seen, r.out ++ [(node.value, if clean then 0 else 1)]⟩, stamp + 1)

def resubscribeReplay : List (Nat × Nat) :=
  let rev := advance (fun _ => (0, 0)) 0 (inputsOf 1 7 7)
  let node := bindAt (scenario 0) rev
  let start : Replay := ⟨rev, node, node.edges.map (fun edge => (edge.1, rev edge.1)), [(node.value, 1)]⟩
  (resubscribeSteps.foldl replayStep (start, 0)).1.out

/-- `chosen` after the initial settle and each commit, and whether it
recomputed (1) or stayed clean (0). -/
def resubscribeVector : List (Nat × Nat) := [(7, 1), (7, 1), (7, 0), (9, 1), (9, 0)]

theorem resubscribe_vector : resubscribeReplay = resubscribeVector := by decide


/-- The old stamp can equal now. Graph::push_moved then forces readers of
    the changed projection, independently of changes to the full output. -/
def projectionStamp (previous now old new : Nat) : Nat :=
  if old = new then previous else now

def projectionRuns (previous now old new : Nat) : Bool :=
  let forced := old != new && previous == now
  projectionStamp previous now old new != previous || forced

def readProjected (previous now old new : Nat) (reader : Nat → Nat) : Nat :=
  if projectionRuns previous now old new then reader new else reader old

theorem observed_cutoff_is_scratch (previous now old new : Nat) (reader : Nat → Nat) :
    readProjected previous now old new reader = reader new ∧
    (projectionRuns previous now old new = true ↔ old ≠ new) := by
  by_cases eq : old = new <;> by_cases rev : previous = now <;>
    simp_all [readProjected, projectionRuns, projectionStamp, Ne.symm]

#print axioms observed_cutoff_is_scratch

end SignalEquiv
