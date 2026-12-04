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

`answer_represents` holds by definition of `answer`: its content is that the
production reader takes exactly these two branches. The pins below bind the
kernel's settle (`apply_relations`, `canonical`, `rederive_all`) and the
evaluator's choice (`covering_closure` and `reachability` answer from an
exact closure or materialization only, `fallbacks` counts the steps and
paths that walk live), so changing either
side of that choice fails the mirror check. The live walk answers `Reach`
within its own execution budget (layer 1).
-/
import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:38-94 sha256:6ce94b9a3c282dc9d794258e6cbdbaa5bc5caa29f055e6912ffa57d355e49d53
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:96-129 sha256:3d158030e7aa0c47724aace3e1c224ddafa4a0a37adf3dc7de9094e59f3d819d
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/rebuild.rs:18-70 sha256:4dc764b4f4335defe78a21b67c2c24d1298c8df24d293ef721cde96129e07110
-- proof-mirror: crates/worth-relational-mutation/src/authorization/reachability_index.rs:120-144 sha256:7b037babb8bfee50b1eee302c6b35059a5a5641ba3e42ee1a9e7a9b956d2fda0
-- proof-mirror: crates/worth-relational-mutation/src/authorization/reachability_index.rs:211-228 sha256:4af78eca78cb9ccbf985f9a6bb6c2f193021b988a04b9aee984cff895b2e7a45
-- proof-mirror: crates/worth-relational-mutation/src/authorization/reachability_index.rs:247-278 sha256:0374a686bd983e081982d6ada325b3c7993a736c696e4571fde656deb538dd09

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
