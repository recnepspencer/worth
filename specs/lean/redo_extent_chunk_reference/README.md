# Extent chunk frames that refer to their record

`RedoExtentChunkReference.lean` models how a canonical redo member writes its
recovery projection's frames
(`worth-store-physical-format/src/recovery_projection/codec/frame_payload.rs`).
An extent chunk frame is a fixed chunk header followed by a slice of its own
record, and the member already carries that record as a redo record. Inside a
member such a frame is written as its header plus a reference to the slice,
and decoding restores the identical frame. Any frame whose payload differs from
its record slice, and every frame outside a member, is written literally.
On the wire (`store.physical.recovery-projection.v18` and later) a referring frame is
subject kind 3 followed by its 112-byte chunk header; literal frames keep
kinds 1 (inline page) and 2 (extent chunk) and their exact previous length.
Since v19 an inline page frame may instead be written without its zero gap
(kind 4, `specs/lean/inline_page_zero_gap`); extent chunk frames are unchanged.

For a 1-row Directory Home commit this removes the second copy of the
Relational canonical commit record (about 25 KB) from every WAL member.

## Run

```
python tools/lean/run_lean.py check specs/lean/redo_extent_chunk_reference/RedoExtentChunkReference.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `roundtrip` | decoding restores exactly the encoded frame, for every frame, record and chunk coordinate |
| `slice_restores_record_bytes` | a decoded reference is its header followed by exactly the record slice; no payload byte is fabricated |
| `slice_needs_record` | without the member's record a reference decodes to nothing (Rust: `InvalidFrame`) and the encoder never refers |
| `slice_saves_payload` | a referenced frame writes only its header; the saving is exactly its payload |

The member decoder still checks every restored frame against its record
target's SHA-256 resulting digest; that unchanged check is not modelled. The
compiled codec is exercised by the Rust tests
`extent_record_bytes_ride_the_member_once_and_restore_exactly`,
`a_frame_that_differs_from_its_record_is_written_literally`,
`a_reference_restoring_other_bytes_refuses_the_member` (Store), and
`a_member_restores_the_frame_its_record_slice_stands_for`,
`a_referenced_frame_outside_a_member_holding_its_record_is_refused`
(physical format).
