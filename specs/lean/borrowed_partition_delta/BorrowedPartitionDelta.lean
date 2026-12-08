
import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/published_delta.rs:13-28 sha256:7b61918b95c83c616e8c0ea208d4e5bea480a8380907aba387823b87d00b1f5b
-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/published_delta.rs:66-74 sha256:84d5f6fc2732bfc30bd0a31bb456325429657c26af74709c243ec1e6c0f8cd75
-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/partition.rs:211-227 sha256:4674257ebc32d6f6b630c53f2d1059bd6357607ee688e2b19400fa456af16a60
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_publication.rs:94-95 sha256:a316c4db94442df7f7a90a03b0b3d94e1dc73e3755137355132c45f93d60e756
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_publication.rs:125-125 sha256:9a164e8e9c2b8fd234e8d3fecae4e8f447fce393bfa0cf2ec961264bbbddfce6
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_initialization.rs:50-50 sha256:9a164e8e9c2b8fd234e8d3fecae4e8f447fce393bfa0cf2ec961264bbbddfce6
-- proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/page_edit.rs:187-187 sha256:b207e3b12c472946149f358824eb3e712064644cab695f245241f36d0eb3652e
namespace BorrowedPartitionDelta

structure Row where
  truth : Nat
  branchPins : Nat
  replayPins : Nat
  snapshotPins : Nat
  deriving DecidableEq

def clear (row : Row) : Row := { row with branchPins := 0, replayPins := 0, snapshotPins := 0 }

inductive Placement
  | unchanged
  | selected
  | adoptArena
  deriving DecidableEq

/-- A sparse adoption selects truth and keeps same-generation predecessor
    pins. Full relation adoption clones the arena, including its live pins. -/
def merge (prior overlay : Row) : Placement → Row
  | .unchanged => prior
  | .selected => { prior with truth := overlay.truth }
  | .adoptArena => overlay

theorem clearing_after_merge_preserves_truth (prior overlay : Row) (placement : Placement) :
    (clear (merge prior overlay placement)).truth =
      (if placement = .unchanged then prior.truth else overlay.truth) := by
  cases placement <;> rfl

theorem borrowing_retains_the_same_sealed_row (prior overlay : Row) (placement : Placement) :
    clear (merge prior (clear overlay) placement) = clear (merge prior overlay placement) := by
  cases placement <;> rfl

theorem sealed_row_is_pin_free (prior overlay : Row) (placement : Placement) :
    let sealed := clear (merge prior overlay placement)
    sealed.branchPins = 0 ∧ sealed.replayPins = 0 ∧ sealed.snapshotPins = 0 := by
  exact ⟨rfl, rfl, rfl⟩

/-- Removing post-merge pin clearing makes a dense adoption carry live pins. -/
example : merge ⟨1, 0, 0, 0⟩ ⟨2, 3, 4, 5⟩ .adoptArena ≠
    clear (merge ⟨1, 0, 0, 0⟩ ⟨2, 3, 4, 5⟩ .adoptArena) := by decide

def copyCost (delta : List (Nat × Row)) : Nat := delta.length
def borrowCost (_delta : List (Nat × Row)) : Nat := 1

theorem acquiring_delta_borrow_has_constant_steps (delta : List (Nat × Row)) :
    borrowCost delta = 1 := rfl

end BorrowedPartitionDelta
