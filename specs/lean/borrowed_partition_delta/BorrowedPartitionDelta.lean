import Lean

-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/published_delta.rs:13-28 sha256:7b61918b95c83c616e8c0ea208d4e5bea480a8380907aba387823b87d00b1f5b
-- proof-mirror: crates/worth-relational-storage/src/storage/overlay/published_delta.rs:66-76 sha256:207957c067a7a85370d60d795013319dfdaaf71098b92a8bd423a6eaa304b491
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_publication.rs:94-95 sha256:a316c4db94442df7f7a90a03b0b3d94e1dc73e3755137355132c45f93d60e756

namespace BorrowedPartitionDelta

structure Row where
  truth : Nat
  pins : Nat
  deriving DecidableEq

def clear (x : Row) : Row := { x with pins := 0 }

def applyOverlay (prior overlay : Row) (touched : Bool) : Row :=
  if touched then { prior with truth := overlay.truth } else prior

theorem source_pins_are_irrelevant (prior overlay : Row) (touched : Bool) :
    applyOverlay prior (clear overlay) touched = applyOverlay prior overlay touched := by
  cases touched <;> rfl

theorem seal_preserves_truth_and_removes_pins (prior overlay : Row) (touched : Bool) :
    clear (applyOverlay prior overlay touched) =
      .mk (if touched then overlay.truth else prior.truth) 0 := by
  cases touched <;> rfl

def copyCost (delta : List (Nat × Row)) : Nat := delta.length
def borrowCost (_delta : List (Nat × Row)) : Nat := 1

theorem acquiring_delta_borrow_has_constant_steps (delta : List (Nat × Row)) :
    borrowCost delta = 1 := rfl

end BorrowedPartitionDelta
