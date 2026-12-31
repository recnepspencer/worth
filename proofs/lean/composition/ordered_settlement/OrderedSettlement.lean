import RouteWriteSets
import SettlementPlan
import Predecessor
import SignalEquiv
import PostCheckpointEquivalence

/- Assumptions & Code-Path Map
The reader in crates/worth-query-host/src/produce/dispatch.rs lowers
direct and included operations once, then checks each attempted operation.
The trace includes failed calls even if the callback catches their errors.
An ordered probe also observes its source. The test
crates/worth-query-host/tests/suite/declared_reads.rs::a_lying_marker_is_refused_and_latched
checks the operation tags, refusal, unchanged head and a lawful included
observation.

System guarantee: released_policy_dominates bounds every declared input of
an admitted producer, including reusable read sets. The declaration fold in
crates/worth-query-decl/src/program/storage.rs (fed) supplies the policies
of direct fields, included fields and upstream outputs at convergence.
The rank abstraction distinguishes open, gated and secret. Distinct gates
are checked by stricter in crates/worth-authz/src/kernel/policy_fold.rs,
outside this rank abstraction. The releaseVector reader in
crates/worth-query-host/tests/suite/bank_world/holds.rs::release_vector_distinguishes_selected_siblings_sets_and_row_existence
exercises selection beside a secret, set inclusion and secret refusal.
Mutants drop the included inputs, admit secrets or release gated emissions.

System guarantee: row_readers_and_scalar_readers_are_scratch proves that a
settled producer refreshes both views and installs its new operand, while
only a changed scalar runs the scalar reader. Revisions may coincide.

Assumptions: the old readers have their scratch answers and the new evaluation
is pure. The theorem constructs the former and quantifies over the latter.
A Nat identifies a scalar (including failure identity), an operand set, or
a complete set of rows. In the concrete trace zero rows means withdrawal.
The projection is equality on the scalar, as in same_scalar and output_row
in crates/worth-relational/src/derived/state.rs. The output-key and selector
mutants exercise this contract and the recorded reads on reopening.

Modeled Rust paths: Graph::apply and push_moved in
crates/worth-signal/src/graph/apply.rs replace reads even on cutoff and force
same-revision readers. Graph::produced_row in crates/worth-signal/src/graph/produced.rs
uses the selected stamp. The settled pair and edge are restored through
crates/worth-relational/src/derived/parts.rs and
crates/worth-relational/src/derived/read_wire.rs. Full changes reach materialize
in crates/worth-relational/src/commit/settle/materialize.rs. The stale operand
and skipped materialization mutants are exposed by the condition vector.
OrderedReady::frontier in crates/worth-relational/src/commit/settle/ready.rs
uses the transitive mask. A ready group evaluates a pure function of its
closed suppliers. Each visit here is one group inspection in a nonempty
wave, excluding retries, row work, graph discovery and queue maintenance.
Publication::wave and Pending::unfinished supply the closure bits. The
mutants remove the name and final withdrawal guards.
The route_read theorem discharges RouteWriteSets A6 for an internal ranked
edge. The route's linear indices enumerate levels within ranks. The external
component height is supplied by the condensation order.
Rust witnesses:
crates/worth-relational/tests/suite/producer_fences/settlement_plan.rs::two_readers_share_the_closed_operand_at_each_cut
crates/worth-query-host/tests/suite/settlement_indexes/settlement_plan/settlement_order.rs::the_last_deletion_empties_the_range
crates/worth-query-host/tests/suite/settlement_indexes/settlement_plan.rs::a_clean_bridge_still_waits
crates/worth-relational/tests/suite/producer_fences/scalar_cutoff.rs::condition_vector_survives_checkpoint_with_both_output_read_paths.

Unmodeled Rust paths: scheduling before the producer runs, page corruption,
callback termination, refusal disclosure and multi-writer name resolution.
-/
namespace OrderedSettlement
open SignalEquiv PostCheckpointEquivalence

structure Answer where
  scalar : Nat
  rows : Nat
  operand : Nat
  deriving DecidableEq

structure Result where
  answer : Answer
  exactStamp : Nat
  observedStamp : Nat
  ran : Bool
  selector : Bool

