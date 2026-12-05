# Sealed-page repacks commit WAL-first and reclaim reuses its covering checkpoint

`SealedRepackWalFirst.lean` models three changes in `workspaces/worth-store`.

## WAL-first repack

A covered sealed-page repack used to publish its own root on every slice: it
published the committed backlog, appended and flushed its WAL member, wrote
and synchronized fresh segment, manifest and root files, replaced the catalog
and synchronized the namespace. On a real World Home under `StrictFullSync`
that was 10 full syncs, 3 directory syncs, 3 atomic replaces and 9–11 created
files per one-generation slice.

`commits_wal_first` now also admits exactly the shape `mark_sealed_page_repack`
produces: a sealed repack, a selected segment rewrite of one page,
`UnknownLegacy` content and no anchor. The repack then commits like an
ordinary WAL-first append. After its WAL barrier its successor root stays
resident, and the next checkpoint publishes every relocation of the round as
one root. One slice now costs exactly its WAL flush.

The membership-only vacate of an empty generation has no data frame, so
`stage_wal_durable_data` settles a root-only member without staging a frame,
as `dispatch_wal_durable_data` already did on the publication path.

Crash safety:

* Recovery replays every member after the published root's cutoff. A pending
  repack member carries its relocations and its page removals.
  `materialization::collect` keeps the last writer per key, which equals the
  sequential fold (`collect_is_fold`). Legacy and WAL-first leave the same
  recovered state at every seam (`crash_equivalent`). Every acknowledged chain
  prefix recovers the committed root that readers saw
  (`acknowledged_chain_recovers`).
* `terminal_generation` admits consecutive unpublished generations only while
  every member is collapsible. A relocating repack is already collapsible
  (`Operation::None`). The empty-generation vacate (`SealedPagesVacated`) now
  is too. Every other operation still refuses mid-chain.
* The vacated file stays charged until a checkpoint publishes the repack's
  root (`settle_published_delta`). Reclaim deletes it only under a checkpoint
  captured past the repack's source root. The recovery-horizon rule from
  `sealed_repack_bounds` (vacate only generations whose pages precede a
  completed checkpoint's WAL end) is unchanged.

## Covering checkpoint reuse

`Slice::RepackCheckpoint` completes a maintenance checkpoint. The first
`Slice::Reclaim` then started with no covering checkpoint and completed
another one, and so did every later reclaim slice. The director now retains
the newest completed maintenance or retirement checkpoint
(`RetainedCoveringCheckpoint`). A pass starts from that checkpoint and leaves
its own newest one behind. `checkpoint_covers` depends only on the captured
root generation, and the recovery basis only advances, so the reuse is sound
(`pass_sound`). A claim the retained checkpoint does not cover still completes
a fresh checkpoint (`uncovered_takes_fresh`).

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, alternating base (`9e9b539481`, which already carries the
unfenced checkpoint pre-drain and range write handle reuse) / after pairs,
medians of the 5 pairs in which both arms completed:

| | p50 | p95 | p99 | max | mean | full syncs | dir syncs | files | replacements | footprint |
|---|---|---|---|---|---|---|---|---|---|---|
| base | 4.89 ms | 10.86 ms | 139.4 ms | 603 ms | 9.13 ms | 5,096 | 595 | 2,948 | 563 | 205.9 MB |
| after | 4.79 ms | 6.53 ms | 69.0 ms | 247 ms | 6.64 ms | 3,509 | 229 | 1,387 | 211 | 204.4 MB |

p95, p99, max and mean improve in every pair, p50 in 4 of 5 (+2% in the
fifth). Measured on a Windows host shared with other builds. Both arms hit
the same pre-existing `ProductUnpublished(OpenAttemptRetained)` commit
refusal in some runs (base 3 of 9, after 2 of 9); those runs are excluded.

The base tail was a train of repack commits of about 117 writes, 112 full
syncs, 24 replacements and 107 created files each (median 328 ms, about 12
per run). With repacks WAL-first that shape disappears. The remaining tail is
checkpoint and backlog publications that synchronize 16–40 touched artifacts
one after another (one publication about 50 ms, two in one commit about
140 ms, up to 340–525 ms).

## Run

```
python tools/lean/run_lean.py check specs/lean/sealed_repack_wal_first/SealedRepackWalFirst.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-court-application --test worth_store_court_application -- sealed_page_repack wal_first_commits
```

## Theorems

| Theorem | Property |
|---|---|
| `ordinary_append_eligible`, `sealed_repack_eligible` | both shapes commit WAL-first |
| `selected_rewrite_refused`, `extent_copy_refused`, `duplicate_repack_refused`, `anchored_repack_refused`, `planned_repack_refused`, `repack_of_other_content_refused` | every other rewrite shape stays on the publication path |
| `mutant_shape_admits_multi_page` | admitting any sealed repack regardless of shape is refuted |
| `collect_is_fold`, `foldl_applyUpdate_eq` | the last-writer materialization equals the WAL-order fold, removals included |
| `crash_equivalent`, `durable_repack_recovers`, `acknowledged_chain_recovers` | WAL-first and legacy recover identically at every seam |
| `vacate_chain_admitted`, `old_rule_refuses_vacate_chain` | the new chain rule admits a vacate mid-chain; the old one refused it |
| `other_mid_chain_refused`, `released_mid_chain_refused`, `group_mid_chain_refused`, `gap_refused`, `lone_vacate_admitted`, `collapsible_monotone` | the chain rule still fails closed and admits every chain the old rule admitted |
| `slice_syncs_bounded`, `round_syncs` | a slice pays at most one sync and no directory sync, 12 fewer than measured before |
| `pass_sound`, `seeded_pass_free`, `uncovered_takes_fresh`, `unseeded_pays`, `round_checkpoints`, `retain_monotone`, `covers_monotone` | covering reuse retires only covered artifacts and saves one checkpoint per reclaim slice |
