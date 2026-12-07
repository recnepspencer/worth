/-
A WAL member frame is sealed in the writer's buffer and shared, instead of
being copied into a frame buffer and copied again for the append effect.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/
    assembly.rs   `WalFrameV1Assembly::begin` -> `beginFrame`,
                  `WalFrameV1Assembly::seal` -> `sealFrame`,
                  `SealedWalFrameV1::share` -> `shareCost`
    encode.rs     the copy-then-hash encoder it replaced -> `reference`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/
    group_reservation/member_planning/payload_prefix.rs
                  `MemberPayloadPrefix::reserve`/`seal` at a relative start
                  -> `backpatch`
    port.rs       `prepare_command` hands the effect the shared frame
                  instead of `encoded_frame().to_vec()` -> `sharedCost`
  workspaces/worth-store/crates/worth-store-physical-format/src/wal/artifact_store/mod.rs
                  `WalFrameAppendPlan::relative_path` rendered from the
                  header instead of stored -> `lazyPath`

Bytes: sealing over the header slot writes exactly the reference frame for
the payload after the slot (`seal_eq_reference`), whatever the writer left in
the slot (`seal_ignores_slot`), and a prefix backpatched at the payload's
relative start equals the prefix the offset-zero writer produced
(`backpatch_at_start`). Every digest is a function of those bytes, so all of
them are unchanged (`digests_unchanged`). An empty payload, including a buffer
cut into the slot, is refused (`seal_refuses_empty`).

Cost: the copying path made two frame allocations and copied the frame twice
per member; the shared path makes one and copies once (`shared_saves_one`).
Both counts are independent of how many readers hold the frame
(`handles_free`), and the saving is exactly one frame at any payload size
(`saving_scales_with_frame`). The lazy path names the same artifact
(`lazy_path_eq`).
-/
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:60-109 sha256:bdcd88a21d83f4f8f1edfc866e5685b2c3ce073a06b93afb7edd71ae6e5bf220
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly.rs:132-136 sha256:e99952ec15353a97f7a3620f92f5058b44f619ede61899fea6aa27b617e3c39a
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal_frame/assembly_tests.rs:14-30 sha256:d5ed55f1709a354fe8966d8c31649a59bbd4d94d8ff349ab5ab470b2d53076ac
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/group_reservation/member_planning/payload_prefix.rs:14-42 sha256:e28ea43bc4ed893a2fe60a1bffeba5169a9ffb926e411431284dd5cb7bc84c98
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/wal/port.rs:204-209 sha256:36ee0e84c1555751418ff6ac9606b41147197435d491555898a4e2a98297ccd3
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/wal/artifact_store/mod.rs:176-192 sha256:9a372cfbecdd1a27b7e427662aa7f27f53e2189dadabd3e0518ef8827192efca
import Std

namespace WalFrameAssembly

variable {B : Type}

/-- The frame grammar's fixed parts, abstracted over the hash. -/
structure Grammar (B : Type) where
  slot : Nat
  hash : List B → List B
  header : List B → List B → Nat → List B
  header_length : ∀ identity payload n, (header identity payload n).length = slot

/-! ## The frame bytes -/

/-- The encoder before assembly: header, then a copy of the payload, then the
digest of both. -/
def reference (g : Grammar B) (identity payload : List B) : List B :=
  let body := g.header (g.hash identity) (g.hash payload) payload.length ++ payload
  body ++ g.hash body

/-- `beginFrame` reserves the header slot in the empty writer buffer. -/
def beginFrame [Inhabited B] (g : Grammar B) : List B := List.replicate g.slot default

/-- `sealFrame` hashes the bytes after the slot where they lie, writes the header
over the slot, and appends the footer. -/
def sealFrame (g : Grammar B) (identity buffer : List B) : Option (List B) :=
  let payload := buffer.drop g.slot
  if payload = [] then none
  else
    let body := g.header (g.hash identity) (g.hash payload) payload.length ++ payload
    some (body ++ g.hash body)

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

theorem sealed_length [Inhabited B] (g : Grammar B) (identity payload : List B)
    (nonempty : payload ≠ []) :
    (sealFrame g identity (beginFrame g ++ payload)).map List.length
      = some (g.slot + payload.length
          + (g.hash (g.header (g.hash identity) (g.hash payload) payload.length
              ++ payload)).length) := by
  rw [seal_eq_reference g identity payload nonempty]
  simp [reference, g.header_length, Nat.add_assoc]

/-- Any digest over the sealed bytes equals the digest over the reference. -/
theorem digests_unchanged [Inhabited B] (g : Grammar B) (digest : List B → List B)
    (identity payload : List B) (nonempty : payload ≠ []) :
    (sealFrame g identity (beginFrame g ++ payload)).map digest
      = some (digest (reference g identity payload)) := by
  rw [seal_eq_reference g identity payload nonempty]
  rfl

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
