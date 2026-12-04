# Candidate admission reads the eviction order's totals

`EvictionReplacementWindow.lean` models the buffer pool's candidate
replacement window (`worth-store-buffer-pool/src/physical_residency/pool/`).
Candidate admission charges the resident frames the selector cannot evict:
`fixed = resident - evictable`. Every WAL-first commit admits two candidate
publications (its data frames and its root's manifests). On master
(`217dfeb0cd`) each admission recounted `evictable` by walking every
frame-table slot and testing its eligibility. Clean frames of superseded roots
stay resident until the frame cap (4,096 by default), so the walk grew with
the commit history.

Now the eviction order (`EvictionOrder`, the selector's list of exactly the
eligible frames) carries its bytes and frame count. Linking a frame adds them,
unlinking a linked frame removes them, and unlinking a frame that is not
linked changes nothing. Admission reads the totals. The recount survives only
as `evictable_by_scan`, which debug builds assert against at every candidate
admission. Every Store test therefore cross-checks the order's membership.

## Run

```
python tools/lean/run_lean.py check specs/lean/eviction_replacement_window/EvictionReplacementWindow.lean
python specs/proof_mirror_check.py
cargo test -p worth-store-buffer-pool --lib replacement_window
```

Expected: `Lean kernel audit PASSED`, no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`. The mirror check should report
zero changed ranges.

## Theorems

| Theorem | Property |
|---|---|
| `run_totals_eq_scan` | from an empty order, every sequence of links and unlinks keeps the totals equal to a recount of the members |
| `fixed_bytes_eq_scan`, `admission_eq_scan` | candidate admission decides exactly as with the recount |
| `relink_refused`, `detach_unlinked_keeps` | relinking a linked frame fails closed; unlinking an unlinked frame changes nothing |
| `detach_never_underflows` | a linked frame's bytes never exceed the totals |
| `window_steps_constant`, `scan_steps_grow`, `link_unlink_steps_constant` | admission reads the window in one step whatever the table size; the recount takes one step per slot |
| `scan_table_val` | the table recount over eligible slots is the order's recount |
| `vector_replay_*` | decided totals replayed on a real pool by `replacement_window_reproduces_the_lean_model_vectors` |
| `mutant_unchecked_detach_is_caught` | subtracting before the linkage check drifts. `pinning_an_unlinked_dirty_frame_leaves_the_window_unchanged` kills this mutant in Rust |
| `mutant_append_without_bytes_is_caught` | counting the frame but not its bytes drifts |

## Measured

The benchmark was the `--release` `worth_sqlite_parity_probe` workload
`single_row_update` (1,000 rows, `normal`, background upkeep) on the Home PC
(8C/16T, Windows 11). Each build ran 3 times for 1,200 commits, alternating
base and change. The figures are medians of per-run 200-commit window medians,
taken with temporary stage timers that have since been removed.

| | Commits 1–200 | 201–400 | 401–600 | 601–800 | 801–1000 | 1001–1200 |
|---|---|---|---|---|---|---|
| replacement-window recount, base (µs/commit) | 11.7 | 13.6 | 16.8 | 17.8 | 20.5 | 21.9 |
| replacement-window read, change (µs/commit) | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.1 |
| `stage_root_candidate`, base → change (µs) | 35 → 30 | 45 → 43 | 54 → 46 | 60 → 49 | 67 → 54 | 76 → 64 |
| `stage_wal_durable_data`, base → change (µs) | 54 → 44 | 53 → 45 | 54 → 44 | 56 → 43 | 58 → 43 | 58 → 44 |

Resident frames reached 3,834 of 4,096 by commit 1,200. A larger frame cap
would have let the recount keep growing. Allocations per commit were
unchanged (3,648–3,651).
