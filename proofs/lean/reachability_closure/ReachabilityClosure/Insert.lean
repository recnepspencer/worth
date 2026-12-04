import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:60-85 sha256:16e16065ec8155b613edb197014e5e66c6a52aa5d078e667e4c652f0f435ccd5
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:133-154 sha256:28d9d517fa0a9a6c1b1cebb4c53883e6ee9bb6c125552624de8eb99957831471
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:239-270 sha256:f7c38cde69a18beeea50c736fbca1b883ee80df626d17b7a92f8a0332daa9610
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:294-304 sha256:f8565be51be29cc538d18efa1e6d77e5750892ad7ff6043786d194b23e4a7b4d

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
