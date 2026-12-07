# A reclamation slice holds the writer only for its root step

`ReclaimWriterHold.lean` models which part of a sliced reclamation repack
holds the Home journal writer in `workspaces/worth-store`
(`worth-store-application` `checkpoint/reclaim.rs`, `worth-store`
`lifecycle/serving_runtime/repack/step.rs`).

## Change

Before this change a repack slice ran whole inside
`excluding_home_journal_writers`. The slice scanned segment membership for a
sparse sealed generation (`next_sealed_page_repack`, 1.5 to 5 ms), completed a
fuzzy Store checkpoint when the retained recovery horizon did not cover that
generation (about 80 ms, once per round), then prepared and executed the
WAL-first repack (about 0.4 ms). Commits waited at writer admission for all of
it. In traced `--release` runs, consecutive held repack slices were the commits
ranked 15 to 30 by latency, so they set the p99.

Now `reclaim::after_checkpoint` splits each slice in two:

* `prepare_slice` runs, without the writer, everything that changes no root.
  For a repack this is `select_sealed_repack_within_request`: the membership
  scan and the covering checkpoint. A selection that names no generation
  answers the slice with no hold at all. The trailing repack checkpoint still
  runs entirely here, as before.
* `run_held` runs the root step under the writer. For a repack this is
  `repack_selected_within_request`: preparation and the WAL-first repack of
  the selected generation. It never selects, scans or completes a checkpoint.
  Evacuation and reclaim slices are unchanged and still run whole under the
  writer.

This is sound for three reasons:

* A sealed generation's pages only leave membership, and the recovery horizon
  only advances. A generation covered when it was selected is still covered
  under any later root and horizon (`selected_covered_executes_under_moved_root`).
  Moving selection out of the hold therefore refuses nothing that master
  executed.
* `prepare_sealed_page_repack` reuses the selection's scan only under the root
  the scan was read under. Under any other root it re-reads the generation,
  and it refuses a generation the horizon does not cover. So the held repack
  relocates exactly the live records of the root it executes under
  (`held_repack_relocates_current_live_set`) and fails closed
  (`held_repack_executes_only_covered`). Reusing a stale scan would relocate a
  dead record (`mutant_stale_scan_relocates_a_dead_record`).
* Unheld then held is exactly master's work in master's order
  (`split_runs_master_work`), so the slice spends what it spent before. A
  covering checkpoint orders WAL-first installs behind its own install fence,
  as the trailing repack checkpoint and the Home checkpoint do
  (`UnfencedCheckpointPredrain`).

`ReclaimSliceBounds` carries the schedule-level effect: `Step.holds`, and
`ended_selection_answers_without_writer` and
`selected_repack_waits_for_writer`. The per-hold and per-checkpoint bounds
are unchanged, and 226 is now an upper bound on holds, not the exact count.

The same change re-reads the hard backlog bound once a commit owns the
publication serial (`DecoupledBacklogDrain`, `Recheck`).

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000
--durability normal`, `--release`, 12 rounds. Each round ran the three arms in
rotated order, and the machine was otherwise idle. Master is ee4fa7f618, `a`
is this split alone, and `b` is the split plus the re-check. No arm failed and
every checksum matched. "lower" counts the rounds where the arm beat master.

| | master | a | lower | b | lower |
|---|---:|---:|---:|---:|---:|
| p50 µs | 2,660 | 2,681 | 6/12 | 2,720 | 9/12 |
| p95 µs | 3,444 | 3,760 | 6/12 | 3,618 | 8/12 |
| p99 µs | 8,779 | 5,497 | 12/12 | 5,561 | 12/12 |
| max µs | 326,531 | 261,112 | 9/12 | 150,864 | 10/12 |
| mean µs | 3,290 | 3,412 | 10/12 | 3,324 | 11/12 |

## Run

```
python tools/lean/run_lean.py check specs/lean/reclaim_writer_hold/ReclaimWriterHold.lean
python specs/proof_mirror_check.py
cargo test -p worth-store-application --lib -- reclamation_writer_deferral
```

## Theorems

| Theorem | Property |
|---|---|
| `held_repack_runs_no_select_or_checkpoint` | the held part of a repack slice is at most preparation and execution |
| `split_runs_master_work` | unheld then held is master's work, in master's order |
| `ended_selection_takes_no_hold`, `uncovered_selection_takes_no_hold` | a selection that names no generation, or whose checkpoint did not cover it, answers without a hold |
| `held_repack_executes_only_covered` | whatever the held step executes is covered by the horizon (fail closed) |
| `selected_covered_executes_under_moved_root` | a generation covered at selection executes under any later root and horizon |
| `held_repack_relocates_current_live_set` | under a moved root the held step relocates the current root's live records |
| `mutant_master_scans_under_hold`, `mutant_master_checkpoints_under_hold` | master's hold contains the scan, and the checkpoint for an uncovered generation |
| `mutant_stale_scan_relocates_a_dead_record` | reusing the selection's scan under a moved root relocates a record no root routes |
| `vector_*` | decided slices: covered, uncovered and idle selections |

## Conformance

`a_commit_installs_while_a_repack_slice_covers_its_generation` pauses the
covering checkpoint's backlog writeback inside a real `after_checkpoint` and
requires a commit to install meanwhile. On master the commit waits at writer
admission until the slice ends. The court then reopens after an unclean drop
and requires every acknowledged commit back.
`a_selected_generation_repacked_before_its_hold_refuses_and_keeps_every_record`
vacates the selected generation with a competing pass before the held repack:
the held repack refuses with nothing moved. `a_stopped_request_neither_selects_nor_repacks_and_moves_no_record`
checks that cancellation stops both phases before any effect.
