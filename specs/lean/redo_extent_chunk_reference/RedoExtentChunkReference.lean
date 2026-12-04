/-
An extent chunk frame inside a canonical redo member refers to its record.

Mirrors
  workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/
    frame_payload.rs     `RedoMemberRecords::chunk_slice` -> `chunkSlice`
                         `write_frame`, `record_slice_header` -> `encode`
                         `read_frame`, `restored_payload`     -> `decode`
    frame_coordinate.rs  `FrameBytes` subject kinds 2 and 3      -> `Wire`

A frame is its bytes. An extent chunk frame is a fixed chunk header of `h`
bytes followed by its payload, a slice of its own record starting at the
chunk's logical offset. Inside a member the record is `some r` (looked up by
the chunk's record identity in the projection roster); outside a member, or
when the roster does not name it, it is `none`. `logical` is the chunk's
declared record length.

The encoder writes `slice header` exactly when the frame's payload equals the
record slice `chunkSlice` returns; otherwise it writes the frame literally.
The decoder knows the frame's declared length from its coordinate.

  * `roundtrip`: decoding restores exactly the frame that was encoded, for
    every frame, record and chunk coordinate;
  * `slice_restores_record_bytes`: a decoded reference is its header followed
    by exactly the record slice: the decoder never fabricates payload bytes;
  * `slice_needs_record`: without the member's record a reference decodes to
    nothing (the Rust decoder refuses `InvalidFrame`), and the encoder never
    refers;
  * `slice_saves_payload`: a referenced frame writes `h` bytes where the
    literal frame wrote its whole length: the saving is exactly the payload.

The member decoder additionally checks each restored frame against its
record target's SHA-256 resulting digest; that check is unchanged and not
modelled here. The Rust tests `extent_record_bytes_ride_the_member_once_and_
restore_exactly`, `a_frame_that_differs_from_its_record_is_written_literally`,
`a_reference_restoring_other_bytes_refuses_the_member`,
`a_member_restores_the_frame_its_record_slice_stands_for` and
`a_referenced_frame_outside_a_member_holding_its_record_is_refused` exercise
the same properties on the compiled codec.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:35-56 sha256:f30d054c6371d36e9c1c8c934e74324ad729d6caf0912dfbbcc733bf88d42157
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:59-113 sha256:5fbcb0ef8efee9a856749e73cf45f1f8490e2862aee09cc8fac93d03dcdae2c2
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs:115-184 sha256:13c3179d593142f60c1636d88c288bb629e9d6aa3aebb422d8aa2adc830a5b37
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec.rs:204-226 sha256:f79745a5e46da52ff65011376c79327f2c4980604ad9e98b3b4d6ce0a231e036
-- proof-mirror: workspaces/worth-store/crates/worth-store-physical-format/src/recovery_projection/codec/frame_coordinate.rs:3-20 sha256:ad57387c71477020008f5b833c891967e082d7383dfc9ed0a559da083ba22851
namespace RedoExtentChunkReference

abbrev Bytes := List Nat

/-- `chunk_slice`: the `length` record bytes from `offset`, when the member
holds the chunk's record at its declared length and the slice is nonempty
and in bounds. -/
def chunkSlice (record : Option Bytes) (logical offset length : Nat) : Option Bytes :=
  match record with
  | none => none
  | some r =>
    if r.length = logical ∧ length ≠ 0 ∧ offset + length ≤ r.length then
      some ((r.drop offset).take length)
    else none

inductive Wire where
  | literal (bytes : Bytes)
  | slice (header : Bytes)
  deriving DecidableEq

/-- `write_frame` with `record_slice_header`. -/
def encode (h : Nat) (record : Option Bytes) (logical offset : Nat) (frame : Bytes) : Wire :=
  if h ≤ frame.length then
    match chunkSlice record logical offset (frame.length - h) with
    | some s => if s = frame.drop h then .slice (frame.take h) else .literal frame
    | none => .literal frame
  else .literal frame

/-- `read_frame` with `restored_payload`; `length` is the coordinate's. -/
def decode (h : Nat) (record : Option Bytes) (logical offset length : Nat) : Wire → Option Bytes
  | .literal bytes => if bytes.length = length then some bytes else none
  | .slice header =>
    if header.length = h ∧ h ≤ length then
      (chunkSlice record logical offset (length - h)).map (header ++ ·)
    else none

def wireBytes : Wire → Nat
  | .literal bytes => bytes.length
  | .slice header => header.length

