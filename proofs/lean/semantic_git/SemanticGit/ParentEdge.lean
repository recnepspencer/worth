/-!
# The parent a commit's change is taken against



proof-mirror: crates/worth-runtime-world-history-dag/src/dag/parent_edge.rs:7-25 sha256:9269d15c6570d4eca4fb3cf28885b790f7dba6b94e87f4ddd582a3587e666613
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/parent_edge.rs:39-77 sha256:18c3e0d52235b00a0c5c8f8ebcbb6b2e50f3afcd02d31f5ab9708d843ffdd4e4

Models `select_parent` (`crates/worth-runtime-world-history-dag/src/dag/parent_edge.rs`).

* `selected_edge_exists`: a selected edge is one the commit has, and the one named.
* `merge_edge_must_be_named`: a merge has two changes, and is never given one unnamed.
* `unnamed_selects_the_only_edge`, `every_edge_is_selectable`: nothing else is refused.
-/
namespace SemanticGit.ParentEdge

/-- Rust `CommitParentEdge`. -/
inductive Edge where
  | mainline
  | mergedSource
deriving DecidableEq, Repr

def Edge.index : Edge → Nat
  | .mainline => 0
  | .mergedSource => 1

/-- Rust `ParentSelectionDenial`. -/
inductive Denial where
  | rootCommit
  | parentNotNamed
  | noSuchParent (index : Nat)
deriving DecidableEq, Repr

/-- Rust `select_parent`. -/
def selectParent (parents : Nat) : Option Nat → Except Denial Edge
  | none =>
    if parents = 0 then .error .rootCommit
    else if parents = 1 then .ok .mainline
    else .error .parentNotNamed
  | some 0 => if parents = 0 then .error .rootCommit else .ok .mainline
  | some 1 =>
    if parents = 0 then .error .rootCommit
    else if parents = 2 then .ok .mergedSource
    else .error (.noSuchParent 1)
  | some (index + 2) =>
    if parents = 0 then .error .rootCommit else .error (.noSuchParent (index + 2))

theorem selected_edge_exists {parents : Nat} (bounded : parents ≤ 2) {named : Option Nat}
    {edge : Edge} (h : selectParent parents named = .ok edge) :
    edge.index < parents ∧ ∀ index, named = some index → edge.index = index := by
  unfold selectParent at h
  split at h
  · split at h
    · cases h
    · split at h
      · cases h; rename_i one; exact ⟨by simp [Edge.index, one], by simp⟩
      · cases h
  · split at h
    · cases h
    · cases h; exact ⟨by simp [Edge.index]; omega, by simp [Edge.index]⟩
  · split at h
    · cases h
    · split at h
      · cases h; rename_i two; exact ⟨by simp [Edge.index, two], by simp [Edge.index]⟩
      · cases h
  · split at h <;> cases h

theorem merge_edge_must_be_named : selectParent 2 none = .error .parentNotNamed := rfl

theorem unnamed_selects_the_only_edge : selectParent 1 none = .ok .mainline := rfl

theorem every_edge_is_selectable {parents : Nat} (bounded : parents ≤ 2) (edge : Edge)
    (here : edge.index < parents) : selectParent parents (some edge.index) = .ok edge := by
  cases edge with
  | mainline => simp only [Edge.index] at here; simp [selectParent, Edge.index]; omega
  | mergedSource =>
    simp only [Edge.index] at here
    have : parents = 2 := by omega
    simp [selectParent, Edge.index, this]

end SemanticGit.ParentEdge
