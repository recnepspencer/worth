import ReachabilityClosure.Reach

-- Production Rust this model mirrors (`python3 specs/proof_mirror_check.py`):
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/commit.rs:32-88 sha256:6ce94b9a3c282dc9d794258e6cbdbaa5bc5caa29f055e6912ffa57d355e49d53
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:92-142 sha256:c3e6b27934f8375c93811d70cd8ddd7b67fae03e283c9e219c461e27e38cacea
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:162-183 sha256:0c4dc65b1490eda6ab6527ff4f9bfe2774163422f06c5e6f2071c032522a59ef
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:268-297 sha256:f7580939abc8add1ec714c110905e04d27a252a7760957093365b7b54b0f27bd
-- proof-mirror: crates/worth-relational-branch/src/indexes/data/relation_reachability/closure.rs:321-331 sha256:ec7fa2fb0555227992400e0154872fbcc38192664072bd5863879f9bbbfe1e87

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
