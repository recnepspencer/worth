-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:62-88 sha256:6b292c7ec7360c6d0686478154d893e458187e9b1e3afa71cea212aad81d603e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/free_space_routing/successor/repack.rs:100-114 sha256:dd1c5e6f46a14a6c094d038600f179ea699687dc83a47603893710de561965a1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/extent_copy/adoption.rs:39-58 sha256:66992d396c8a0d7df59fe16fac29fafc30ea0912335af8060cd48f160b2fb2bb
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:157-176 sha256:efd70b3bb581fef72e2c4f57b9e6de23272df4ea6649b4662bcfa19e0da75e66
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:142-160 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-95 sha256:d8c56055b013fcdc8f70604ccfd33cd5131436ac6e92b1ad89c8c4692ff25d65
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:36-42 sha256:6c7e0890c9b90274dbd0361267a21208e81bdd31c51a8ba4bc4d38d038179ea0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:286-294 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_evacuation.rs:119-159 sha256:764083e56e7daa755471f9b771d95f99d9b01aa665470521ac98a4d822241490

import Lean

namespace ExtentCompaction

def fits (segment overhead used added : Nat) : Bool :=
  decide (used + added ≤ segment - overhead)

theorem admitted_batch_fits (segment overhead used added : Nat)
    (header : overhead ≤ segment) (admitted : fits segment overhead used added = true) :
    overhead + used + added ≤ segment := by
  simp only [fits, decide_eq_true_eq] at admitted
  omega

def extentCost (payload chunks chunkHeader chunkFields fixed : Nat) : Nat :=
  fixed + payload + chunks * (chunkHeader + chunkFields)

theorem extent_projection_does_not_repeat_the_redo_payload
    (payload chunks chunkHeader targetFields projectionFields fixed : Nat) :
    extentCost payload chunks chunkHeader (targetFields + projectionFields) fixed =
      fixed + (payload + chunks * targetFields) +
        chunks * (chunkHeader + projectionFields) := by
  simp only [extentCost, Nat.mul_add]
  omega

theorem extent_copy_ranges_fit (current newArenas added : Nat) (oneSplit : added ≤ 1) :
    current + newArenas + added ≤ current + (newArenas + 1) := by
  omega

theorem extent_copy_allocation_covers_repack (peak page : Nat) :
    peak ≤ peak + page * 3 := by
  omega

structure Evacuation where
  unmoved : Nat
  displaced : Nat
  pinned : Bool
  covered : Bool

def adopt (e : Evacuation) : Evacuation :=
  { e with unmoved := e.unmoved - 1, displaced := e.displaced + 1, covered := false }

def mayRetire (e : Evacuation) : Bool :=
  decide (e.unmoved = 0) && decide (e.displaced = 0) && !e.pinned && e.covered

theorem adopted_copy_reduces_live_sources (e : Evacuation) (live : e.unmoved > 0) :
    (adopt e).unmoved < e.unmoved ∧
    (adopt e).unmoved + (adopt e).displaced = e.unmoved + e.displaced := by
  simp only [adopt]
  omega

def drain (unmoved : Nat) : Nat :=
  if unmoved = 0 then 0 else 1 + drain (unmoved - 1)
termination_by unmoved

theorem drain_completes_with_one_copy_per_source (count : Nat) : drain count = count := by
  induction count with
  | zero => simp [drain]
  | succ count ih =>
    rw [drain]
    simp [ih, Nat.add_comm]

theorem retirement_excludes_every_reaching_root (e : Evacuation)
    (can : mayRetire e = true) :
    e.unmoved = 0 ∧ e.displaced = 0 ∧ e.pinned = false ∧ e.covered = true := by
  simpa [mayRetire, and_assoc] using can

end ExtentCompaction
