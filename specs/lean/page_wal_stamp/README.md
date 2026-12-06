# Page WAL stamp basis carry, single-decode admission and restamp

`PageWalStamp.lean` proves that a commit's data frame goes through one
whole-frame CRC32C pass in the Store commit path instead of five, and that
admission, binding, the causal chain and rollback are unchanged.

Before #975 a data frame took five passes: admission decoded it twice,
binding stamped the resulting page LSN through the codec (verify, then
reseal), and `PageWalBasis::from_encoded_frame` decoded the frame it had
just stamped. #975 left three. The restamp leaves one: admission.

1. **Single-decode admission (`new_admit_eq_old_admit`, `mismatched_lsn_is_refused`).**
   `PhysicalDataFrameIdentity::admits_bytes` returns the page LSN its one
   verifying decode read, and `PreparedPhysicalDataFrame::new` admits the
   frame only when that LSN is the prior's. It accepts and refuses exactly
   the frames two-pass admission did.
2. **Admitted frames (`admitted_stored`).** `PreparedPhysicalDataFrame`
   holds an `AdmittedDataFrame`: bytes one verifying decode admitted,
   private, and changed only by `restamp_data_frame_page_lsn`.
3. **Restamp bind (`restamp_eq_stamp`, `restamp_bind_eq_new_bind`,
   `restamp_decodes_to_the_stamped_lsn`).** `PageWalBasis::stamp_frame`
   checks that the prior certifies the frame's target and the page LSN it
   was admitted at, checks strict causal advance, and restamps. The
   restamp writes the page LSN and carries the stored checksum by the
   field's own change without reading the payload. On an admitted frame it
   writes the codec stamp's bytes and binds the same basis, and the result
   decodes to the stamped LSN without being decoded.
4. **Fail-closed (`restamp_never_launders`, `untrusted_frame_is_refused`).**
   A frame that did not verify still does not after a restamp, and an
   untrusted frame never reaches the stamp: admission refuses it.
5. **Rollback (`restamp_unbind_restores_admitted_frame`, `unbind_restores_admitted_frame`).**
   Restamping a bound frame back to the prior's LSN restores its admitted
   bytes exactly.
6. **Pass count (`checksum_passes_per_frame`, `commit_checksum_bytes`).**
   Five passes per frame before #975, three after it, one now.

The checksum here is an arbitrary function of everything it covers;
`hRestamp` assumes the restamp's checksum law, which
`specs/lean/crc32c_field_restamp` proves for CRC32C itself
(`restamp_eq_reseal`, `restamp_preserves_verification`).

## Conformance

`page_wal_basis/stamp_proof_tests.rs` asserts that the stamp of an admitted
frame runs no CRC32C pass and that untrusted frames are refused at admission.
`page_wal_basis/causal_extension_tests.rs` refuses substituted priors and
frames admitted at another LSN. `prepared_frames/hot_path_proof_tests.rs`
asserts that `bind_frames` runs no CRC32C pass, writes the codec's bytes and
restores the admitted bytes on rollback.

## Run

```text
python tools/lean/run_lean.py check specs/lean/page_wal_stamp/PageWalStamp.lean
python specs/proof_mirror_check.py
```