def settle (old fresh : Answer) (ex ob now : Nat) : Result :=
  let saved := restore (persist ⟨ex, ob, ob, true⟩)
  let changed := old.scalar != fresh.scalar || old.rows != fresh.rows
  let exactStamp := if changed then now else saved.exact
  let observedStamp := projectionStamp saved.observed now old.scalar fresh.scalar
  let outputStamp := if saved.selector then observedStamp else exactStamp
  let forced := old.scalar != fresh.scalar && saved.observed == now
  let ran := outputStamp != saved.seen || forced
  let rows := if changed then fresh.rows else old.rows
  let operand := fresh.operand
  ⟨⟨if ran then fresh.scalar else old.scalar, rows, operand⟩,
   exactStamp, observedStamp, ran, saved.selector⟩

theorem row_readers_and_scalar_readers_are_scratch (old fresh : Answer)
    (ex ob now : Nat) (scalarReader rowReader : Nat → Nat) :
    let r := settle old fresh ex ob now
    scalarReader r.answer.scalar = scalarReader fresh.scalar ∧
    rowReader r.answer.rows = rowReader fresh.rows ∧
    r.answer.operand = fresh.operand ∧
    (r.ran = true ↔ old.scalar ≠ fresh.scalar) := by
  have cut := observed_cutoff_is_scratch ob now old.scalar fresh.scalar scalarReader
  have restored := (projection_survives_hydration ⟨ex, ob, ob, true⟩).1
  simp only [settle, restored, ↓reduceIte]
  refine ⟨?_, ?_, trivial, cut.2⟩
  · rw [apply_ite scalarReader]
    exact cut.1
  · split <;> simp_all

/-- Source edits select the left or right operand. A label is emitted only
    while active. The stored operand decides which future edits reach us. -/
structure Inputs where
  pick : Nat
  left : Nat
  right : Nat
  label : Nat

def operandAt (i : Inputs) (pick : Nat) := if pick = 0 then i.left else i.right

def evaluate (i : Inputs) : Answer :=
  let active := operandAt i i.pick
  ⟨active, if active = 0 then 0 else i.label, i.pick⟩

def trace : List Inputs :=
  [⟨0,1,1,5⟩, ⟨0,1,1,8⟩, ⟨1,1,1,8⟩, ⟨1,0,1,8⟩, ⟨1,0,0,8⟩, ⟨1,0,1,9⟩]

def replay (before : Inputs) (old : Answer) (ex ob now : Nat) :
    List Inputs → List (List Nat)
  | [] => []
  | i :: rest =>
    let writer := i.pick != before.pick ||
      operandAt i old.operand != operandAt before old.operand ||
      (old.scalar != 0 && i.label != before.label)
    let r := settle old (if writer then evaluate i else old) ex ob now
    [i.pick, i.left, i.right, i.label, ex, ob, r.exactStamp, r.observedStamp,
     writer.toNat, r.ran.toNat, r.answer.scalar, r.answer.rows, r.selector.toNat] ::
      replay i r.answer r.exactStamp r.observedStamp (now+1) rest

def conditionVector : List (List Nat) := [
  [0,1,1,5, 0,0,1,1, 1,1,1,5,1],
  [0,1,1,8, 1,1,2,1, 1,0,1,8,1],
  [1,1,1,8, 2,1,2,1, 1,0,1,8,1],
  [1,0,1,8, 2,1,2,1, 0,0,1,8,1],
  [1,0,0,8, 2,1,5,5, 1,1,0,0,1],
  [1,0,1,9, 5,5,6,6, 1,1,1,9,1]
]

theorem condition_vector :
    replay ⟨0,0,0,0⟩ ⟨0,0,0⟩ 0 0 1 trace = conditionVector := by decide

#print axioms row_readers_and_scalar_readers_are_scratch
#print axioms condition_vector

-- The graph relation is on concrete values. Earlier-rank arcs have already
-- been instantiated at their cuts, including synthetic projection work.
/-- A route reading a node on an admitted ranked edge actually selects
    its memo. A stride greater than the largest level numbers the local order. -/
