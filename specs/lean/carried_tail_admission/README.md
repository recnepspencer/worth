# Carried tail-page admission

`CarriedTailAdmission.lean` models how a WAL-first commit hands the inline
page it just staged to the next commit's tail load
(`worth-store/src/physical_runtime/integrity/resident_admission/carried_page.rs`,
`record_serving/planning/published_tail_page.rs`).

A single-writer append loads the published tail page of the last inline
segment on every commit (`load_published_tail_page`, inside
`plan_inline_segments`). That page is the one the previous commit staged, and
staged frames carry no resident validation memo. So master validated it fresh
each time: the durable checksum and the `inspect_inline_page` decode (three
CRC32C calls, 32.8 KiB hashed at a 16 KiB page), then a SHA-256 of the page
for its prior basis. Yet the previous commit had already proved those exact
bytes:

- data admission (`PhysicalDataFrameIdentity::admits_bytes`) ran
  `inspect_inline_page` and the page-identity check;
- the WAL stamp verified and resealed the frame;
- the basis computed the SHA-256 of the bound bytes
  (`resulting_payload_digest`);
- staging proved the resident copy byte-exact.

Now `stage_wal_durable_data` captures the last inline page of a settled
member (`CarriedInlinePageAdmission::from_last_inline_page`) into the
residency's one-page slot. The next tail load admits that carry only when four
things hold:

- the incarnation is live;
- page generation cell is equal;
- coordinate is equal;
- every resident byte equals the carried bytes.

It then projects the carried bytes with the carried digest. Anything else
takes ordinary fresh admission unchanged. Nothing is read from media on the
carried path. A cold reload, a rewritten page or a damaged frame differs in
some byte, page or coordinate, so it is validated as before. The
copied-forward image is the carried buffer, which equals the resident frame,
so the page is still copied once per commit, now at capture instead of at load.
No WAL, checkpoint or on-media format changes.

## Theorems

- `tail_eq_fresh` and `every_load_fresh`: with any proved carry, or none, the
  tail admission equals fresh admission on every input, after any history of
  settles and takes.
- `admitExact_sound`: a carried admission is exactly the fresh projection.
- `refuses_other_bytes`, `refuses_other_page`, `refuses_other_coordinate`,
  `refuses_dead_incarnation`, `invalid_refused`: fail closed on any
  difference, and a damaged frame is still refused.
- `lastInline_proved`, `slot_proved`, `extents_carry_nothing`: a carry is
  built only from admitted, stamped frames, and the slot never holds
  anything else.
- `stale_carry_harmless`: an old or superseded carry cannot change any
  admission.
- `image_exact`: the copied-forward image is the resident bytes.
- `hit_cost`, `run_cost`, `copies_unchanged`, `cost_record_independent`: a
  hit pays no CRC32C and no SHA-256, against `crcPasses` CRC32C and 1 SHA-256
  fresh, with the same page-copy count. The saving is per commit, not per
  record.

The oracle (`valid`, `project`, `sha`) is a structure parameter. There are
no custom axioms and no `sorry`, and every theorem holds for every oracle.

## Courts

`integrity/resident_admission/carried_page/tests.rs` checks two things.

`an_exact_resident_copy_projects_the_independent_decode_without_a_checksum_pass`:

- a really admitted and stamped page admits with zero CRC32C invocations,
  while the independent decode pays at least one;
- slot count, free bytes, every record descriptor, page LSN, coordinate and
  SHA-256 all equal what the public format decoders read from the same bytes.

`other_bytes_another_page_or_coordinate_and_a_dead_incarnation_are_refused`
refuses all of these:

- a flipped bit;
- a truncated frame;
- another page generation;
- a moved coordinate;
- a lifecycle that never became media-owned.

## Measured

Setup: `--release` on Windows 11, alternating
base/after binaries with temporary stage probes (since removed). Base is
`a98809c455`. The store uses `CheckpointSync`, 200 warm-up commits, then 2,000
measured single-writer commits of 1 or 10 records of 96 B. The table shows
medians of the per-run stage medians over 3 pairs, plus a warm-up pair that
was discarded.

| r | stage | base µs | after µs |
|---|---|---|---|
| 1 | `load_published_tail_page` | 22.5 | 2.1 |
| 1 | `plan_inline_segments` | 44.9 | 23.9 |
| 1 | commit p50 | 281.9 | 260.0 |
| 10 | `load_published_tail_page` | 22.9 | 2.2 |
| 10 | `plan_inline_segments` | 53.2 | 32.2 |
| 10 | commit p50 | 326.8 | 309.3 |

Per-commit counters:

| r | CRC32C calls | CRC32C KiB | allocations |
|---|---|---|---|
| 1 | 39.71 → 36.71 | 186.25 → 153.42 | 450.5 → 441.7 |
| 10 | 49.81 → 46.81 | 213.79 → 180.96 | 629.6 → 620.8 |

Carried hits were 1.00 per commit. On-disk footprints are byte-identical (30,834,863 B at r=1 and 48,867,178 B at r=10). The other stages (`project_settled_root`, `plan_member`, `prepare_command`) are unchanged within noise.
