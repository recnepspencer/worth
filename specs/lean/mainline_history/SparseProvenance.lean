-- proof-mirror: crates/worth-runtime-world/src/history/catalog/mainline.rs:31-59 sha256:38062da4f4c2fe52ff5bf4775677fd6fd498069d96eba348e8816cb388cbe2da
-- proof-mirror: crates/worth-runtime-world/src/history/catalog/provenance.rs:67-106 sha256:c3d7c00e29523c60ebbc551f1433f21a38a7052ed6dcf4d7ff6d41c3e3e7101c
import Std

namespace SparseProvenance

-- Every first-parent position occupies a revision, including those with no
-- merge or patch to reconcile. The dense definition walks that whole suffix.
def dense (floor : Nat) : Nat → List (Option α) → List (Nat × α)
  | _, [] => []
  | atRevision, entry :: older =>
    if floor < atRevision then
      match entry with
      | none => dense floor (atRevision - 1) older
      | some made => (atRevision, made) :: dense floor (atRevision - 1) older
    else []

-- The sparse predecessor links describe the same events by distance from
-- the head. Dropping an ordinary position must still add one to every older
-- event's distance.
def farther (entry : Nat × α) : Nat × α := (entry.1 + 1, entry.2)

def index : List (Option α) → List (Nat × α)
  | [] => []
  | none :: older => (index older).map farther
  | some made :: older => (0, made) :: (index older).map farther

def since (floor revision : Nat) : List (Nat × α) → List (Nat × α)
  | [] => []
  | (distance, made) :: older =>
    let observed := revision - distance
    if floor < observed then (observed, made) :: since floor revision older
    else []

theorem since_farther (floor revision : Nat) (rows : List (Nat × α)) :
    since floor revision (rows.map farther) = since floor (revision - 1) rows := by
  induction rows with
  | nil => rfl
  | cons row older ih =>
    rcases row with ⟨distance, made⟩
    have landed : revision - (distance + 1) = revision - 1 - distance := by omega
    simp only [List.map_cons, farther, since, landed, ih]

theorem since_at_or_below_floor (floor revision : Nat) (rows : List (Nat × α))
    (covered : revision ≤ floor) : since floor revision rows = [] := by
  cases rows with
  | nil => rfl
  | cons row older =>
    rcases row with ⟨distance, made⟩
    have excluded : ¬ floor < revision - distance := by omega
    simp [since, excluded]

theorem recovers_dense_revisions (floor revision : Nat) (positions : List (Option α)) :
    since floor revision (index positions) = dense floor revision positions := by
  induction positions generalizing revision with
  | nil => rfl
  | cons entry older ih =>
    by_cases uncovered : floor < revision
    · cases entry <;> simp [index, dense, since, uncovered, since_farther, ih]
    · have covered : revision ≤ floor := by omega
      rw [since_at_or_below_floor floor revision _ covered]
      simp [dense, uncovered]

end SparseProvenance