theorem route_read (c : SettlementPlan.Component) (ok : SettlementPlan.accepts c = true)
    (ordinary : ¬ ∀ v ∈ c.members, c.formula v = true)
    (e : SettlementPlan.Edge) (inside : e ∈ c.edges) (w r stride : Nat)
    (cut : if e.earlier then w < r else w ≤ r)
    (fits : c.level e.writer < stride)
    (inputs : RouteWriteSets.Inputs) (memos : RouteWriteSets.Memos) :
    RouteWriteSets.envAt inputs memos (r * stride + c.level e.reader)
      (.node (w * stride + c.level e.writer)) = (memos (w * stride + c.level e.writer)).value := by
  have lower : w * stride + c.level e.writer < r * stride + c.level e.reader := by
    rcases SettlementPlan.accepted_orders_every_instance c ok ordinary e inside w r cut with h | ⟨h, levels⟩
    · have limit := Nat.mul_le_mul_right stride (show w + 1 ≤ r from h)
      rw [Nat.succ_mul] at limit
      omega
    · subst w
      omega
  simp [RouteWriteSets.envAt, lower]

abbrev Dependencies := Nat → Nat → Prop
abbrev Store := Nat → Answer
abbrev Eval := Nat → Store → Answer

inductive Schedule (edge : Dependencies) (eval : Eval) : List Nat → Store → List Nat → Store → Prop
  | done (xs s) : Schedule edge eval xs s xs s
  | publish {xs s ys t} (v : Nat) (closed : ∀ u, edge u v → u ∈ xs)
      (tail : Schedule edge eval (v::xs)
        (fun k => if k = v then eval v s else s k) ys t) :
      Schedule edge eval xs s ys t

/-- Instantiating the plan at ranks gives a unique scratch solution even
    when the declaration graph itself has a recursive component. -/
theorem scratch_unique (edge : Dependencies) (atCut : Nat → Predecessor.Position)
    (ordered : ∀ u v, edge u v → Predecessor.input (atCut u) (atCut v))
    (eval : Eval) (locality : ∀ (v : Nat) (s t : Store),
      (∀ u, edge u v → s u = t u) → eval v s = eval v t)
    (a b : Store) (ha : ∀ v, a v = eval v a) (hb : ∀ v, b v = eval v b) :
    ∀ v, a v = b v := by
  have wf : WellFounded edge := Subrelation.wf (fun {u v} h => ordered u v h)
    (InvImage.wf atCut Predecessor.value_dependencies_wellFounded)
  intro v
  apply wf.induction v
  intro k ih
  exact (ha k).trans ((locality k a b ih).trans (hb k).symm)

theorem any_lawful_schedule_is_scratch (edge : Dependencies) (eval : Eval) (scratch : Store)
    (pureEval : ∀ (v : Nat) (s : Store), (∀ u, edge u v → s u = scratch u) → eval v s = scratch v)
    (xs : List Nat) (s : Store) (ys : List Nat) (t : Store)
    (plan : Schedule edge eval xs s ys t)
    (initial : ∀ k ∈ xs, s k = scratch k) : ∀ k ∈ ys, t k = scratch k := by
  induction plan with
  | done => exact initial
  | publish v closed _ ih =>
    apply ih
    intro k hk
    dsimp only
    split
    · subst k
      exact pureEval _ _ (fun u e => initial u (closed u e))
    · exact initial k ((List.mem_cons.mp hk).resolve_left (by assumption))

theorem finite_frontier_progress (edge : Dependencies) (height : Nat → Nat)
    (dag : ∀ a b, edge a b → height a < height b)
    (busy : List Nat) (live : busy ≠ []) :
    ∃ v ∈ busy, ∀ u ∈ busy, ¬ SettlementPlan.before edge (height v + 1) u v := by
  have h : busy.map height ≠ [] := by simpa using live
  obtain ⟨v, hv, eq⟩ := List.mem_map.mp (List.min_mem h)
  refine ⟨v, hv, fun u hu wait => ?_⟩
  have path := (SettlementPlan.waits_iff_reaches edge height dag u v).mp wait
  have less : height u < height v := by
    clear eq hv wait
    induction path with
    | single e => exact dag _ _ e
    | tail _ e ih => exact Nat.lt_trans ih (dag _ _ e)
  have le : (busy.map height).min h ≤ height u := List.min_le_of_mem (List.mem_map_of_mem hu)
  omega

def visits (groups : Nat) : List Nat → Nat
  | [] => 0
  | _::rest => groups + visits groups rest

