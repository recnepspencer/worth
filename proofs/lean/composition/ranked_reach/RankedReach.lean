/- Assumptions & Code-Path Map
System guarantee: settled_reach_eq_graph. An answered query equals path
existence in the disclosed graph, including a negative result.
crates/worth-relational/src/commit/topological.rs::Graph::load restricts edges to one membership and
settle_topological_ranks establishes strict order. The fast case uses
TopologicalRank.added_edges_preserve_order. crates/worth-relational/src/walks/reach.rs::ReachPlan::rule
checks the family and crates/worth-relational/src/view/walks.rs::VisibleReach checks each visible hop.
The subset hypothesis is witnessed by settled_vector and refused by
assembly_rejects_a_reach_outside_the_installed_family. The mutant accepts
rank alone at this boundary. The Rust test reach_vector_agrees_with_both_models
replays a repaired mixed path with an unreachable later task.
Unmodeled: access decisions, physical range order, storage and retries.
Rust witnesses:
  crates/worth-query-host/tests/suite/stockroom/pick_order/reachability.rs::reach_vector_agrees_with_both_models
-/
import TopologicalRank
import Reach
namespace RankedReach
open Reach TopologicalRank

def answer (g : Graph) (r : Rank) (s t fuel : Nat) :=
  walk (prune g r t) s t fuel

def Within (g : Graph) (xs : List Nat) (es : Edges) :=
  ∀ u v, v ∈ g u → u ∈ xs ∧ v ∈ xs ∧ (u,v) ∈ es

theorem settled_reach_eq_graph (g : Graph) (xs : List Nat) (es : Edges) (r : Rank)
    (valid : Valid xs es r) (subset : Within g xs es) (s t fuel : Nat) (b : Bool)
    (done : answer g r s t fuel = some b) : b = true ↔ Path g s t := by
  have rise : Rises g r := by
    intro u v edge
    obtain ⟨hu,hv,he⟩ := subset u v edge
    exact (valid u hu v hv).2 he
  rw [← rank_prune_sound g r s t rise]
  cases b with
  | true => exact iff_of_true rfl (walk_true_sound _ _ _ _ done)
  | false => exact iff_of_false (by decide) (walk_false_complete _ _ _ _ done)

def mixed : Edges := [(0,1),(1,2)]
def hints : Old := fun i => [2,0,1,3][i]?
def settled_vector : List Nat := [0,1,2,3,1,0]
theorem settled_conforms :
    (settle [0,1,2,3] mixed hints).map (fun r =>
      [r 0,r 1,r 2,r 3,code (answer chain r 0 2 2),code (answer chain r 0 3 2)]) =
      some settled_vector ∧ Within chain [0,1,2,3] mixed := by
  constructor
  · decide +kernel
  · intro u v h
    simp [chain] at h
    have cases : u = 0 ∨ u = 1 := by omega
    obtain ⟨_,rfl⟩ := h
    rcases cases with rfl | rfl <;> decide
end RankedReach
