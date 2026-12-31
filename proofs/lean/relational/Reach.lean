/- Assumptions & Code-Path Map
System guarantees: walk_true_sound, walk_false_complete, rank_prune_sound,
prune_keeps_target and truncated_is_not_false.
Graph lists are the visible owner-local union yielded by scan_visible in
crates/worth-relational/src/view/walks.rs,
crates/worth-relational/src/commit/adjacency.rs and
crates/worth-relational/src/walks/derived.rs.
Hidden edges are absent before fuel accounting (hidden_bridge_spends_no_visible_row_or_edge_and_cannot_change_refusal).
crates/worth-relational/src/walks/mod.rs::breadth_first visits a distinct frontier, tracking every
expanded range. Exhausted fuel has no Boolean interpretation. We model
complete levels and refusal, abstracting order within a level, early
success within a range, and the point at which each resource runs out.
crates/worth-relational/src/walks/reach.rs::Frontier::visit tests the target before rank exclusion.
Strict rank growth is supplied by crates/worth-relational/src/commit/topological.rs, tested by
rank_excludes_only_settled_branches_and_target_stops_before_next_relation.
Unmodeled: authority issuance, page layout and draft disclosure fences.
Rust witnesses:
  crates/worth-query-host/tests/suite/stockroom/pick_order/reachability.rs::reach_vector_agrees_with_both_models
-/
import Std
namespace Reach

abbrev Graph := Nat → List Nat
inductive Path (g : Graph) (s : Nat) : Nat → Prop where
  | root : Path g s s
  | hop {u v} : Path g s u → v ∈ g u → Path g s v

def keep (r : Nat → Nat) (t x : Nat) := decide (x = t ∨ r x < r t)
def prune (g : Graph) (r : Nat → Nat) (t : Nat) : Graph :=
  fun x => if r x < r t then (g x).filter (keep r t) else []

theorem prune_keeps_target (r : Nat → Nat) (t : Nat) : keep r t t = true := by
  simp [keep]

def Rises (g : Graph) (r : Nat → Nat) := ∀ u v, v ∈ g u → r u < r v

theorem rank_prune_sound (g : Graph) (r : Nat → Nat) (s t : Nat) (rise : Rises g r) :
    Path (prune g r t) s t ↔ Path g s t := by
  constructor
  · intro h
    suffices ∀ x, Path (prune g r t) s x → Path g s x from this t h
    clear h
    intro x h
    induction h with
    | root => exact .root
    | hop _ edge ih =>
      unfold prune at edge
      split at edge
      · exact .hop ih (List.mem_filter.mp edge).1
      · simp at edge
  · suffices ∀ x, Path g s x → (x = t ∨ r x < r t) → Path (prune g r t) s x from
      fun h => this t h (.inl rfl)
    intro x h
    induction h with
    | root => exact fun _ => .root
    | @hop u v _ edge ih =>
      intro before
      have less : r u < r t := by
        have uv := rise u v edge
        rcases before with eq | lt
        · exact eq ▸ uv
        · exact Nat.lt_trans uv lt
      apply Path.hop (ih (.inr less))
      simp [prune, less, edge, keep, before]

def fresh (g : Graph) (seen layer : List Nat) :=
  ((layer.flatMap g).filter fun x => decide (x ∉ seen)).eraseDups

theorem fresh_iff (g : Graph) (seen layer : List Nat) (x : Nat) :
    x ∈ fresh g seen layer ↔ (∃ u ∈ layer, x ∈ g u) ∧ x ∉ seen := by
  simp [fresh]

def finish (truncated : Bool) : Option Bool :=
  if truncated then none else some false

theorem truncated_is_not_false : finish true ≠ some false := by decide

