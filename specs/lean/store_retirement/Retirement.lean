-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/closeout/recovery_allocation.rs:26-49 sha256:f9fb7fcda3cb8b3441a5445a1519226deec428a5ee48c17a092f97bff407a591
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/sealed_page_scan.rs:48-57 sha256:d692cf2060c80522cdf297d11bd7e4461b7c535d0ded26298430dadb18b1c153
import Lean

namespace StoreRetirement

inductive LimitAuthority where
  | recoveryProfile
  | scopedReservation
  deriving DecidableEq

inductive DenialClass where
  | recoveryBudget
  | operationAllocation
  deriving DecidableEq

structure Pressure where
  authority : LimitAuthority
  current : Nat
  requested : Nat
  limit : Nat

def classify (pressure : Pressure) : DenialClass :=
  if pressure.authority = .recoveryProfile then .recoveryBudget else .operationAllocation

theorem equal_ceiling_values_preserve_distinct_denials (current requested limit : Nat) :
    classify ⟨.recoveryProfile, current, requested, limit⟩ = .recoveryBudget ∧
    classify ⟨.scopedReservation, current, requested, limit⟩ = .operationAllocation := by
  simp [classify]

theorem authority_alone_determines_classification (a b : Pressure)
    (same : a.authority = b.authority) : classify a = classify b := by
  simp only [classify, same]

def sparse (liveBytes fileBytes : Nat) : Prop :=
  liveBytes ≤ fileBytes / 2

theorem sparse_iff_at_most_half (liveBytes fileBytes : Nat) :
    sparse liveBytes fileBytes ↔ 2 * liveBytes ≤ fileBytes := by
  unfold sparse
  omega

theorem repack_admits_the_entire_sparse_size_band (liveBytes fileBytes : Nat)
    (_lower : 16 * 1024 ≤ fileBytes) (_upper : fileBytes ≤ 512 * 1024)
    (density : 2 * liveBytes ≤ fileBytes) : sparse liveBytes fileBytes :=
  (sparse_iff_at_most_half liveBytes fileBytes).mpr density

end StoreRetirement
