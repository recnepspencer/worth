# Cached WAL append handle and reused mutation workers

`WalAppendHandle.lean` models two Store hot-path changes:

- The media owner keeps the open handle of the artifact last appended
  (`worth-store-physical-backend/src/filesystem_media/artifact_tree/append_handle.rs`).
  A warm append or sync of the active WAL segment skips the directory open,
  the file open, the handle duplication and the identity query it used to
  pay on every commit. Only a completed append caches a handle: a sync of the
  cached artifact uses it, a sync of any other artifact opens its own and
  leaves the cache alone, so checkpoint synchronization never closes the
  segment's handle. A mutation admitted with paths closes the handle before
  its effect only when one of its paths is related to the cached artifact
  (the same key, or a key naming a directory above the other); mutations
  admitted without paths, lost ownership, a failed append or sync, and close
  always close it. Nothing is cached while a fault schedule is installed.
  Rust's `keys_related` over-approximates the model's `related`: ASCII case
  is ignored and any key holding a non-ASCII byte or `~` (a possible 8.3 short
  name) is related to every key.
- Managed Store mutations run on reused workers
  (`worth-store/src/physical_runtime/durability/lifecycle/managed_work/worker_pool.rs`).
  A finished worker parks; the next mutation goes to a parked worker, or to a
  new one only when none is free, so no mutation waits behind another. At
  most four workers stay parked and `stop_and_drain` joins every worker.

## Run

```
python tools/lean/run_lean.py check specs/lean/wal_append_handle/WalAppendHandle.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `stepC_inv` | the slot holds only the file its path names now |
| `run_equiv`, `cold_run_equiv` | cached and open-per-append runs write the same bytes to the same file identities at the same offsets and leave the same filesystem |
| `append_targets_current_file` | every cached write goes to the file its path currently names: no stale handle is written |
| `effect_frame` | a remove, rename, truncate or create leaves the name of every path unrelated to all its paths unchanged |
| `mutation_sees_no_open_handle`, `related_mutation_empties_slot`, `unscoped_ops_empty_slot` | every effect reaches the filesystem with no handle open on a path related to one it names; mutations without paths, I/O errors and close reach it with nothing open |
| `unrelated_path_preserves_handle`, `unrelated_mutation_keeps_append_warm` | a mutation of unrelated paths keeps the handle, and the next append of the cached path opens nothing |
| `sync_keeps_handle` | a sync of any artifact leaves the cache as it was |
| `failed_append_closes_taken_handle` | a denied or indeterminate append closes the handle it took |
| `warm_append_cost`, `warm_run_cost`, `cold_then_warm_cost` | a warm append costs 0 directory opens, 0 file opens, 0 duplications; one cold append then any warm sequential appends cost one of each |
| `vectorTrace_opens`, `vectorTrace_slot`, `vectorTrace_writes` | decided trace replayed by the Rust court `append_handle_reproduces_the_lean_model_vectors` |
| `dispatch_inv`, `pickup_inv`, `finish_inv`, `stop_inv`, `queued_has_worker` | `parked = free + queued`: a queued mutation always has a parked worker, so none waits behind a running one |
| `finish_bounded` | at most `maxParked` (4) workers stay parked |
| `warm_mutation_spawns_nothing`, `warm_mutations_spawn_nothing` | a warm pool runs any number of sequential mutations with 0 thread spawns |
| `stopped_pool_drains` | after stop no worker is parked or running, so joining every worker returns |

The Rust courts `filesystem_media::tests::artifact_append_handle` and
`managed_work::worker_pool_tests` check the same properties on the real
owner and pool.
