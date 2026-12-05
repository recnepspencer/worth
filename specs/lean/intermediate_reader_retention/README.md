# A collapse holds only what its intermediate-root readers reach

`IntermediateReaderRetention.lean` models which superseded frames a
checkpoint collapse of the WAL-first committed chain keeps resident in
`workspaces/worth-store`.

## Change

`publish_taken_chain` writes every chain frame the written roots reach (the
published root and any durably pinned intermediate root) and calls the
other frames superseded. A reader registered at an intermediate root still
reads some of them from residency. Before this change the whole superseded
set stayed resident and dirty while any registration read any intermediate
root of the chain. It was released only at the first publication after the
last such reader finished.

`retain_intermediate_reader_frames`
(`record_serving/publication/director/intermediate_reader_frames.rs`) now
runs the same liveness walk (`CommittedChainLiveness`) from the registered
intermediate roots over the superseded frames. It keeps only the frames that
walk reaches and discards the rest at the collapse. The registered roots come
from `registered_roots_between`, an ordered range read of the registration
index. That read is bounded by the retained-root limit and taken without the
publication-state lock. If a registered root is not a root of the chain, or
a staged block does not decode, every frame is kept, as before. Release of
the kept set is unchanged: `release_superseded_frames` drops it once no
registration reads an intermediate root.

This is sound for three reasons:

* The walk is the one that already decides what checkpoint writes for the
  published root and for every durably pinned intermediate root. A
  registered root is treated like a pinned one, except that its frames stay
  resident instead of being written.
* The walk descends only through frames it was given. A staged block that a
  written root reaches was written together with every staged block below
  it, so a walk over the superseded frames alone misses nothing a reader
  needs (`reach_written_or_superseded`).
* No registration can name an intermediate root once the chain is taken,
  so every later set of readers is a subset of the one computed at the
  collapse (`later_readers_read_available`).

## Profile

Instrumented 2,000-commit `single_row_update` on `9e33c21b70` (`--release`):

* The checkpoint runs on the upkeep thread for about 3 s. It holds one reader
  registration, here on root 701 of a chain collapsed as 656..=729. That
  registration held all 598 superseded frames of the chain for the whole run,
  and every intermediate-root hold seen was 595–608 frames.
* Dirty headroom stayed near 405–430 of 1,024 frames. The background drain is
  idle while upkeep runs the checkpoint, so foreground commits reached the
  hard backlog bound (`WFDUE`, 14–16 per run, median 35–72 ms, up to 1.1 s).
  They also hit the soft bound continuously.
* Root 701 reaches only its own copies of the paths that later commits
  rewrote. In the real-boundary test such a reader holds 18 frames whatever
  the chain length. Before this change it held 18 frames behind 2 commits and
  150 behind 24.

## Measured

`single_row_update`, 2,000 measured commits, `--release`, alternating
against `9e33c21b70`. There were 17 rounds in which both arms completed;
this table gives the median of each arm over those rounds.

| Metric | `9e33c21b70` | This change | Lower here |
|---|---:|---:|---:|
| p50 | 6.42 ms | 6.29 ms | 10/17 |
| p95 | 16.27 ms | 11.16 ms | 15/17 |
| p99 | 96.5 ms | 53.5 ms | 11/17 |
| max | 420.8 ms | 200.0 ms | 15/17 |
| mean | 9.13 ms | 8.31 ms | 14/17 |
| full syncs | 4,253 | 3,342 | 16/17 |
| directory syncs | 439 | 190 | 16/17 |
| files created | 1,979 | 1,235 | 16/17 |
| replacements | 304 | 172 | 16/17 |
| footprint | 204.2 MB | 204.9 MB | 7/17 |

Some runs ended early with `OpenAttemptRetained`, a no-effect
`RetentionPressure` refusal. That happened in 9 of 33 base runs and 12 of 33
runs with this change. In four quiet rounds the base run never reached the
hard bound and its p99 was 34–45 ms. In those rounds p99 with this change
was 47–53 ms.

## Run

```
python tools/lean/run_lean.py check specs/lean/intermediate_reader_retention/IntermediateReaderRetention.lean
python specs/proof_mirror_check.py
cargo test -p worth-store-court-application --test worth_store_court_application -- wal_first_commits
```

## Theorems

| Theorem | Property |
|---|---|
| `reach_mono`, `written_closed` | the walk is monotone in its frame set; written artifacts are closed under its descent |
| `reach_written_or_superseded` | everything a root reaches through every chain frame is written or reached by the walk over the superseded frames alone |
| `reader_reads_available` | every artifact a registered reader reaches predates the chain, is written, or is held |
| `later_readers_read_available` | any later subset of registrations stays covered |
| `held_subset_old`, `discarded_unread`, `fallback_sound` | the new hold never exceeds the old one; a discarded frame is read by no registered reader; keeping everything stays sound |
| `path_reach_same_commit`, `path_reach_below`, `path_reaches_commit`, `path_written_iff`, `path_superseded_iff` | a chain of commits that each rewrite one `P`-block path, the shape of `single_row_update` |
| `path_held_iff`, `path_held_independent_of_chain` | a reader at root `k` holds exactly commit `k`'s `P` blocks, for every chain length |
| `path_old_held_iff`, `path_old_holds_more` | the old lane held every superseded block of every commit |
| `mutant_discard_all`, `mutant_first_registered_only` | discarding every superseded frame, or walking only the first registered root, loses a frame a reader reads |

`frames_held_for_an_intermediate_reader_do_not_grow_with_the_collapsed_chain`
(`worth-store-court-application`, `wal_first_commits`) holds a reader at an
intermediate root across a checkpoint, evicts clean frames, and reads through
it. Behind 2 commits and behind 24 it holds the same frame count. On
`9e33c21b70` it fails with 150 ≠ 18. A mutant that discards every superseded
frame fails both this test and
`a_reader_of_an_intermediate_committed_root_survives_the_checkpoint_that_collapses_it`
at the reader's first read.