-- Fuel bounds the number of complete expansions. A closed frontier
-- remains decisive at the exact bound.
def bfs (g : Graph) (t : Nat) : Nat → List Nat → List Nat → Option Bool
  | 0, seen, layer =>
    if t ∈ seen then some true else finish (!(fresh g seen layer).isEmpty)
  | n+1, seen, layer =>
    if t ∈ seen then some true else
    let add := fresh g seen layer
    if add.isEmpty then some false else bfs g t n (seen ++ add) add

def walk (g : Graph) (s t fuel : Nat) := bfs g t fuel [s] [s]

theorem walk_true_sound (g : Graph) (s t fuel : Nat) :
    walk g s t fuel = some true → Path g s t := by
  suffices ∀ seen layer, (∀ x ∈ seen, Path g s x) → (∀ x ∈ layer, x ∈ seen) →
      bfs g t fuel seen layer = some true → Path g s t by
    apply this [s] [s] <;> simp [Path.root]
  induction fuel with
  | zero =>
    intro seen layer ok _ h
    simp only [bfs, finish] at h
    split at h
    · exact ok t ‹_›
    · split at h <;> contradiction
  | succ n ih =>
    intro seen layer ok sub h
    simp only [bfs] at h
    split at h
    · exact ok t ‹_›
    · split at h
      · contradiction
      · refine ih _ _ ?_ (fun _ hm => List.mem_append_right _ hm) h
        intro x hx
        rcases List.mem_append.mp hx with h | h
        · exact ok x h
        · obtain ⟨⟨u, hu, edge⟩, _⟩ := (fresh_iff ..).mp h
          exact .hop (ok u (sub u hu)) edge

def Covered (g : Graph) (seen layer : List Nat) :=
  ∀ u ∈ seen, ∀ v ∈ g u, v ∈ seen ∨ u ∈ layer

private theorem closed {g : Graph} {s t : Nat} {seen layer : List Nat}
    (root : s ∈ seen) (cover : Covered g seen layer) (empty : fresh g seen layer = [])
    (path : Path g s t) : t ∈ seen := by
  induction path with
  | root => exact root
  | @hop u v _ edge ih =>
    rcases cover u ih v edge with mem | frontier
    · exact mem
    · by_cases h : v ∈ seen
      · exact h
      · have m := (fresh_iff g seen layer v).mpr ⟨⟨u,frontier,edge⟩,h⟩
        simp [empty] at m

theorem walk_false_complete (g : Graph) (s t fuel : Nat) :
    walk g s t fuel = some false → ¬ Path g s t := by
  suffices ∀ seen layer, s ∈ seen → Covered g seen layer →
      bfs g t fuel seen layer = some false → ¬ Path g s t by
    apply this [s] [s] <;> simp [Covered]
  induction fuel with
  | zero =>
    intro seen layer root cover h path
    simp [bfs, finish] at h
    split at h
    · contradiction
    next absent =>
      split at h
      · exact absent (closed root cover ‹_› path)
      · contradiction
  | succ n ih =>
    intro seen layer root cover h path
    simp only [bfs] at h
    split at h
    · contradiction
    next absent =>
      split at h
      next empty => exact absent (closed root cover (by simpa using empty) path)
      next =>
        refine ih _ _ (List.mem_append_left _ root) ?_ h path
        intro u hu v edge
        rcases List.mem_append.mp hu with old | new
        · left
          by_cases hv : v ∈ seen
          · exact List.mem_append_left _ hv
          · exact List.mem_append_right _ ((fresh_iff ..).mpr
              ⟨⟨u,(cover u old v edge).resolve_left hv,edge⟩,hv⟩)
        · exact .inr new

def chain : Graph := fun x => if x < 2 then [x+1] else []
def code : Option Bool → Nat | none => 2 | some false => 0 | some true => 1
def reach_vector : List Nat := [1, 1, 0, 2, 0]
theorem vector_conforms :
    [code (walk chain 0 0 0), code (walk chain 0 2 2), code (walk chain 0 3 2),
     code (walk chain 0 2 1), code (walk (prune chain id 0) 1 0 0)] = reach_vector := by decide
end Reach
