# Inline page frames without their zero gap

`InlinePageZeroGap.lean` models how a recovery projection writes an inline
page frame
(`worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs`,
dispatched from `frame_payload.rs`). An inline page keeps its slot directory at
the front and its record bytes at the back, and every byte between them is
zero. A literal frame logged that whole gap on every append to the page, so a
1-row Directory Home commit that appends ~2.8 KB of journal records rewrote a
16 KiB page image into its WAL member. The encoder now finds the frame's
leftmost longest zero run, checks it is zero, and writes the bytes before and
after it; the decoder restores the identical frame at its coordinate's length.

On the wire (`store.physical.recovery-projection.v19`) a gapped frame is
subject kind 4 followed by two length-prefixed fields (head, tail). A run
shorter than 16 bytes, or a frame larger than one 64 KiB page, stays literal
(kind 1); the decoder refuses a kind-4 frame whose gap is shorter than 16
bytes, whose parts exceed its length, or whose length exceeds 64 KiB, before
allocating. v18 projections get the typed `UnsupportedVersion(18)` refusal;
there is no legacy decoder (undeployed Store format, Arch Law 21).

Measured on the `--release` `worth_sqlite_parity_probe` (`single_row_update`,
1,000 rows, `normal`, 400 commits, steady-state windows): WAL member bytes per
commit fell from 53,053 to 43,925 (-9,128, -17.2%). Allocation counts and
commit latency are unchanged within noise.

## Run

```
python tools/lean/run_lean.py check specs/lean/inline_page_zero_gap/InlinePageZeroGap.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `roundtrip` | decoding restores exactly the encoded frame, for every frame |
| `gap_restores_only_zeros` | a decoded gap is head, at least 16 zero bytes, tail; no nonzero byte is fabricated |
| `decode_refuses_short_or_oversized_gaps` | a short gap, oversized parts or a frame over 64 KiB decode to nothing (Rust: `InvalidFrame`) |
| `gap_saves_run_minus_prefix` | a gapped frame writes exactly `run - 8` fewer bytes, and at least 8 fewer |
| `encode_steps_bounded`, `decode_steps_bounded` | encoder reads each frame byte at most twice; decoder restores at most one 64 KiB page |
| `decodeManyBounded_le_budget` | cumulative restored zero-gap bytes across all frames in one projection never exceed `remaining_gap_bytes` (`gap_budget(encoded_bytes)`) |
| `roundtripManyBounded` | symmetric encoder gap-budget fallback (`encodeManyBounded`) guarantees every multi-frame projection round-trips unconditionally under `gapBudget(finalLen)` |
| `vector_*` | decided conformance vectors (including multi-frame gap budget refusal) replayed by the Rust tests in `inline_page_gap_tests.rs` |
| `mutant_unchecked_off_by_one_breaks_roundtrip` | an encoder trusting an off-by-one scan without the zero check loses a directory byte |
| `mutant_gap_at_end_breaks_roundtrip` | a decoder restoring the gap after the tail misplaces the page's records |

The member decoder still checks every restored frame against its redo
target's SHA-256 resulting digest; that unchanged check is not modelled. The
compiled codec is exercised by the physical-format tests
`a_real_inline_page_rides_without_its_free_gap_and_restores_exactly`,
`the_elided_run_saves_exactly_its_length_less_one_length_prefix`,
`a_gap_frame_that_no_encoder_writes_is_refused`,
`zero_gap_matches_lean_conformance_vectors`, and the Store member tests
`an_inline_page_frame_rides_the_member_without_its_gap_and_restores_exactly`,
`a_gapped_page_restoring_other_bytes_refuses_the_member`.
