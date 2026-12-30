import SignalEquiv
import PostCheckpointEquivalence

/- Assumptions & Code-Path Map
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
Rust witnesses:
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
end OrderedSettlement
