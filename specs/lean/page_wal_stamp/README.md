# Page WAL stamp basis carry and single-decode admission

`PageWalStamp.lean` proves that eliminating two redundant whole-frame CRC32C
passes per data frame in the Store commit path (`5 → 3` passes per frame,
saving `32 KiB` of CRC work per `16 KiB` page) preserves exact admission,
binding, causal-chain, and rollback semantics:

1. **Single-decode admission (`new_admit_eq_old_admit`, `mismatched_lsn_is_refused`):**
   `inspect_inline_page` and `decode_extent_chunk_with_page_lsn` already decode
   and CRC32C-verify the durable frame header (`frame.page_lsn`) in one pass.
   `PhysicalDataFrameIdentity::admits_bytes` now returns `Option<PhysicalPageLsn>`
   from that single pass so `PreparedPhysicalDataFrame::new` checks
   `admits_bytes(format, &bytes) == Some(prior.page_lsn())` without a second
   `decode_data_frame_page_lsn` pass — accepting and refusing the exact same
   frames as before (`newAdmit = oldAdmit`).
2. **Carried stamp basis (`stamp_decodes_to_the_stamped_lsn`, `new_bind_ok_iff_old_bind_ok`, `untrusted_frame_is_refused`, `unbind_restores_admitted_frame`):**
   `PageWalBasis::stamp_frame` validates prior identity and strict causal
   advance before mutating bytes, invokes `encode_data_frame_page_lsn` (which
   still verifies and reseals the frame), and carries `resulting_page_lsn`
   directly instead of re-decoding the frame it just stamped. Because every
   admitted frame had `incoming_lsn == prior.page_lsn()`, rolling back an
   earlier bound frame via `unbind_frame` restores its exact admitted bytes.
3. **Pass & byte reduction (`checksum_passes_per_frame`, `commit_checksum_bytes`):**
   `5 → 3` CRC32C passes per data frame (`-2` passes per frame).

## Run

```text
python tools/lean/run_lean.py check specs/lean/page_wal_stamp/PageWalStamp.lean
python specs/proof_mirror_check.py
```
