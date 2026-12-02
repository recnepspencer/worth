/-!
# Step-counted computations (`TimeM`)

`TimeM α` pairs a computed value with the exact step/fault count spent computing it,
following the convention established in `proofs/lean/persistent_naming/PersistentNaming/TimeM.lean`
and `proofs/lean/canonical_group_delta/CanonicalGroupDelta/TimeM.lean`.

Step-count infrastructure only; carries no `proof-mirror:` pin.
-/
namespace LazyColdReopen

/-- A computed value together with the number of unit steps (or cold page faults) spent. -/
structure TimeM (α : Type) where
  val : α
  steps : Nat
  deriving DecidableEq, Repr

namespace TimeM

/-- Zero-step pure value. -/
def pure {α : Type} (a : α) : TimeM α := ⟨a, 0⟩

/-- One unit step producing `a`. -/
def tick {α : Type} (a : α) : TimeM α := ⟨a, 1⟩

/-- Explicit step cost `c` producing `a`. -/
def cost {α : Type} (c : Nat) (a : α) : TimeM α := ⟨a, c⟩

/-- Sequential composition summing step counts. -/
def bind {α β : Type} (m : TimeM α) (f : α → TimeM β) : TimeM β :=
  ⟨(f m.val).val, m.steps + (f m.val).steps⟩

@[simp] theorem pure_val {α : Type} (a : α) : (pure a).val = a := rfl
@[simp] theorem pure_steps {α : Type} (a : α) : (pure a).steps = 0 := rfl

@[simp] theorem tick_val {α : Type} (a : α) : (tick a).val = a := rfl
@[simp] theorem tick_steps {α : Type} (a : α) : (tick a).steps = 1 := rfl

@[simp] theorem cost_val {α : Type} (c : Nat) (a : α) : (cost c a).val = a := rfl
@[simp] theorem cost_steps {α : Type} (c : Nat) (a : α) : (cost c a).steps = c := rfl

@[simp] theorem bind_val {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).val = (f m.val).val := rfl

@[simp] theorem bind_steps {α β : Type} (m : TimeM α) (f : α → TimeM β) :
    (bind m f).steps = m.steps + (f m.val).steps := rfl

end TimeM

end LazyColdReopen