theorem roundtrip (h : Nat) (record : Option Bytes) (logical offset : Nat) (frame : Bytes) :
    decode h record logical offset frame.length (encode h record logical offset frame)
      = some frame := by
  unfold encode
  by_cases hh : h ≤ frame.length
  · simp only [hh, ↓reduceIte]
    cases hs : chunkSlice record logical offset (frame.length - h) with
    | none => simp [decode]
    | some s =>
      by_cases he : s = frame.drop h
      · subst he
        have hl : (frame.take h).length = h := by
          rw [List.length_take]; exact Nat.min_eq_left hh
        simp [decode, hl, hh, hs, List.take_append_drop]
      · simp [he, decode]
  · simp [hh, decode]

theorem slice_restores_record_bytes (h : Nat) (record : Option Bytes)
    (logical offset length : Nat) (header bytes : Bytes)
    (hd : decode h record logical offset length (.slice header) = some bytes) :
    ∃ r, record = some r ∧ bytes = header ++ (r.drop offset).take (length - h) := by
  simp only [decode] at hd
  split at hd
  · cases record with
    | none => simp [chunkSlice] at hd
    | some r =>
      simp only [chunkSlice] at hd
      split at hd
      · simp at hd
        exact ⟨r, rfl, hd.symm⟩
      · simp at hd
  · simp at hd

theorem slice_needs_record (h logical offset length : Nat) (header frame : Bytes) :
    decode h none logical offset length (.slice header) = none ∧
      encode h none logical offset frame = .literal frame := by
  constructor
  · simp [decode, chunkSlice]
  · simp [encode, chunkSlice]

theorem slice_saves_payload (h : Nat) (record : Option Bytes) (logical offset : Nat)
    (frame header : Bytes) (he : encode h record logical offset frame = .slice header) :
    wireBytes (.slice header) + (frame.length - h) = wireBytes (.literal frame) := by
  unfold encode at he
  split at he
  · rename_i hh
    split at he
    · split at he
      · cases he
        simp [wireBytes, List.length_take, Nat.min_eq_left hh]
        omega
      · cases he
    · cases he
  · cases he

/-! ## Concrete conformance vectors & mutant kill

Replayed on the compiled Rust codec in
`worth-store-physical-format/src/recovery_projection/codec/frame_payload_tests.rs`
(`extent_chunk_reference_matches_lean_conformance_vectors`). -/

def vecRecord : Bytes := [3, 20, 37, 54, 71, 88]
def vecHeader : Bytes := [1, 2]
def vecPayload : Bytes := [37, 54, 71]
def vecTampered : Bytes := [37, 54, 72]
def vecWrongLenRecord : Bytes := [3, 20, 37, 54, 71]

/-- Vector 1: matching non-zero-offset chunk slice emits `.slice`, saves payload length, and round-trips. -/
theorem vector_matching_offset_slice :
    let frame := vecHeader ++ vecPayload
    let w := encode vecHeader.length (some vecRecord) vecRecord.length 2 frame
    w = .slice vecHeader ∧
      wireBytes w + vecPayload.length = frame.length ∧
      decode vecHeader.length (some vecRecord) vecRecord.length 2 frame.length w = some frame := by
  decide

/-- Vector 2: a chunk whose payload differs from its record slice emits `.literal` (0 saved) and round-trips. -/
theorem vector_tampered_payload_stays_literal :
    let frame := vecHeader ++ vecTampered
    let w := encode vecHeader.length (some vecRecord) vecRecord.length 2 frame
    w = .literal frame ∧
      wireBytes w = frame.length ∧
      decode vecHeader.length (some vecRecord) vecRecord.length 2 frame.length w = some frame := by
  decide

/-- Vector 3 & 4: decoding a `.slice` without its record or with a wrong-length record fails (`none`). -/
theorem vector_missing_or_wrong_length_record_refuses :
    decode vecHeader.length none vecRecord.length 2 (vecHeader.length + vecPayload.length) (.slice vecHeader) = none ∧
      decode vecHeader.length (some vecWrongLenRecord) vecRecord.length 2 (vecHeader.length + vecPayload.length) (.slice vecHeader) = none := by
  decide

/-- Mutant: omitting the `s = frame.drop h` payload equality guard in `encode`. -/
def encodeMutantUnchecked (h : Nat) (record : Option Bytes) (logical offset : Nat) (frame : Bytes) : Wire :=
  if h ≤ frame.length then
    match chunkSlice record logical offset (frame.length - h) with
    | some _ => .slice (frame.take h)
    | none => .literal frame
  else .literal frame

/-- Concrete mutant kill: omitting the payload equality guard breaks `roundtrip` on Vector 2. -/
theorem mutant_unchecked_encode_breaks_roundtrip :
    let frame := vecHeader ++ vecTampered
    decode vecHeader.length (some vecRecord) vecRecord.length 2 frame.length
      (encodeMutantUnchecked vecHeader.length (some vecRecord) vecRecord.length 2 frame)
      ≠ some frame := by
  decide

