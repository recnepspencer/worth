/-!
# Reachability over a closure graph

`Reach E x y`: `y` is reachable from `x` in one or more `E` steps. This is
the relation the maintained closure stores (`RelationReachabilityIndex`):
a pair `(x, y)` is present iff `Reach E x y` over the closure graph's edges.
Cycles need no special case: `Reach E x x` holds exactly when `x` lies on a
cycle.
-/
namespace ReachabilityClosure

/-- A closure graph: the edge relation between endpoints. -/
abbrev Graph (V : Type) := V → V → Prop

/-- One or more steps along `E`. -/
inductive Reach {V : Type} (E : Graph V) : V → V → Prop
  | edge {x y : V} : E x y → Reach E x y
  | cons {x z y : V} : E x z → Reach E z y → Reach E x y

variable {V : Type}

theorem Reach.trans {E : Graph V} {x y z : V} (hxy : Reach E x y) (hyz : Reach E y z) :
    Reach E x z := by
  induction hxy with
  | edge h => exact Reach.cons h hyz
  | cons h _ ih => exact Reach.cons h (ih hyz)

theorem Reach.snoc {E : Graph V} {x y z : V} (hxy : Reach E x y) (h : E y z) :
    Reach E x z :=
  hxy.trans (Reach.edge h)

theorem Reach.mono {E F : Graph V} (sub : ∀ a b, E a b → F a b) {x y : V}
    (h : Reach E x y) : Reach F x y := by
  induction h with
  | edge h => exact Reach.edge (sub _ _ h)
  | cons h _ ih => exact Reach.cons (sub _ _ h) ih

/-- A closure `C` represents `Reach E`. -/
def Represents (C : Graph V) (E : Graph V) : Prop :=
  ∀ x y, C x y ↔ Reach E x y

/-- The pairs a path through the edge `u -> v` can join: `x` is `u` or
reaches it, and `y` is `v` or is reached from it. -/
def Through (C : Graph V) (u v : V) : Graph V :=
  fun x y => (x = u ∨ C x u) ∧ (y = v ∨ C v y)

/-- `E` with the edge `u -> v` added. -/
def addEdge (E : Graph V) (u v : V) : Graph V :=
  fun a b => E a b ∨ (a = u ∧ b = v)

/-- `E` without the edge `u -> v` (its last relation removed). -/
def removeEdge (E : Graph V) (u v : V) : Graph V :=
  fun a b => E a b ∧ ¬(a = u ∧ b = v)

end ReachabilityClosure
