/-
The over-budget mark: closure ∪ fallback = reach.

A maintained closure is either exact (it represents `Reach E` of its edges,
which the insertion and delete-and-rederive theorems keep) or over budget:
its graph exceeds the declared capacity, it holds no pairs, and every read of
it falls back to walking the graph live, which answers `Reach E` itself.

A commit settles the closure from its final edges: when the final graph fits
the capacity, the closure is exact; otherwise it is over budget. Capacity
never refuses the commit. Whichever state results, every read answers
reachability over the commit's own edges.
-/
import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:32-83 sha256:b2cb43d050586a6f093b83149df424f964126fc7a6c0ffd632e71d1c27a8cf64
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:85-118 sha256:3d158030e7aa0c47724aace3e1c224ddafa4a0a37adf3dc7de9094e59f3d819d
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/rebuild.rs:18-59 sha256:ebaf1fa037c5de42289a122a15389e88a255dbc1d7aa5d7e797b298d8f3a4b1e

namespace ReachabilityClosure

variable {V : Type}

/-- A maintained closure: every pair, or over budget (no pairs). -/
inductive ClosureState (V : Type) where
  | exact (C : Graph V)
  | overBudget

/-- What a read of the closure answers: an exact closure's pair, or the live
walk's reachability over the edges. -/
def answer (E : Graph V) : ClosureState V → Graph V
  | .exact C => C
  | .overBudget => Reach E

/-- The invariant the kernel keeps: an exact state represents reach. -/
def Kept (E : Graph V) : ClosureState V → Prop
  | .exact C => Represents C E
  | .overBudget => True

/-- Closure ∪ fallback = reach: every read of a kept state answers
reachability over its edges. -/
theorem answer_represents (E : Graph V) (s : ClosureState V) (h : Kept E s) :
    Represents (answer E s) E := by
  cases s with
  | exact C => exact h
  | overBudget => intro x y; exact Iff.rfl

/-- A commit's settle: given the exact closure `C` of the final edges `E`,
the stored state is `exact C` when it fits and `overBudget` otherwise. -/
def settle (fits : Bool) (C : Graph V) : ClosureState V :=
  if fits then .exact C else .overBudget

/-- Whatever the capacity decides, the settled state is kept, so every read
after the commit answers reachability over the commit's edges. -/
theorem settle_answer (E : Graph V) (C : Graph V) (hC : Represents C E) (fits : Bool) :
    Represents (answer E (settle fits C)) E := by
  apply answer_represents
  cases fits with
  | true => exact hC
  | false => trivial

end ReachabilityClosure