/-! ## Bounded cumulative slice restoration (`remaining_slice_bytes`) -/

/-- Decodes one wire frame while charging `length - h` restored slice bytes
against `remaining`, refusing (`none`) if cumulative slice bytes would exceed
the member's carried record budget. -/
def decodeBounded (h : Nat) (record : Option Bytes) (logical offset length remaining : Nat)
    (w : Wire) : Option (Bytes × Nat) :=
  match w with
  | .literal bytes =>
    if bytes.length = length then some (bytes, remaining) else none
  | .slice header =>
    if header.length = h ∧ h ≤ length ∧ length - h ≤ remaining then
      (chunkSlice record logical offset (length - h)).map fun s =>
        (header ++ s, remaining - (length - h))
    else none

/-- Restored slice bytes charged by a single frame. -/
def restoredSliceBytes (h length : Nat) : Wire → Nat
  | .literal _ => 0
  | .slice _ => length - h

/-- Decodes a sequence of frames under cumulative slice budget `remaining`. -/
def decodeManyBounded (h : Nat) (record : Option Bytes) (logical : Nat) :
    List (Nat × Nat × Wire) → Nat → Option (List Bytes × Nat)
  | [], rem => some ([], rem)
  | (offset, length, w) :: rest, rem =>
    match decodeBounded h record logical offset length rem w with
    | none => none
    | some (frame, rem') =>
      match decodeManyBounded h record logical rest rem' with
      | none => none
      | some (frames, rem'') => some (frame :: frames, rem'')

/-- Total restored slice payload bytes across a frame list. -/
def totalRestored (h : Nat) : List (Nat × Nat × Wire) → Nat
  | [] => 0
  | (_, length, w) :: rest => restoredSliceBytes h length w + totalRestored h rest

/-- Cumulative restored slice bytes never exceed the initial member record budget. -/
theorem decodeManyBounded_le_budget (h : Nat) (record : Option Bytes) (logical : Nat) :
    ∀ (items : List (Nat × Nat × Wire)) (rem : Nat) (frames : List Bytes) (rem' : Nat),
      decodeManyBounded h record logical items rem = some (frames, rem') →
      totalRestored h items + rem' = rem := by
  intro items
  induction items with
  | nil =>
    intro rem frames rem' hd
    simp [decodeManyBounded] at hd
    rcases hd with ⟨_, rfl⟩
    simp [totalRestored]
  | cons item rest ih =>
    rcases item with ⟨offset, length, w⟩
    intro rem frames rem' hd
    simp only [decodeManyBounded] at hd
    cases h1 : decodeBounded h record logical offset length rem w with
    | none => simp [h1] at hd
    | some step =>
      rcases step with ⟨frame, rem1⟩
      simp only [h1] at hd
      cases h2 : decodeManyBounded h record logical rest rem1 with
      | none => simp [h2] at hd
      | some tail =>
        rcases tail with ⟨tailFrames, rem2⟩
        simp only [h2, Option.some.injEq, Prod.mk.injEq] at hd
        rcases hd with ⟨_, rfl⟩
        have hTail := ih rem1 tailFrames rem2 h2
        have hStep : restoredSliceBytes h length w + rem1 = rem := by
          cases w with
          | literal bs =>
            simp only [decodeBounded] at h1
            split at h1
            · simp only [Option.some.injEq, Prod.mk.injEq] at h1
              rcases h1 with ⟨_, rfl⟩
              simp [restoredSliceBytes]
            · simp at h1
          | slice hdr =>
            simp only [decodeBounded] at h1
            split at h1
            · rename_i hcond
              cases hc : chunkSlice record logical offset (length - h) with
              | none => simp [hc] at h1
              | some s =>
                simp only [hc, Option.map_some, Option.some.injEq, Prod.mk.injEq] at h1
                rcases h1 with ⟨_, rfl⟩
                simp only [restoredSliceBytes]
                omega
            · simp at h1
        simp only [totalRestored]
        omega

/-- Vector 5: two repeated `.slice` frames exceeding the record budget refuse (`none`). -/
theorem vector_repeated_slice_exceeding_budget_refuses :
    let fullLen := vecHeader.length + vecRecord.length
    decodeManyBounded vecHeader.length (some vecRecord) vecRecord.length
      [(0, fullLen, .slice vecHeader), (0, fullLen, .slice vecHeader)] vecRecord.length = none := by
  decide

end RedoExtentChunkReference
