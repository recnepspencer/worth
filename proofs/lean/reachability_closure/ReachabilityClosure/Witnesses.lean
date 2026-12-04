import ReachabilityClosure.Delete

/-!
# Negative witnesses: the two ways a cheaper deletion goes wrong

* `survivors_alone_drop_an_alternative_path`: skipping re-derivation (keeping
  only the survivors) loses a pair a remaining path still joins. In a
  diamond `0 -> 1 -> 3`, `0 -> 2 -> 3`, cutting `0 -> 1` makes `(0, 3)` a
  candidate, yet `0 -> 2 -> 3` still reaches.
* `cycle_candidates_support_each_other`: in the cycle `0 -> 1 -> 2 -> 0`, cut
  `2 -> 0`. The candidate `(0, 0)` has a remaining edge `0 -> 1` to the
  candidate `(1, 0)`, so a re-derivation that lets candidates support one
  another (a greatest fixed point, or support counting) keeps it, but `0`
  no longer reaches itself. `Rederived` is least, and keeps it out.
-/
namespace ReachabilityClosure

def diamond : Graph Nat := fun a b =>
  (a = 0 ∧ b = 1) ∨ (a = 0 ∧ b = 2) ∨ (a = 1 ∧ b = 3) ∨ (a = 2 ∧ b = 3)

theorem survivors_alone_drop_an_alternative_path :
    ¬Survives (Reach diamond) 0 1 0 3 ∧ Reach (removeEdge diamond 0 1) 0 3 := by
  constructor
  · intro ⟨_, notThrough⟩
    exact notThrough ⟨Or.inl rfl, Or.inr (Reach.edge (Or.inr (Or.inr (Or.inl ⟨rfl, rfl⟩))))⟩
  · refine Reach.cons (z := 2) ⟨Or.inr (Or.inl ⟨rfl, rfl⟩), by omega⟩ (Reach.edge ?_)
    exact ⟨Or.inr (Or.inr (Or.inr ⟨rfl, rfl⟩)), by omega⟩

def triangle : Graph Nat := fun a b =>
  (a = 0 ∧ b = 1) ∨ (a = 1 ∧ b = 2) ∨ (a = 2 ∧ b = 0)

/-- Every remaining path climbs: the cut triangle is acyclic. -/
private theorem climbs {x y : Nat} (h : Reach (removeEdge triangle 2 0) x y) : x < y := by
  induction h with
  | edge e => rcases e with ⟨⟨rfl, rfl⟩ | ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩, cut⟩ <;> simp_all
  | cons e _ ih => rcases e with ⟨⟨rfl, rfl⟩ | ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩, cut⟩ <;> simp_all <;> omega

theorem cycle_candidates_support_each_other :
    Through (Reach triangle) 2 0 0 0 ∧
    removeEdge triangle 2 0 0 1 ∧
    Through (Reach triangle) 2 0 1 0 ∧
    ¬Reach (removeEdge triangle 2 0) 0 0 := by
  have e01 : triangle 0 1 := Or.inl ⟨rfl, rfl⟩
  have e12 : triangle 1 2 := Or.inr (Or.inl ⟨rfl, rfl⟩)
  refine ⟨⟨Or.inr (Reach.cons e01 (Reach.edge e12)), Or.inl rfl⟩,
    ⟨e01, by omega⟩, ⟨Or.inr (Reach.edge e12), Or.inl rfl⟩, ?_⟩
  intro h
  exact absurd (climbs h) (Nat.lt_irrefl 0)

end ReachabilityClosure
