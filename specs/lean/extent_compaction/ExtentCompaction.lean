-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/inline_segment_plan.rs:141-184 sha256:07d9fa08cbade9db3009acfc45a4eb708e30e1166d9179dec20f6582305604e5
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:234-249 sha256:827ced81600d4f702d299d699c9d90c1c54155a9e49bad9ce2d1c635864cac89
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:62-88 sha256:6b292c7ec7360c6d0686478154d893e458187e9b1e3afa71cea212aad81d603e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:157-176 sha256:efd70b3bb581fef72e2c4f57b9e6de23272df4ea6649b4662bcfa19e0da75e66
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:142-160 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-102 sha256:74820a8fa17459ae51a04fa63939cb3e516f9f29c4ae1d9464201a2df6aa3eef
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:36-42 sha256:6c7e0890c9b90274dbd0361267a21208e81bdd31c51a8ba4bc4d38d038179ea0
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:286-294 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_evacuation.rs:114-154 sha256:764083e56e7daa755471f9b771d95f99d9b01aa665470521ac98a4d822241490

import Lean

namespace ExtentCompaction

-- Canonical v3 member binding and v18 recovery projection. The reusable
-- page can carry one route per existing 40-byte inline slot.
def memberEnvelope (page reused : Nat) : Nat :=
  903 + reused * (24 + page / 40 * 94)

def recordBytes (page payload : Nat) (extent : Bool) : Nat :=
  if extent then
    let chunkPayload := page - 112
    288 + payload + (payload + (chunkPayload - 1)) / chunkPayload * 330
  else
    372 + payload + page

def fits (segment page reused used added : Nat) : Bool :=
  decide (memberEnvelope page reused + used + added ≤ segment)

-- Count, payload and range limits also force the batch boundary.
def pushBytes (segment page reused used added : Nat) (otherLimitFull : Bool) : Nat :=
  if otherLimitFull then added
  else if fits segment page reused used added then used + added else added

theorem next_batch_fits (segment page reused used added : Nat) (otherLimitFull : Bool)
    (singleton : fits segment page reused 0 added = true) :
    fits segment page reused 0 (pushBytes segment page reused used added otherLimitFull) = true := by
  unfold pushBytes
  split
  · exact singleton
  · split
    · rename_i h
      simpa [fits, Nat.add_assoc] using h
    · exact singleton

def releaseEntries (maximum : Nat) : Nat := maximum - maximum / 2
def startsEvacuation (maximum free holes : Nat) : Bool :=
  decide ((releaseEntries maximum + 1) / 2 ≤ free ∧ 1 < holes)

def admitsIsolatedRelease (maximum free reserved : Nat) : Bool :=
  decide (free + 1 + reserved + maximum / 2 ≤ maximum)

theorem evacuation_precedes_deferral (maximum reserved holes : Nat)
    (room : (releaseEntries maximum + 1) / 2 + 1 + reserved ≤ releaseEntries maximum)
    (fragmented : 1 < holes) :
    let start := (releaseEntries maximum + 1) / 2
    startsEvacuation maximum start holes = true ∧
      admitsIsolatedRelease maximum start reserved = true := by
  simp only [startsEvacuation, admitsIsolatedRelease, decide_eq_true_eq]
  constructor
  · exact ⟨Nat.le_refl _, fragmented⟩
  · unfold releaseEntries at *
    omega

theorem wire_vectors :
    memberEnvelope 16384 0 = 903 ∧ memberEnvelope 16384 1 = 39373 ∧
    recordBytes 16384 97 false = 16853 ∧ recordBytes 16384 16272 true = 16890 ∧
    recordBytes 16384 16273 true = 17221 := by decide

theorem fragmentation_vectors :
    startsEvacuation 16 3 3 = false ∧ startsEvacuation 16 4 1 = false ∧
    startsEvacuation 16 4 4 = true ∧ admitsIsolatedRelease 16 4 0 = true ∧
    admitsIsolatedRelease 16 8 0 = false := by decide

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
