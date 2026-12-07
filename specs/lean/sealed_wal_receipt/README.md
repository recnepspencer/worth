# Sealed WAL receipts and shared projection frames

`SealedWalReceipt.lean` proves two hot-path cuts on a commit's WAL member.

1. The backend no longer hashes a sealed WAL frame after writing it. The
   receipt reports the frame identity its encoder sealed for exactly those
   bytes: the digest of the frame's sealed 88-byte header, whose CRC32C seal
   covers the payload.
2. The recovery projection shares its data frames' bytes with the admitted
   frames instead of copying each one, typically 16 KiB.

## The sealed receipt

The backend used to hash every appended or created WAL frame after the
effect, to report the digest in its receipt. `EncodedWalFrameV1` is built
only by the physical-format sealer (`from_sealed` is private to it), and its
one `Arc` allocation cannot change after sealing. So its frame identity is a
function of its bytes by construction (`SealedFrame.sealed`).

The backend write payload (`ArtifactWritePayload`) is either raw bytes,
hashed after the effect as before, or a sealed frame, whose identity is
carried. A caller cannot name a bare digest.

- **Soundness (`raw_receipt_is_hash`, `sealed_receipt_is_identity`).** A raw
  receipt is the hash of the bytes written; a sealed receipt is the frame
  identity of the bytes written.
- **Same bytes (`sealed_write_bytes_eq_raw`).** A sealed write leaves the same
  file bytes at the same offset and length as the raw write of those bytes.
- **Raw stays hashed (`raw_receipt_iff`, `forged_raw_differs`).** A raw
  payload reports its own hash and nothing else, so frame-shaped or forged
  raw bytes never borrow a sealed frame's identity.
- **Settlement (`sealed_write_settles`, `raw_substitute_refused`).** The
  command binds the frame identity (`wal_frame_completion_binding`). A sealed
  write always settles; a raw write of the same bytes cannot stand in for it.
- **Bounded identity (`identity_input_bounded`).** The identity reads at most
  the header slot, whatever the payload size.
- **Cost (`sealed_elides_one_pass`, `elided_bytes_scale`,
  `maintenance_passes`).** The backend hashes no frame byte for a sealed
  write, at any frame size. The maintenance-frame path also no longer
  rehashes the sealed frame while it builds its command.

## Shared projection frames

`PersistedPhysicalRecoveryFrame::shared` takes the admitted frame's
`Arc<Vec<u8>>` and runs the same `frame_matches` subject and length check as
the copying `new`.

- **Equivalence (`shared_eq_copied`, `shared_encoding_eq`).** The shared
  frame is the copied frame, so the WAL wire bytes and every digest over
  them are unchanged.
- **Copy-on-write restamp (`restamp_value`, `restamp_keeps_projection`,
  `restamp_wf`, `unshared_restamp_copies_nothing`).**
  `BoundDataFrame::unseal` goes through `Arc::unwrap_or_clone`. The frame always
  holds exactly the restamped bytes. A projection that still shares them
  keeps the bytes it was planned from. An unshared frame is restamped in
  place. Planning drops the projection before the unbinding unseal of a
  refused frame plan, so that path also writes in place.
- **Cost (`projection_saves_copy`).** Sharing saves one frame allocation and
  one frame copy per data frame.

## Mutants

- `mutant_bare_digest_launders`: a payload that accepts a bare digest can
  report bytes that were not written.
- `mutant_in_place_restamp_corrupts`: restamping a shared cell in place
  changes the projection's bytes.
- `mutant_unchecked_shared_admits_wrong_length`: a sharing constructor
  without `frame_matches` admits a frame that the copying constructor
  refuses.

## Rust courts

- `worth-store-physical-backend/src/filesystem_media/artifact_tree/artifact_write_payload_tests.rs`:
  raw bytes are hashed after the effect. A sealed frame reports its frame
  identity, the SHA-256 of its sealed header, from 1 B to 16 KiB + 3 B.
  Unsealed and forged frame-shaped raw bytes are still hashed.
- `worth-store-physical-backend/src/filesystem_media/tests/sealed_wal_frame_write.rs`:
  sealed and raw scheduled new-file writes and appends leave byte-identical
  files at the same ranges; sealed receipts report the frame identity and raw
  receipts the hash of the bytes. A raw append of forged frame bytes reports
  their own digest.
- `worth-store/src/physical_runtime/durability/data/page_wal_basis/stamp_proof_tests.rs`:
  a shared projection frame equals the copied one and points at the admitted
  bytes. A restamp while it is shared leaves it unchanged. An unshared
  restamp writes in place. Wrong-length frames are refused by both
  constructors.
- `worth-store-physical-format/src/wal/append/frame_plan.rs` and
  `worth-store-physical-format/src/wal_frame/assembly_tests.rs`: a clone of
  the sealed frame shares its allocation and frame identity.

## Run

```text
python tools/lean/run_lean.py check specs/lean/sealed_wal_receipt/SealedWalReceipt.lean
python specs/proof_mirror_check.py
```