theorem frontier_visits_bounded (groups : Nat) (waves : List Nat)
    (progress : ∀ n ∈ waves, 0 < n) : visits groups waves ≤ groups * waves.sum := by
  induction waves with
  | nil => simp [visits]
  | cons n rest ih =>
    have hn := Nat.mul_le_mul_left groups (show 1 ≤ n from progress n (by simp))
    have ht := ih (fun m hm => progress m (by simp [hm]))
    simp only [visits, List.sum_cons, Nat.mul_add]
    omega

def canRead (writers withdrawals names : Nat) :=
  writers == 0 && withdrawals == 0 && names == 0

def completionVector : List Nat := [2,1,0]
theorem completion_vector :
    canRead 0 0 1 = false ∧ canRead 0 1 0 = false ∧ canRead 1 0 0 = false ∧
    [2,1,0].filter (fun _ => canRead 0 0 0) = completionVector := by decide
/-- At the fixed point each upstream policy is itself an input. -/
def release (direct included : List Nat) (emits : Bool) : Option Nat :=
  let gate := (direct ++ included).foldl max 0
  if gate < 2 && (!emits || gate == 0) then some gate else none

private theorem dominates (xs : List Nat) (start : Nat) :
    start ≤ xs.foldl max start ∧ ∀ x ∈ xs, x ≤ xs.foldl max start := by
  induction xs generalizing start with
  | nil => simp
  | cons a xs ih =>
    obtain ⟨h, rest⟩ := ih (max start a)
    simp only [List.foldl_cons, List.mem_cons]
    exact ⟨Nat.le_trans (Nat.le_max_left _ _) h, fun x hx => hx.elim
      (fun e => e.symm ▸ Nat.le_trans (Nat.le_max_right _ _) h) (rest x)⟩

theorem released_policy_dominates (direct included : List Nat) (emits : Bool) (out : Nat)
    (ok : release direct included emits = some out) :
    out < 2 ∧ (emits = true → out = 0) ∧
    ∀ x ∈ direct ++ included, x ≤ out := by
  unfold release at ok
  dsimp only at ok
  split at ok
  · rename_i condition
    cases ok
    simp only [Bool.and_eq_true, decide_eq_true_eq] at condition
    exact ⟨condition.1, fun e => by simpa [e] using condition.2, (dominates _ _).2⟩
  · contradiction

def releaseVector : List Nat := [0,1,3,3,3]
def releases : List Nat :=
  [release [0] [] false, release [0] [1] false, release [2] [] false,
   release [] [2] false, release [] [1] true].map (fun x => x.getD 3)

theorem release_vector : releases = releaseVector := by decide

/-- The trace contains attempts, including calls whose errors were caught. -/
def latched (allowed : List Nat) : Bool → List Nat → Bool
  | failed, [] => failed
  | failed, x :: xs => latched allowed (failed || !(allowed.contains x)) xs

theorem latched_reads_are_declared (allowed xs : List Nat) (failed : Bool)
    (ok : latched allowed failed xs = false) :
    failed = false ∧ ∀ x ∈ xs, x ∈ allowed := by
  induction xs generalizing failed with
  | nil => exact ⟨ok, by simp⟩
  | cons x xs ih =>
    obtain ⟨step, tail⟩ := ih _ ok
    simp at step
    exact ⟨step.1, fun a ha => (List.mem_cons.mp ha).elim
      (fun eq => eq.symm ▸ step.2) (tail a)⟩

theorem admitted_observation_subset (direct included xs : List Nat)
    (ok : latched (direct ++ included) false xs = false) :
    ∀ x ∈ xs, x ∈ direct ∨ x ∈ included := by
  exact fun x hx => List.mem_append.mp ((latched_reads_are_declared _ _ _ ok).2 x hx)

/-- 0..14 follow the declaration slots. 15 is the index's source. -/
def attempt (direct included : List Nat) (op : Nat) : Nat :=
  let key := if op == 3 then 3 else op
  let trace := if key == 5 then [key, 15] else [key]
  if latched (direct ++ included) false trace then 0 else 1

def declaredReadsVector : List Nat := [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1]
def observedReads : List Nat :=
  (List.range 15).map (attempt [] []) ++
  [attempt [5] [] 5, attempt [2] [] 3, attempt [] [0] 0]

theorem declared_reads_vector : observedReads = declaredReadsVector := by decide

end OrderedSettlement
