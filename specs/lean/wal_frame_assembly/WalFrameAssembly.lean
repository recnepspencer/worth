/-
A WAL member frame is sealed in the writer's buffer and shared, instead of
being copied into a frame buffer and copied again for the append effect.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/
    assembly.rs   `WalFrameV1Assembly::begin` -> `beginFrame`,
                  `WalFrameV1Assembly::seal` -> `sealFrame`,
                  `SealedWalFrameV1::share` -> `shareCost`
    assembly_tests.rs
                  the copy-then-seal reference encoder -> `reference`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/
    group_reservation/member_planning/payload_prefix.rs
                  `MemberPayloadPrefix::reserve`/`seal` at a relative start
                  -> `backpatch`
    port.rs       `prepare_command` hands the effect the shared frame
                  instead of `encoded_frame().to_vec()` -> `sharedCost`
  workspaces/worth-store/crates/worth-store-physical-format/src/wal/artifact_store/mod.rs
                  `WalFrameAppendPlan::relative_path` rendered from the
                  header instead of stored -> `lazyPath`

Grammar (`WRSTWAL1`): the header slot holds the unsealed header fields, then
a seal over those fields and the payload; the payload follows. There is no
footer.

Bytes: sealing over the header slot writes exactly the reference frame for
the payload after the slot (`seal_eq_reference`), whatever the writer left in
the slot (`seal_ignores_slot`), and a prefix backpatched at the payload's
relative start equals the prefix the offset-zero writer produced
(`backpatch_at_start`). Every digest is a function of those bytes, so all of
them are unchanged (`digests_unchanged`). An empty payload, including a buffer
cut into the slot, is refused (`seal_refuses_empty`). The frame is the slot
plus the payload (`sealed_length`), and the frame identity is a digest of the
sealed header alone (`frame_identity_is_sealed_header`).

Hashing: the seal covers the unsealed header and the payload once
(`seal_covers_payload_once`); the only SHA-256 inputs are the declared
identity and the fixed-size sealed header, so SHA work is independent of the
payload (`sha_bytes_independent_of_payload`), where the footer encoder hashed
every payload byte twice (`footer_hashed_payload_twice`).

