import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:102-152 sha256:e286c462ae9b1b11a40269d1e80e6efd96e16f5241db4ecbcc2a43c310fdaef5
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:201-227 sha256:3c9cdd812ca6a64ddff784a7ee33575cb139f2a40fbc2f26767b35370b818859
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:229-282 sha256:d9befdb3ce0d564d0daaa5a5fbffec5c94233f826eb62c993cf6fe4c253def14
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:315-334 sha256:b30c4e6b8ec8e667ad8eed4fa4563af57de1b91ae463017e96e5d79c4b002e18
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/edges.rs:94-124 sha256:82aacb1f7306b530d8b78bdfc6bcffd58f6e13ea92d47bd4e2c8a31e59b34f66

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
