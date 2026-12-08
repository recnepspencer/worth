-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/planning/inline_segment_plan.rs:151-193 sha256:8d2f5ea093028e71e46b85ca6f9e4b7ef46689f4bcdbb7c71d9c80560623d034
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:235-250 sha256:827ced81600d4f702d299d699c9d90c1c54155a9e49bad9ce2d1c635864cac89
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-114 sha256:224260793fedd9dc2b37db6f49dc0a03433ee403c7c45b897532453434ea04fa
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs:13-15 sha256:c59b669aea830e3600785122d5ee2069d739b77ece039697d764c85ddd3019a4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/member_writes.rs:179-226 sha256:e8bb1e20570154bcb67781f95fb87b918953b233cefbf17ce9aefe939110f49b
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/free_ranges.rs:147-165 sha256:2cccb5285b85deacdd9b616e1c35377df171fb8fc1633ef9f1708163d4c7b7a4
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-101 sha256:203f96012b3b998c68adc7fb7b2d4594f0e4f2a6f9918859b6375962748cf1b8
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:34-42 sha256:37e404ab42e52c9884ccbc9811ee7cb796b0168d4290dcc04ad19300669439d1
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:287-295 sha256:36922f0dd1928d9b7816c59b68bbf088e8e988d7d21089821ba763d3a5ea943e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/arena_evacuation.rs:113-154 sha256:fa7350d29f9b664a03d538a002875fdc18aad4076a88964908e0932636f4b347

import Lean

namespace ExtentCompaction

-- Canonical v3 member binding and v19 recovery projection inside one
-- 88-byte `WRSTWAL1` frame header (no footer). The reusable page can carry
-- one route per existing 40-byte inline slot.
def memberEnvelope (page reused : Nat) : Nat :=
  843 + reused * (24 + page / 40 * 94)

def recordBytes (page payload : Nat) (extent : Bool) : Nat :=
  if extent then
    let chunkPayload := page - 112
    288 + payload + (payload + (chunkPayload - 1)) / chunkPayload * 330
  else
    372 + payload + page

def inlineFrameBytes (page gap : Nat) : Nat :=
  if 16 ≤ gap ∧ gap ≤ page then page - gap + 8 else page

theorem inline_frame_fits_literal_budget (page gap : Nat) :
    inlineFrameBytes page gap ≤ page := by
  unfold inlineFrameBytes
  split <;> omega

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
    memberEnvelope 16384 0 = 843 ∧ memberEnvelope 16384 1 = 39313 ∧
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
