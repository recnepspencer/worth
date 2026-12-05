# Range write handle: extent writes reuse the arena they wrote last

`RangeWriteHandle.lean` models the filesystem owner's range write slot beside
its WAL append slot (`artifact_tree/range_write/handle_reuse.rs`,
`artifact_tree/read_handle.rs::ArtifactHandleCaches`,
`media_owner.rs::begin_artifact_range_write_mutation`) and the executor's memo
of extent arenas on media (`instance/executor/arena_presence.rs`,
`executor/publication.rs::writes_existing_allocated_range`).

Every frame a publication writes into a freshly allocated extent went through
two opens of its arena file: the executor's `file_exists` probe (directory
open + file open) and the range write's own open (directory open + file open,
handle duplication, identity query). On a filesystem that inspects a file
again after it was written, each open of a just-written file waits for that
inspection: 3–4.7 ms per open on the measured Windows host against
0.004–0.02 ms for a write through a held handle. A checkpoint or backlog
publication writes hundreds of frames into a few arenas, so those opens were
most of its write time and of the 2,000-commit tail.

Now the executor probes each arena once and remembers it until it removes the
arena or a range write into it is denied, and the owner keeps the handle the
last completed range write used, with the append slot's lifecycle.

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, alternating base (`3edd758537`) / after pairs, medians of
completed runs:

| | p50 | p95 | p99 | max | mean | full syncs | dir syncs | files | footprint |
|---|---|---|---|---|---|---|---|---|---|
| base | 5.42 ms | 7.88 ms | 721.2 ms | 5,321 ms | 32.23 ms | 5,717 | 844 | 3,500 | 205.8 MB |
| after | 5.35 ms | 7.27 ms | 295.2 ms | 770 ms | 16.15 ms | 5,623 | 820 | 3,417 | 205.1 MB |

5 pairs, 0 crashes, measured on a host shared with other builds. p99, max
and mean improve in every pair; p50 and p95 in 4 of 5. Full syncs and files
created are bimodal in both arms (about 4,300 or 5,800 syncs per run),
independent of this change: it removes opens, not syncs.

## Run

```
python tools/lean/run_lean.py check specs/lean/range_write_handle/RangeWriteHandle.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `stepC_inv` | both slots only ever hold the file their path names now |
| `run_equiv`, `cold_run_equiv`, `step_equiv` | cached and open-per-write runs write the same bytes to the same file identities at the same offsets and leave the same filesystem |
| `range_write_targets_current_file` | a range write lands in the file its path names at that step |
| `mutation_sees_no_open_handle`, `related_mutation_empties_range_slot`, `unscoped_ops_empty_slots` | every remove, rename, truncate or create reaches the filesystem with no handle of either slot open on a related path; a mutation without paths, lost ownership and close close both |
| `range_write_closes_related_append`, `range_write_keeps_unrelated_append`, `append_keeps_range_slot` | a range write closes a related append handle and keeps an unrelated one; an append keeps the range handle |
| `failed_range_write_closes_taken_handle` | a denied range write keeps nothing it took |
| `warm_range_cost`, `warm_run_cost`, `cold_then_warm_cost` | a warm range write opens nothing; one cold range write then any number of warm arena range writes open the artifact once |
| `pstep_inv` | while every arena removal goes through the executor, every remembered arena is on media |
| `classify_equiv` | then the memo answers exactly as probing every time |
| `remembered_arena_skips_probe`, `present_arena_remembered` | a probe runs at most once per arena between its removals |
| `stale_write_lands_nowhere`, `stale_write_forgets` | an arena removed behind the executor's back is never written through the memo, and the denied write makes the next classification probe again |

The Rust courts `artifact_range_write_handle` (backend) and
`an_arena_seen_on_media_is_probed_once_until_its_removal` (executor) replay
these properties against the real filesystem owner.