Cost: the copying path made two frame allocations and copied the frame twice
per member; the shared path makes one and copies once (`shared_saves_one`).
Both counts are independent of how many readers hold the frame
(`handles_free`), and the saving is exactly one frame at any payload size
(`saving_scales_with_frame`). The lazy path names the same artifact
(`lazy_path_eq`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:60-103 sha256:d1654fd662513936947b851620580c83058904b6397aa119f8246146233bafd5
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:127-131 sha256:e99952ec15353a97f7a3620f92f5058b44f619ede61899fea6aa27b617e3c39a
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly_tests.rs:10-38 sha256:ed52a415ed98c7307cc8744218606700e13ee26c4dcea9cffbdbc31bcc81fc8e
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/group_reservation/member_planning/payload_prefix.rs:14-42 sha256:e28ea43bc4ed893a2fe60a1bffeba5169a9ffb926e411431284dd5cb7bc84c98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/port.rs:205-210 sha256:36ee0e84c1555751418ff6ac9606b41147197435d491555898a4e2a98297ccd3
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal/artifact_store/mod.rs:187-203 sha256:9a372cfbecdd1a27b7e427662aa7f27f53e2189dadabd3e0518ef8827192efca
import Std

namespace WalFrameAssembly

variable {B : Type}

/-- The frame grammar's fixed parts, abstracted over the digest and the seal. -/
structure Grammar (B : Type) where
  slot : Nat
  sealWidth : Nat
  /-- SHA-256 of the declared identity and of the sealed header. -/
  digest : List B → List B
  /-- CRC32C over the covered bytes. -/
  checksum : List B → List B
  /-- The header fields before the seal: coordinates, length, identity digest. -/
  unsealed : List B → Nat → List B
  unsealed_length : ∀ identity n, (unsealed identity n).length + sealWidth = slot
  checksum_length : ∀ bytes, (checksum bytes).length = sealWidth

/-! ## The frame bytes -/

/-- The unsealed header fields for an identity and payload. -/
def fields (g : Grammar B) (identity payload : List B) : List B :=
  g.unsealed (g.digest identity) payload.length

/-- The sealed header: the fields, then the seal over the fields and payload. -/
def sealedHeader (g : Grammar B) (identity payload : List B) : List B :=
  fields g identity payload ++ g.checksum (fields g identity payload ++ payload)

/-- The reference encoder: stamp the header, copy the payload after it, and
seal the header fields and payload in one pass. -/
def reference (g : Grammar B) (identity payload : List B) : List B :=
  sealedHeader g identity payload ++ payload

/-- `beginFrame` reserves the header slot in the empty writer buffer. -/
def beginFrame [Inhabited B] (g : Grammar B) : List B := List.replicate g.slot default

/-- `sealFrame` seals the header fields with the bytes after the slot where
they lie and writes the sealed header over the slot. -/
def sealFrame (g : Grammar B) (identity buffer : List B) : Option (List B) :=
  let payload := buffer.drop g.slot
  if payload = [] then none
  else some (sealedHeader g identity payload ++ payload)

theorem seal_eq_reference [Inhabited B] (g : Grammar B) (identity payload : List B)
    (nonempty : payload ≠ []) :
    sealFrame g identity (beginFrame g ++ payload) = some (reference g identity payload) := by
  have drop : (beginFrame g ++ payload).drop g.slot = payload := by
    simp [beginFrame]
  simp [sealFrame, reference, drop, nonempty]

theorem seal_ignores_slot (g : Grammar B) (identity slot payload : List B)
    (sized : slot.length = g.slot) (nonempty : payload ≠ []) :
    sealFrame g identity (slot ++ payload) = some (reference g identity payload) := by
  have drop : (slot ++ payload).drop g.slot = payload := by
    rw [← sized, List.drop_left]
  simp [sealFrame, reference, drop, nonempty]

theorem seal_refuses_empty (g : Grammar B) (identity buffer : List B)
    (short : buffer.length ≤ g.slot) : sealFrame g identity buffer = none := by
  simp [sealFrame, List.drop_eq_nil_of_le short]

theorem sealed_header_length (g : Grammar B) (identity payload : List B) :
    (sealedHeader g identity payload).length = g.slot := by
  have h := g.unsealed_length (g.digest identity) payload.length
  simp [sealedHeader, fields, g.checksum_length]
  omega

theorem sealed_length [Inhabited B] (g : Grammar B) (identity payload : List B)
    (nonempty : payload ≠ []) :
    (sealFrame g identity (beginFrame g ++ payload)).map List.length
      = some (g.slot + payload.length) := by
  rw [seal_eq_reference g identity payload nonempty]
  simp [reference, sealed_header_length]

/-- Any digest over the sealed bytes equals the digest over the reference. -/
theorem digests_unchanged [Inhabited B] (g : Grammar B) (digest : List B → List B)
    (identity payload : List B) (nonempty : payload ≠ []) :
    (sealFrame g identity (beginFrame g ++ payload)).map digest
      = some (digest (reference g identity payload)) := by
  rw [seal_eq_reference g identity payload nonempty]
  rfl

/-- The frame identity: the digest of the sealed header, the first `slot`
bytes of the frame. -/
def frameIdentity (g : Grammar B) (frame : List B) : List B :=
  g.digest (frame.take g.slot)

theorem frame_identity_is_sealed_header (g : Grammar B) (identity payload : List B) :
    frameIdentity g (reference g identity payload)
      = g.digest (sealedHeader g identity payload) := by
  unfold frameIdentity reference
  rw [← sealed_header_length g identity payload, List.take_left]

/-! ## The member payload prefix at a relative start -/

/-- Overwrite `fields.length` bytes at `start`. -/
def backpatch (start : Nat) (fields buffer : List B) : List B :=
  buffer.take start ++ fields ++ buffer.drop (start + fields.length)

/-- The prefix reserved after the header slot and backpatched there is the
prefix the offset-zero writer produced, behind the same slot. -/
theorem backpatch_at_start [Inhabited B] (before fields body : List B) :
    backpatch before.length fields
        (before ++ List.replicate fields.length default ++ body)
      = before ++ (fields ++ body) := by
  simp [backpatch, List.drop_append, List.append_assoc]

theorem backpatch_from_zero [Inhabited B] (fields body : List B) :
    backpatch 0 fields (List.replicate fields.length default ++ body) = fields ++ body := by
  simpa using backpatch_at_start ([] : List B) fields body

/-! ## Hashing per member -/

/-- The bytes the seal covers: the header fields, then the payload. -/
def sealInput (g : Grammar B) (identity payload : List B) : List B :=
  fields g identity payload ++ payload

theorem seal_covers_payload_once (g : Grammar B) (identity payload : List B) :
    (sealInput g identity payload).length + g.sealWidth = g.slot + payload.length := by
  have h := g.unsealed_length (g.digest identity) payload.length
  simp [sealInput, fields]
  omega

/-- SHA-256 input bytes per member: the declared identity, then the sealed
header for the frame identity. -/
def shaBytes (g : Grammar B) (identity : Nat) (_payload : Nat) : Nat := identity + g.slot

/-- The footer encoder hashed the identity, the payload into the header,
and the header and payload again into the footer. -/
def footerShaBytes (identity header payload : Nat) : Nat :=
  identity + payload + (header + payload)

theorem sha_bytes_independent_of_payload (g : Grammar B) (identity first second : Nat) :
    shaBytes g identity first = shaBytes g identity second := rfl

theorem footer_hashed_payload_twice (identity header payload : Nat) :
    footerShaBytes identity header payload
      = footerShaBytes identity header 0 + 2 * payload := by
  simp [footerShaBytes]
  omega

/-! ## Copies and allocations per member -/

structure Cost where
  allocations : Nat
  copied : Nat
deriving DecidableEq

/-- Frame copy into its own buffer, then `to_vec` for the effect. Handing a
reader the plan costs nothing either way. -/
def copyingCost (frame _handles : Nat) : Cost := ⟨2, 2 * frame⟩

/-- `share` copies the sealed frame once; every handle is a reference. -/
def shareCost (frame : Nat) : Cost := ⟨1, frame⟩

def sharedCost (frame _handles : Nat) : Cost := shareCost frame

theorem shared_saves_one (frame handles : Nat) :
    (sharedCost frame handles).allocations + 1 = (copyingCost frame handles).allocations
    ∧ (sharedCost frame handles).copied + frame = (copyingCost frame handles).copied := by
  simp [sharedCost, shareCost, copyingCost]
  omega

theorem handles_free (frame first second : Nat) :
    sharedCost frame first = sharedCost frame second := rfl

theorem saving_scales_with_frame (frame : Nat) :
    (copyingCost (10 * frame) 1).copied - (sharedCost (10 * frame) 1).copied
      = 10 * ((copyingCost frame 1).copied - (sharedCost frame 1).copied) := by
  simp [copyingCost, sharedCost, shareCost]
  omega

theorem allocations_constant (frame : Nat) :
    (sharedCost frame 1).allocations = (sharedCost (10 * frame) 1).allocations := rfl

/-! ## The artifact path -/

/-- The path is a function of the segment coordinates; the plan formerly
stored it from the request, now renders it from the decoded header. -/
def lazyPath (render : Nat × Nat → String) (decode : List B → Nat × Nat)
    (frame : List B) : String :=
  render (decode frame)

theorem lazy_path_eq (render : Nat × Nat → String) (decode : List B → Nat × Nat)
    (frame : List B) (coordinates : Nat × Nat) (written : decode frame = coordinates) :
    lazyPath render decode frame = render coordinates := by
  simp [lazyPath, written]

end WalFrameAssembly
