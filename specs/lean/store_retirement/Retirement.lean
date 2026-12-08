-- proof-mirror: workspaces/worth-store/crates/worth-store-buffer-pool/src/physical_residency/pool/operation_accounting.rs:83-96 sha256:090bcee4182d239c54639631173471ef2ea88336b2329065f2d4f39b3be30f41
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/closeout/recovery_allocation.rs:26-49 sha256:f9fb7fcda3cb8b3441a5445a1519226deec428a5ee48c17a092f97bff407a591
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/sealed_page_scan.rs:45-54 sha256:d692cf2060c80522cdf297d11bd7e4461b7c535d0ded26298430dadb18b1c153
import Lean

namespace StoreRetirement

inductive LimitAuthority where
  | recoveryProfile
  | scopedReservation
  deriving DecidableEq

-- The usable native ceiling already excludes reserved progress headroom.
-- Ownership is decided against the declared ceiling before taking the minimum.
def scopeCeiling (recovery : Bool) (declared usable : Nat) (profile : Option Nat) :
    Nat × LimitAuthority :=
  match recovery, profile with
  | true, none => (usable, .recoveryProfile)
  | true, some bound =>
      if bound ≤ declared then (min bound usable, .recoveryProfile)
      else (usable, .scopedReservation)
  | false, _ => (usable, .scopedReservation)

theorem carried_profile_at_declared_scope_owns_usable_ceiling (declared usable : Nat)
    (fits : usable ≤ declared) :
    scopeCeiling true declared usable (some declared) = (usable, .recoveryProfile) := by
  simp [scopeCeiling] <;> omega

theorem carried_profile_below_headroom_withheld_scope_owns_its_bound
    (declared usable bound : Nat) (fits : usable ≤ declared) (tighter : bound ≤ usable) :
    scopeCeiling true declared usable (some bound) = (bound, .recoveryProfile) := by
  simp [scopeCeiling, Nat.le_trans tighter fits] <;> omega

theorem strictly_narrower_native_recovery_scope_owns_usable_ceiling (declared usable bound : Nat)
    (narrower : declared < bound) :
    scopeCeiling true declared usable (some bound) = (usable, .scopedReservation) := by
  simp [scopeCeiling, Nat.not_le.mpr narrower]

theorem equal_usable_bytes_across_scopes_keep_distinct_authorities (declared usable : Nat)
    (fits : usable ≤ declared) :
    scopeCeiling true declared usable (some usable) = (usable, .recoveryProfile) ∧
    scopeCeiling false declared usable (some usable) = (usable, .scopedReservation) := by
  simp [scopeCeiling, fits]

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
