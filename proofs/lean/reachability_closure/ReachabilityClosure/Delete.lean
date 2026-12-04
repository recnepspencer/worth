import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:32-88 sha256:6ce94b9a3c282dc9d794258e6cbdbaa5bc5caa29f055e6912ffa57d355e49d53
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:92-142 sha256:c3e6b27934f8375c93811d70cd8ddd7b67fae03e283c9e219c461e27e38cacea
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:185-211 sha256:03c6cc3657dc2be7af64971dda8e5b8e2fe3d3fa1186020c34e39d738507f0d6
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:213-266 sha256:dfe9c0487e6bf9315b05410f5da0448b78d1bfe2de45925065717bd55f98efd5
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:299-318 sha256:21e0ead261fcda94e69a0b407008bd38e5efa6934818cf83b14fde2e503ffd89
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/edges.rs:106-136 sha256:f9f21a0a9c44a7729196a5ceefa35d428977e3201350348857a2f4320725a326

/-!
# Delete-and-rederive keeps `closure = reach(graph)`

Deleting `u -> v` (`RelationReachabilityIndex::delete_edge`):

1. over-delete every candidate pair `K = Through C u v`: the only pairs a
   path through the edge can join;
2. keep the survivors `S = C \ K`: no path joining them used the edge;
3. re-derive `R`, the least set of candidates `(x, y)` with a remaining edge
   `x -> z` where `z = y`, or `(z, y)` survived, or `(z, y)` was re-derived
   (`rederive_column` computes it, per target column, with shortest
   distances).

`delete_closure`: `S ∪ R` represents the graph without the edge. Cycles are
included with no special case: a cycle through the cut edge is a set of
candidates whose only support is each other, and the least set `R` keeps
none of them unless a remaining path reaches out of the cycle.
-/
namespace ReachabilityClosure

variable {V : Type}

/-- Survivors: closure pairs no path through the cut edge can join. -/
def Survives (C : Graph V) (u v : V) : Graph V :=
  fun x y => C x y ∧ ¬Through C u v x y

/-- Re-derived candidates over the remaining edges `E'`. -/
inductive Rederived (C : Graph V) (u v : V) (E' : Graph V) : V → V → Prop
  | direct {x y : V} : Through C u v x y → E' x y → Rederived C u v E' x y
  | survivor {x z y : V} : Through C u v x y → E' x z → Survives C u v z y →
      Rederived C u v E' x y
  | chain {x z y : V} : Through C u v x y → E' x z → Rederived C u v E' z y →
      Rederived C u v E' x y

/-- An old path either avoids the cut edge or joins a candidate pair. -/
theorem avoids_or_through {C E : Graph V} {u v x y : V} (hC : Represents C E)
    (h : Reach E x y) : Reach (removeEdge E u v) x y ∨ Through C u v x y := by
  induction h with
  | @edge a b h =>
    by_cases cut : a = u ∧ b = v
    · exact Or.inr ⟨Or.inl cut.1, Or.inl cut.2⟩
    · exact Or.inl (Reach.edge ⟨h, cut⟩)
  | @cons a z b h rest ih =>
    by_cases cut : a = u ∧ z = v
    · obtain ⟨rfl, rfl⟩ := cut
      exact Or.inr ⟨Or.inl rfl, Or.inr ((hC _ b).mpr rest)⟩
    · rcases ih with ih | ⟨hz, hb⟩
      · exact Or.inl (Reach.cons ⟨h, cut⟩ ih)
      · refine Or.inr ⟨Or.inr ?_, hb⟩
        rcases hz with rfl | hz
        · exact (hC a z).mpr (Reach.edge h)
        · exact (hC a u).mpr (Reach.cons h ((hC z u).mp hz))

theorem survivor_reaches {C E : Graph V} {u v x y : V} (hC : Represents C E)
    (h : Survives C u v x y) : Reach (removeEdge E u v) x y := by
  rcases avoids_or_through hC ((hC x y).mp h.1) with ok | bad
  · exact ok
  · exact absurd bad h.2

theorem rederived_reaches {C E : Graph V} {u v x y : V} (hC : Represents C E)
    (h : Rederived C u v (removeEdge E u v) x y) : Reach (removeEdge E u v) x y := by
  induction h with
  | direct _ e => exact Reach.edge e
  | survivor _ e s => exact Reach.cons e (survivor_reaches hC s)
  | chain _ e _ ih => exact Reach.cons e ih

/-- `delete_closure`: survivors plus re-derived candidates represent the
graph without `u -> v`. -/
theorem delete_closure {C E : Graph V} {u v : V} (hC : Represents C E) :
    Represents (fun x y => Survives C u v x y ∨ Rederived C u v (removeEdge E u v) x y)
      (removeEdge E u v) := by
  intro x y
  constructor
  · rintro (h | h)
    · exact survivor_reaches hC h
    · exact rederived_reaches hC h
  · intro h
    have old : ∀ {a b}, Reach (removeEdge E u v) a b → C a b := fun h =>
      (hC _ _).mpr (h.mono (fun _ _ e => e.1))
    induction h with
    | @edge a b e =>
      by_cases k : Through C u v a b
      · exact Or.inr (Rederived.direct k e)
      · exact Or.inl ⟨old (Reach.edge e), k⟩
    | @cons a z b e rest ih =>
      by_cases k : Through C u v a b
      · rcases ih with s | r
        · exact Or.inr (Rederived.survivor k e s)
        · exact Or.inr (Rederived.chain k e r)
      · exact Or.inl ⟨old (Reach.cons e rest), k⟩

end ReachabilityClosure
