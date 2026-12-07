# WAL frame assembly proofs

`WalFrameAssembly.lean` proves that a WAL member frame can be sealed in the
writer's scratch buffer and shared with the append effect, instead of being
copied into a fresh frame buffer and then copied again by
`prepare_command`'s `encoded_frame().to_vec()`.

Before this change, every member's payload was hashed in the writer
scratch, copied with its header into an exactly sized frame `Vec`, and copied
a second time for the executor command, because the reserved member keeps
its frame for failure return and completion. The scratch now reserves the
frame header slot ahead of the payload. Sealing writes the header over that
slot and appends the footer where the payload already lies. `share` copies
the sealed frame once into one `Arc<[u8]>`, and the executor command holds
another handle on that allocation.

The proof shows:

- **Bytes.** Sealing an assembled buffer gives exactly the reference
  copy-then-hash frame for the payload after the slot (`seal_eq_reference`),
  whatever bytes the writer left in the slot (`seal_ignores_slot`). The member
  payload prefix, reserved and backpatched at its relative start, equals the
  prefix the offset-zero writer produced (`backpatch_at_start`,
  `backpatch_from_zero`). Every digest over the frame is therefore unchanged
  (`digests_unchanged`), and so is the length (`sealed_length`). No WAL
  wire byte, header field, footer, frame digest or redo digest moves.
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
| the removed single-buffer encoder (kept as `copying_reference` in `assembly_tests.rs`) | `reference` |
| `worth-store/.../member_planning/payload_prefix.rs` `MemberPayloadPrefix` | `backpatch` |
| `worth-store/.../durability/wal/port.rs` `prepare_command` | `sharedCost` vs `copyingCost` |
| `worth-store-physical-format/src/wal/artifact_store/mod.rs` `WalFrameAppendPlan::relative_path` | `lazyPath` |

The Rust courts are `wal_frame/assembly_tests.rs` (byte-for-byte equality
with the copying encoder from 1 B to 64 KiB + 5 B, relative-prefix backpatch,
one shared allocation at 1x/10x, refusal twins, corrupted and truncated frames
still failing decode), `worth-store-physical-format/src/wal/append/frame_plan.rs`
(assembled versus copying plans: bytes, digest, header, frontier, path,
refusals) and `worth-store-physical-format/src/wal/writer_scratch/tests.rs`.

Check with `python tools/lean/run_lean.py check specs/lean/wal_frame_assembly/WalFrameAssembly.lean`.
