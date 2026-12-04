import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:102-152 sha256:e286c462ae9b1b11a40269d1e80e6efd96e16f5241db4ecbcc2a43c310fdaef5
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:178-199 sha256:7360ee9a007ec796bc1b281980811b16c5581f1ad5222370bdb3307dc9485b6c
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:284-313 sha256:7a0939659549e5e512664bc795e0d4fc448c86678dda6a3070886f5db6307d92
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:337-347 sha256:f8565be51be29cc538d18efa1e6d77e5750892ad7ff6043786d194b23e4a7b4d

/-!
# Insertion keeps `closure = reach(graph)`

Inserting `u -> v` adds exactly the product `Through C u v`: every pair a
new path through the edge joins (`RelationReachabilityIndex::insert_edge`).
-/
namespace ReachabilityClosure

variable {V : Type}

/-- A new path from `x` to `y` through `u -> v`, from the old closure. -/
private theorem through_reaches {C E : Graph V} {u v x y : V} (hC : Represents C E)
    (h : Through C u v x y) : Reach (addEdge E u v) x y := by
  have sub : ∀ a b, E a b → addEdge E u v a b := fun a b h => Or.inl h
  have uv : Reach (addEdge E u v) u v := Reach.edge (Or.inr ⟨rfl, rfl⟩)
  rcases h with ⟨hx, hy⟩
  have xv : Reach (addEdge E u v) x v := by
    rcases hx with rfl | hx
    · exact uv
    · exact ((hC x u).mp hx |>.mono sub).trans uv
  rcases hy with rfl | hy
  · exact xv
  · exact xv.trans ((hC v y).mp hy |>.mono sub)

/-- `insert_closure`: the old closure plus `Through C u v` represents the
graph with `u -> v` added, cycles included. -/
theorem insert_closure {C E : Graph V} {u v : V} (hC : Represents C E) :
    Represents (fun x y => C x y ∨ Through C u v x y) (addEdge E u v) := by
  intro x y
  constructor
  · rintro (h | h)
    · exact ((hC x y).mp h).mono (fun a b h => Or.inl h)
    · exact through_reaches hC h
  · intro h
    induction h with
    | @edge a b h =>
      rcases h with h | ⟨rfl, rfl⟩
      · exact Or.inl ((hC a b).mpr (Reach.edge h))
      · exact Or.inr ⟨Or.inl rfl, Or.inl rfl⟩
    | @cons a z b h _ ih =>
      rcases h with h | ⟨rfl, rfl⟩
      · -- An old edge `a -> z` followed by a new-graph path from `z`.
        have az : Reach E a z := Reach.edge h
        rcases ih with ih | ⟨hz, hb⟩
        · exact Or.inl ((hC a b).mpr (az.trans ((hC z b).mp ih)))
        · refine Or.inr ⟨Or.inr ?_, hb⟩
          rcases hz with rfl | hz
          · exact (hC a z).mpr az
          · exact (hC a u).mpr (az.trans ((hC z u).mp hz))
      · -- The new edge itself, `u -> v`, then a path from `v`.
        rcases ih with ih | ⟨_, hb⟩
        · exact Or.inr ⟨Or.inl rfl, Or.inr ih⟩
        · exact Or.inr ⟨Or.inl rfl, hb⟩

end ReachabilityClosure
