# Page WAL stamp basis carry, pre-seal admission and the one seal

`PageWalStamp.lean` proves that a commit's data frame goes through one
whole-frame CRC32C pass in the Store commit path instead of five, and that
admission, binding, the causal chain and rollback are unchanged.

Before #975 a data frame took five passes: admission decoded it twice,
binding stamped the resulting page LSN through the codec (verify, then
reseal), and `PageWalBasis::from_encoded_frame` decoded the frame it had
just stamped. #975 left three. Pre-seal binding leaves one: the seal.

1. **Single-decode admission (`new_admit_eq_old_admit`, `mismatched_lsn_is_refused`).**
   The base the pre-seal path is compared against.
2. **Pre-seal admission (`seal_admit_eq_new_admit`).** The encoder builds
   an `UnsealedDataFrame` recording the subject, format and page LSN it
   wrote. `PreparedPhysicalDataFrame::new` compares those facts with the
   target and the prior and reads no byte; it accepts exactly what
   single-pass admission accepted of the frame sealed at its carried LSN.
3. **One seal (`seal_eq_stamp`, `seal_bind_eq_new_bind`,
   `seal_decodes_to_the_sealed_lsn`).** `PageWalBasis::stamp_frame` checks
   that the prior certifies the frame's target and the page LSN it was
   admitted at, checks strict causal advance, and seals once at the page LSN
   the delta reaches. The sealed bytes are the codec stamp's bytes and bind
   the same basis.
4. **Fail-closed (`untrusted_frame_is_refused`).** A frame that does not
   verify never binds through the codec stamp.
5. **Rollback (`unseal_restores_admitted_frame`, `unbind_restores_admitted_frame`).**
   Unbinding abandons the seal at the prior's LSN and restores the admitted
   frame exactly.
6. **Pass count (`checksum_passes_per_frame`, `commit_checksum_bytes`).**
   Five passes per frame before #975, three after it, one now.

The checksum here is an arbitrary function of everything it covers.

## Conformance

`page_wal_basis/stamp_proof_tests.rs` asserts that admission and stamp of a
frame run exactly one CRC32C pass and that a frame built for another target
is refused at admission. `page_wal_basis/causal_extension_tests.rs` refuses
substituted priors and frames admitted at another LSN.
`prepared_frames/hot_path_proof_tests.rs` asserts that `bind_frames` seals
each frame once, writes the codec's bytes and restores the admitted frames on
rollback. `record_framing/durable_frame_tests.rs` asserts the one-pass seal
against the production codec.

## Run

```text
python tools/lean/run_lean.py check specs/lean/page_wal_stamp/PageWalStamp.lean
python specs/proof_mirror_check.py
```
