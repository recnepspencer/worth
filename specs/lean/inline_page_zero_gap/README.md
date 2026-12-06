# Inline page frames without their zero gap

`InlinePageZeroGap.lean` models how a recovery projection writes an inline
page frame
(`worth-store-physical-format/src/recovery_projection/codec/inline_page_gap.rs`,
dispatched from `frame_payload.rs`). An inline page keeps its slot directory at
the front and its record bytes at the back, and every byte between them is
zero. A literal frame logged that whole gap on every append to the page, so a
1-row Directory Home commit that appends ~2.8 KB of journal records rewrote a
16 KiB page image into its WAL member. The encoder now finds the frame's
leftmost longest zero run and writes the bytes before and after it; the
decoder restores the identical frame at its coordinate's length.

The scan tests a 32-byte block at once where the frame is zero (an inline page
is mostly gap) and an 8-byte word at once where it holds no zero byte (its
records), falling back to bytes only inside a mixed word. The scan reports
only bytes it read as zero (`scan_run_zero`), so the encoder no longer reads
the elided run a second time to check it (master did). In the `--release`
commit probe (`commit_probe`, 64-byte records, 2,000 commits, 10 alternating
pairs) the projection encode fell from 5.6 to 3.0 µs per commit at one record
and from 5.5 to 3.3 µs at ten; the wire bytes are unchanged.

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
| `scan_run_zero` | the run the scan reports lies in the frame and holds only zeros |
| `encode_eq_checked` | the encoder without the second read equals master's checked encoder, frame for frame |
| `scanFrom_zeros`, `scanFrom_nonzero` | an all-zero block or word extends the run through its end; a word without a zero byte restarts the run after it |
| `blockZeroRun_eq` | the Rust block/word/byte scan equals the byte-at-a-time scan for every split into nonempty blocks and words |
| `roundtrip` | decoding restores exactly the encoded frame, for every frame |
| `gap_restores_only_zeros` | a decoded gap is head, at least 16 zero bytes, tail; no nonzero byte is fabricated |
| `decode_refuses_short_or_oversized_gaps` | a short gap, oversized parts or a frame over 64 KiB decode to nothing (Rust: `InvalidFrame`) |
| `gap_saves_run_minus_prefix` | a gapped frame writes exactly `run - 8` fewer bytes, and at least 8 fewer |
| `encode_steps_bounded`, `decode_steps_bounded` | encoder reads each frame byte once (master: at most twice); decoder restores at most one 64 KiB page |
| `encode_saves_rescan` | the same wire as master's encoder, one elided-run read fewer |
| `decodeManyBounded_le_budget` | cumulative restored zero-gap bytes across all frames in one projection never exceed `remaining_gap_bytes` (`gap_budget(encoded_bytes)`) |
| `roundtripManyBounded` | symmetric encoder gap-budget fallback (`encodeManyBounded`) guarantees every multi-frame projection round-trips unconditionally under `gapBudget(finalLen)` |
| `vector_*` | decided conformance vectors (including multi-frame gap budget refusal) replayed by the Rust tests in `inline_page_gap_tests.rs`; `vector_block_scan` crosses word, block and remainder boundaries |
| `mutant_restart_at_word_start_is_caught` | a word scan restarting the run at a record word's start would elide the record word |
| `mutant_unchecked_off_by_one_breaks_roundtrip` | an encoder trusting an off-by-one scan without the zero check loses a directory byte |
| `mutant_gap_at_end_breaks_roundtrip` | a decoder restoring the gap after the tail misplaces the page's records |

The member decoder still checks every restored frame against its redo
target's SHA-256 resulting digest; that unchanged check is not modelled. The
compiled codec is exercised by the physical-format tests
`a_real_inline_page_rides_without_its_free_gap_and_restores_exactly`,
`the_elided_run_saves_exactly_its_length_less_one_length_prefix`,
`a_gap_frame_that_no_encoder_writes_is_refused`,
`zero_gap_matches_lean_conformance_vectors`, the scan courts in
`codec/inline_page_gap/zero_run_scan_tests.rs` (a byte-at-a-time oracle at
every alignment and on pseudo-random frames up to 16 KiB, and `has_zero_byte`
over every 8-byte word of the alphabet {0, 1, 0x7F, 0x80, 0xFF}), and the
Store member tests
`an_inline_page_frame_rides_the_member_without_its_gap_and_restores_exactly`,
`a_gapped_page_restoring_other_bytes_refuses_the_member`.
