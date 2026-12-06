# CRC32C field restamp proofs

`Crc32cFieldRestamp.lean` proves that a data frame's page LSN can be
rewritten without reading the frame's payload, and that the result is
bit-identical to resealing the whole frame.

Binding a commit's data frame to its WAL range rewrites one 8-byte field,
the frame's page LSN. The codec stamp (`encode_data_frame_page_lsn`) verifies
the whole frame and then reseals it: two CRC32C passes over a 16 KiB page.
Admission (`PreparedPhysicalDataFrame::new`) has already verified those
bytes, and the frame type is sealed, so the verification repeats a proof the
frame carries.

CRC32C is linear over XOR. Replacing a field changes the checksum by the
field's own byte difference, carried over the bytes after the field as if
they were zeros. Carrying a register over `n` zero bytes is a linear map on
32 bits, so it is a 32-column table. `ZERO_EXTENSION[k]` is the table for
`2^k` zero bytes, and any count applies one table per set bit. The restamp
(`restamp_data_frame_page_lsn`) therefore runs eight table byte rounds and at
most 32 table applications (nine for a 16 KiB page), whatever the frame
length.

The same law gives a sealed frame's whole-artifact checksum. A manifest
block reference carries the checksum of every byte of the block
(`durable_artifact_checksum`), and the planner computed it with a second full
pass right after encoding the block. That checksum differs from the stored
frame checksum only by the checksum field's own contribution, so
`sealed_frame_artifact_checksum` derives it from the 48 header bytes. It
equals the full checksum exactly when the stored checksum verifies the
frame, so a reference built from it never vouches for bytes that fail their
own frame check. The segment-membership planner (`update_planning.rs`
`stage`) and the free-space header reference of the successor root
(`projection.rs`) now derive their checksums the same way, and the carried
manifest admission compares the derived checksum of a carried frame with its
reference (`specs/lean/carried_manifest_admission`).

## Mirrors

`workspaces/worth-store/crates/worth-store-physical-format/src/record_framing/`

| Rust | Lean |
|---|---|
| `crc32c.rs` `bit_step` | `bitStep` |
| `crc32c.rs` `byte_round` | `sarwate` |
| `crc32c_zero_extension.rs` `apply_operator` | `applyOp` (`applyUpTo`) |
| `crc32c_zero_extension.rs` `zero_extension_operators` | `zeroOp` |
| `crc32c_zero_extension.rs` `extend_over_zero_bytes` | `extend 32 0` |
| `crc32c_zero_extension.rs` `field_replacement_delta` | `restampDelta` |
| `crc32c_zero_extension.rs` `checksum_with_field_inserted` | `sealedArtifact` |
| `durable_frame.rs` `restamp_data_frame_page_lsn` | `restamp` |
| `durable_frame.rs` `sealed_frame_artifact_checksum` | `sealedArtifact` |
| `physical_runtime/record_serving/access/segment_membership/update_planning.rs` `stage` | `sealedArtifact` |
| `physical_runtime/record_serving/planning/rebased_root/projection.rs` `free_space_checksum` | `sealedArtifact` |

## Theorems

| Theorem | Property |
|---|---|
| `bitStep_xor`, `steps_xor`, `steps_zero` | register steps are linear over XOR |
| `sarwate_eq`, `foldl_sarwate` | `byte_round` is eight bit steps of `crc ^ byte` |
| `crcSpec_xor` | equal-length messages: the register difference is the register of the byte difference from zero |
| `crcSpec_zeros` | zero bytes only advance the register, eight steps each |
| `checksum_field_replacement` | replacing a field changes the checksum by `fieldDelta`, whatever the bytes before and after it |
| `applyOp_eq` | a 32-column table of a register map applies that map to every register |
| `zeroOp_eq` | `ZERO_EXTENSION[k]` is the map of `2^k` zero bytes |
| `extend_eq`, `extend_over_zero_bytes_eq` | one table per set bit of a `u32` count is the register after that many zero bytes |
| `restampDelta_eq` | `field_replacement_delta` is the field's checksum change |
| `restamp_eq_reseal` | on a verified frame the restamp is bit-identical to recomputing the checksum (`refresh_checksum`) |
| `restamp_preserves_verification` | the restamped frame verifies exactly when the submitted frame did: a restamp never makes a corrupted frame verify |
| `artifact_frame_relation` | the checksum of every byte is the frame checksum XOR the checksum field's contribution carried over the payload |
| `sealed_artifact_eq_iff_verified`, `sealed_artifact_eq_artifact_checksum` | the derived checksum is the whole-artifact checksum exactly when the stored checksum verifies the frame |
| `operatorApplications_le`, `page_restamp_work` | at most 32 table applications for any count; nine for a 16 KiB page, where a reseal reads 16380 bytes |

The checksum here is the bit-at-a-time definition. `specs/lean/crc32c_slicing`
proves the production slicing-by-8 `checksum` equal to it on every input, so
the theorems hold for the bytes the Store writes and verifies.

## Conformance

The Rust court `record_framing/durable_frame_restamp.rs` compares the
restamp with the codec stamp on frames of many lengths, alignments and
LSNs, counts the executed CRC rounds, and refuses corrupted frames. The
court `record_framing/durable_frame_artifact_checksum.rs` compares the
derived artifact checksum with the full checksum and refuses corrupted
frames, and the unit tests in `record_framing/crc32c_zero_extension.rs`
check the operators against an independent bit-at-a-time definition.

## Run

```text
python tools/lean/run_lean.py check specs/lean/crc32c_field_restamp/Crc32cFieldRestamp.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED`. No unfinished proofs and no axiom
outside `propext`, `Classical.choice` and `Quot.sound`.

## Drift guard

The header's `-- proof-mirror:` lines pin `bit_step`, `byte_round`, the
zero-extension operators and the restamp. `python specs/proof_mirror_check.py`
reports any pinned range whose source changed. After reviewing the proofs
against the new code, refresh the pins.
