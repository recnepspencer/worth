-- proof-mirror: crates/worth-foundational/src/allocation_layout.rs:9-42 sha256:f70d1bdf3ed10d5bc89ace45faf09f8f528f40ad52c9b0c1e8f63d4d9427de80
import Lean

namespace RetainedAllocationLayout

def roundUp (size align : Nat) : Nat := (size + align - 1) / align * align

theorem roundUp_monotone (a b align : Nat) (h : a ≤ b) :
    roundUp a align ≤ roundUp b align := by
  unfold roundUp
  exact Nat.mul_le_mul_right _ (Nat.div_le_div_right (by omega))

theorem roundUp_covers (size align : Nat) (positive : 0 < align) :
    size ≤ roundUp size align := by
  have split := Nat.mod_add_div (size + align - 1) align
  have rem := Nat.mod_lt (size + align - 1) positive
  unfold roundUp
  rw [Nat.mul_comm]
  omega

theorem roundUp_le_aligned (size align slots : Nat) (positive : 0 < align)
    (fits : size ≤ slots * align) : roundUp size align ≤ slots * align := by
  unfold roundUp
  apply Nat.mul_le_mul_right
  apply Nat.le_of_lt_succ
  apply (Nat.div_lt_iff_lt_mul positive).mpr
  rw [Nat.succ_mul]
  omega

def arcExtent (header wordAlign itemSize itemAlign count : Nat) : Nat :=
  roundUp (roundUp header itemAlign + itemSize * count) (max wordAlign itemAlign)

def checked (limit bytes : Nat) : Option Nat := if bytes ≤ limit then some bytes else none

theorem arcExtent_covers_backing (header wordAlign itemSize itemAlign count : Nat)
    (positive : 0 < itemAlign) :
    header + itemSize * count ≤ arcExtent header wordAlign itemSize itemAlign count := by
  unfold arcExtent
  exact Nat.le_trans (Nat.add_le_add_right (roundUp_covers header itemAlign positive) _)
    (roundUp_covers _ _ (Nat.le_trans positive (Nat.le_max_right _ _)))

theorem arcExtent_monotone (header wordAlign itemSize itemAlign a b : Nat) (h : a ≤ b) :
    arcExtent header wordAlign itemSize itemAlign a ≤
      arcExtent header wordAlign itemSize itemAlign b := by
  unfold arcExtent
  exact roundUp_monotone _ _ _ (Nat.add_le_add_left (Nat.mul_le_mul_left _ h) _)

-- Any representable correctly aligned allocation has room for the exact quote
-- if it covers the aligned payload offset and the entire payload.
theorem arcExtent_le_backing (header wordAlign itemSize itemAlign count slots : Nat)
    (positive : 0 < itemAlign)
    (fits : roundUp header itemAlign + itemSize * count ≤ slots * max wordAlign itemAlign) :
    arcExtent header wordAlign itemSize itemAlign count ≤ slots * max wordAlign itemAlign := by
  exact roundUp_le_aligned _ _ _ (Nat.le_trans positive (Nat.le_max_right _ _)) fits

theorem checked_accepts_exact_extent (limit bytes : Nat) (fits : bytes ≤ limit) :
    checked limit bytes = some bytes := by
  simp [checked, fits]

theorem checked_rejects_overflow (limit bytes : Nat) (overflow : limit < bytes) :
    checked limit bytes = none := by
  simp [checked, Nat.not_le.mpr overflow]

theorem arc_checked_no_wrap (limit header wordAlign itemSize itemAlign count bytes : Nat)
    (positive : 0 < itemAlign)
    (accepted : checked limit (arcExtent header wordAlign itemSize itemAlign count) = some bytes) :
    itemSize * count ≤ limit ∧ roundUp header itemAlign + itemSize * count ≤ limit ∧ bytes ≤ limit := by
  unfold checked at accepted
  split at accepted
  next fits =>
    injection accepted with equal
    have payload := roundUp_covers (roundUp header itemAlign + itemSize * count)
      (max wordAlign itemAlign) (Nat.le_trans positive (Nat.le_max_right _ _))
    exact ⟨Nat.le_trans (Nat.le_add_left _ _) (Nat.le_trans payload fits), Nat.le_trans payload fits, equal ▸ fits⟩
  next => contradiction

-- Saturating an aggregate at the machine maximum preserves its upper bound
-- whenever the aggregate is representable. An unrepresentable sum does not wrap.
theorem saturating_quote_covers (limit backing a b : Nat)
    (fits : backing ≤ limit) (covers : backing ≤ a + b) :
    backing ≤ min limit (a + b) := by
  exact Nat.le_min.mpr ⟨fits, covers⟩

theorem checked_arc_quote_uses_machine_width (bits header wordAlign itemSize itemAlign count bytes : Nat)
    (accepted : checked (2 ^ (bits - 1) - 1)
      (arcExtent header wordAlign itemSize itemAlign count) = some bytes) :
    bytes < 2 ^ bits := by
  unfold checked at accepted
  split at accepted
  next fits =>
    injection accepted with equal
    have bound := Nat.pow_le_pow_right (n := 2) (by decide) (Nat.sub_le bits 1)
    have positive := Nat.two_pow_pos (bits - 1)
    omega
  next => contradiction

theorem vec_extent_monotone (itemSize a b : Nat) (h : a ≤ b) :
    itemSize * a ≤ itemSize * b := Nat.mul_le_mul_left itemSize h

theorem vec_checked_exact (limit itemSize count : Nat) :
    (checked limit (itemSize * count) = some (itemSize * count)) ↔ itemSize * count ≤ limit := by
  simp [checked]

theorem checked_sum_no_wrap (maxValue a b bytes : Nat)
    (accepted : checked maxValue (a + b) = some bytes) :
    bytes = a + b ∧ a ≤ maxValue ∧ b ≤ maxValue ∧ bytes ≤ maxValue := by
  unfold checked at accepted
  split at accepted
  next fits =>
    injection accepted with equal
    exact ⟨equal.symm, Nat.le_trans (Nat.le_add_right _ _) fits, Nat.le_trans (Nat.le_add_left _ _) fits, equal ▸ fits⟩
  next => contradiction

-- Produce executable conformance cases for both pointer widths.
def cases : List (Nat × Nat × Nat) := [(1, 1, 0), (1, 1, 1), (1, 1, 7),
  (1, 1, 8), (1, 1, 15), (1, 1, 16), (1, 1, 24), (1, 1, 32), (1, 1, 8193),
  (8, 8, 17), (64, 64, 17), (0, 64, 17)]

def render : Option Nat → String
  | none => "overflow"
  | some bytes => toString bytes

end RetainedAllocationLayout

def main (args : List String) : IO Unit := do
  let word := args.head!.toNat!
  let limit := 2 ^ (8 * word - 1) - 1
  let fixed := RetainedAllocationLayout.cases
  let edges := [(1, 1, limit - 2 * word - 8), (1, 1, limit - 2 * word),
                (1, 1, limit), (1, 1, limit + 1), (8, 8, limit / 8 + 1),
                (0, 64, limit * 2 + 1)]
  for (itemSize, itemAlign, count) in fixed ++ edges do
    let payload := itemSize * count
    let vector := RetainedAllocationLayout.checked limit payload
    let arc := RetainedAllocationLayout.checked limit
      (RetainedAllocationLayout.arcExtent (word * 2) word itemSize itemAlign count)
    IO.println s!"{itemSize} {itemAlign} {count} {RetainedAllocationLayout.render vector} {RetainedAllocationLayout.render arc}"
