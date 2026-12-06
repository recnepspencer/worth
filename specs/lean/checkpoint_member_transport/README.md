# Checkpoint member transport proofs

`CheckpointMemberTransport.lean` proves that Relational checkpoint members can
leave for anchored publication as shared handles on the checkpoint's own byte
custody instead of a second, request-funded copy.

Before this change `section/checkpoint/members.rs` copied every new member in
16 KiB chunks into an owned `Vec<u8>` and reserved the member table plus every
copied byte, although checkpoint capture had already admitted and still
retained those bytes. At 5k symbols that second bill (157.9 MB against
51.4 MB of room) refused the checkpoint with `PolicyMemoryExhausted`.

The proof shows:

- **Bytes and digests.** The chunked copy is the identity on bytes
  (`copyChunked_eq`), so the shared handle carries exactly what the copy
  carried, and publication's streamed read of it concatenates back to the same
  bytes (`streamed_eq_shared`). Every key, checksum and payload digest is
  unchanged (`digest_unchanged`). The anchored value's content digest hashes
  kind, key and length, and custody changes none of them
  (`content_digest_unchanged`).
- **The bill.** The shared bill never exceeds the copying bill
  (`shared_le_copying`). It charges only the member table for bytes their owner
  already funds (`funded_charges_table_only`, no double charge). It charges in
  full the bytes no owner funds (`unfunded_charged_in_full`, no under-charge).
  It always charges the table (`table_always_charged`). Between owner and
  transport, every retained byte is billed exactly once
  (`every_byte_billed_once`). The copy's extra peak was exactly the funded
  bytes it billed twice (`peak_reduction`).
- **Fail-closed admission.** A budget below the shared bill refuses
  (`refused_below_bill`) and leaves the ledger unchanged
  (`refusal_leaves_ledger`). When any member is funded, a budget strictly
  between the two bills exists (`red_to_green_window`). Under such a budget
  only the shared transport is admitted (`red_to_green`).
- **Corruption.** A member whose key does not hash its bytes is refused in
  either custody (`corrupted_refused`, `admits_custody_independent`).

## Mirrors

| Rust | Lean |
|---|---|
| `worth-store-relational/.../section/checkpoint/members.rs` `bill` | `sharedBill` |
| `members.rs` `unfunded_payload` | `unfunded` |
| `worth-store/.../anchored_records/member.rs` `content`, `written`, `kept` | `content`, `entry` (a staged member as a carried one) |
| `publication/admission.rs` key check | `admits` |
| `publication/admission.rs` `content_digest` kind byte | `kind` |
| `publication/member_payload.rs` `SharedMemberSource::read_next` | `streamed` |

The Rust courts are in
`worth-store-relational/src/section/checkpoint/members/tests/` and
`worth-store/src/physical_runtime/anchored_records/publication/member_payload.rs`.

Check with `python tools/lean/run_lean.py check specs/lean/checkpoint_member_transport/CheckpointMemberTransport.lean`.
