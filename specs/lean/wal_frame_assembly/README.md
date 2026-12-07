# WAL frame assembly proofs

`WalFrameAssembly.lean` proves that a WAL member frame can be sealed in the
writer's scratch buffer and shared with the append effect, instead of being
copied into a fresh frame buffer and then copied again by
`prepare_command`'s `encoded_frame().to_vec()`.

A `WRSTWAL1` frame is an 88-byte header and the payload, with no footer. The
header's last four bytes are a CRC32C seal over the 84 header bytes before
it and the payload. The writer scratch reserves the header slot ahead of the
payload. Sealing computes the seal in one pass over the unsealed header
fields and the payload where it already lies, and writes the sealed header
over the slot. `share` copies the sealed frame once into one `Arc<[u8]>`,
and the executor command holds another handle on that allocation.

The proof shows:

- **Bytes.** Sealing an assembled buffer gives exactly the reference
  copy-then-seal frame for the payload after the slot (`seal_eq_reference`),
  whatever bytes the writer left in the slot (`seal_ignores_slot`). The member
  payload prefix, reserved and backpatched at its relative start, equals the
  prefix the offset-zero writer produced (`backpatch_at_start`,
  `backpatch_from_zero`). Every digest over the frame is therefore unchanged
  (`digests_unchanged`). The frame is the header slot plus the payload
  (`sealed_length`), and its identity is the digest of the sealed header
  alone (`frame_identity_is_sealed_header`).
- **Hashing.** The seal covers the unsealed header and the payload exactly
  once (`seal_covers_payload_once`). SHA-256 reads only the declared identity
  and the fixed-size sealed header, so its work does not grow with the payload
  (`sha_bytes_independent_of_payload`); the retired footer encoder hashed
  every payload byte twice (`footer_hashed_payload_twice`).
- **Fail-closed sealing.** An empty payload is refused, including a buffer
  cut into the header slot (`seal_refuses_empty`), as the encode request
  refuses an empty payload.
- **Cost.** The copying path made two frame allocations and two frame copies
  per member. The shared path makes one of each (`shared_saves_one`). Extra
  readers cost nothing (`handles_free`). The saving is exactly one frame at
  every size (`saving_scales_with_frame`), and the allocation count is the
  same at 1x and 10x frame bytes (`allocations_constant`).
- **Artifact path.** `WalFrameAppendPlan::relative_path` is rendered from the
  sealed header's segment coordinates instead of being built and stored for
  every planned frame. It names the same artifact (`lazy_path_eq`).

## Mirrors

| Rust | Lean |
|---|---|
| `worth-store-physical-format/src/wal_frame/assembly.rs` `WalFrameV1Assembly::begin`, `seal` | `beginFrame`, `sealFrame` |
| `wal_frame/assembly.rs` `SealedWalFrameV1::share` | `shareCost` |
| the copy-then-seal reference encoder (`copying_reference` in `assembly_tests.rs`) | `reference`, `sealedHeader` |
| `worth-store/.../member_planning/payload_prefix.rs` `MemberPayloadPrefix` | `backpatch` |
| `worth-store/.../durability/wal/port.rs` `prepare_command` | `sharedCost` vs `copyingCost` |
| `worth-store-physical-format/src/wal/artifact_store/mod.rs` `WalFrameAppendPlan::relative_path` | `lazyPath` |

The Rust courts are `wal_frame/assembly_tests.rs` (byte-for-byte equality
with the copying encoder, sealed by an independent bit-at-a-time CRC32C,
from 1 B to 64 KiB + 5 B, relative-prefix backpatch,
one shared allocation at 1x/10x, refusal twins, corrupted and truncated frames
still failing decode), `worth-store-physical-format/src/wal/append/frame_plan.rs`
(assembled versus copying plans: bytes, digest, header, frontier, path,
refusals), `worth-store-physical-format/src/wal/writer_scratch/tests.rs` and
`wal_frame/single_pass_tests.rs` (golden vector, one CRC32C pass on encode and
decode, every single-bit flip refused, retired `WORTHWAL` refused).

Check with `python tools/lean/run_lean.py check specs/lean/wal_frame_assembly/WalFrameAssembly.lean`.
