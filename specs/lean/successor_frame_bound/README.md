# WAL-first successor frame bound: a shared rightmost path, a charged repack

`SuccessorFrameBound.lean` proves that `successor_frames::bound`
(`worth-store` `record_serving/publication/director/managed_mutation/wal_first/successor_frames.rs`)
never under-charges the dirty frames the copy-on-write planner stages for one
WAL-first successor root, and that it charges the canonical repack of the
record routing or free-space tree whenever the planner can perform one.

On `8db7f1e529` the bound charged `2 · level` blocks for every routed key and,
unconditionally, a fully packed copy of both trees. A checkpoint compaction
batch of ~650 records past the routing tree's last key was charged
1,583–3,173 frames against the 1,024-frame dirty ceiling, so
`wal_first_planned_admission` published the backlog and then fell back to
per-commit publication (1.1–2.5 s commits in instrumented `--release`
2,000-commit `single_row_update` runs: the run's `max`).

## The bound

* Keys past a tree's last key all descend its rightmost path, because each
  reference is derived from the block it names (a branch's last key is its
  last child's last key) and assignment sends a key to the first child whose
  last key is not below it, else the last child. They share one path, which
  splits into `ceil(tail / capacity)` blocks per level (`path_rewrite`).
* Any other key, drop or removal may touch its own path and add one block per
  level; a touched block of at most `capacity` entries gains at most one
  block per such key (`extras_split`).
* The root level is chunked into blocks with packed branch levels above them.
  The root is charged even when no key reaches it (the old bound charged 0).
* The routing and free-space trees publish only the canonical height
  `required_tree_level`; otherwise the planner repacks the whole tree. The
  repack is charged unless it is impossible: a leaf root is always packed; a
  tree that may shrink (drops, exhausted free ranges) is always charged; a
  root that cannot overflow keeps its height; an overflowing root keeps the
  canonical height when its highest reachable height equals the least
  canonical height of its entries (`keeps_canonical_sound`).
* Admission first charges an unread routing root as full. Only when that does
  not fit and the repack was charged does it read the routing root's fan-out
  (`routing_fanout.rs`) and recharge. A failed read keeps the full charge.
* A manifest capacity change charges `u64::MAX`: it never commits WAL-first.

## Theorems

| Theorem | Statement |
|---|---|
| `charge_covers_staged` | For every rewrite the planner may make (`RewriteAdmitted`, `SuccessorHeights`), the frames it stages, incremental or repacked, are at most `canonicalTreeFrames`, and a repack implies the repack was charged. |
| `empty_successor_covered` | An emptied tree's incremental writes are covered. |
| `incremental_covered` | The incremental blocks below and at the root fit `pathRewrite.frames`; the root receives at most its charged entries. |
| `keeps_canonical_sound` | When `rewrite_keeps_canonical_height` holds, the incremental successor is at its canonical height. |
| `levels_written`, `level_written`, `extras_split` | Per-level write accounting for touched paths and the shared tail. |
| `bound_covers_successor`, `capacity_change_never_admitted` | The whole successor sum covers each tree; a capacity change is never admitted. |
| `levelsAbove_le_iff`, `requiredLevel_mono`, `packedFrames_mono`, … | Height and packing arithmetic of the Rust loops. |
| `vector_*` | The Rust unit-test vectors, evaluated by the kernel. |
| `mutant_*` | Each mutant (unread root as empty, no repack charge, a forced height accepted when merely reachable, the tail charged as one unsplit path, an untouched root charged 0, drops ignored) is refuted by an admitted rewrite that stages more frames than the mutant charges, while production covers it. |

46 theorems, no `sorry`, no `native_decide`.

The Rust unit test
`the_bound_covers_every_modelled_rewrite_and_charges_every_repack` runs the
same property against an executable model of the planner over 3,000
generated trees (capacities 2–5, middle inserts, tail keys, drops).

## Measured

### Post-`#932`/`#943`/`#952`/`#956`/`#959`/`#967` (with decoupled background backlog drain)

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, 8 alternating runs on `cff8f5fb2b` (post-`#959` `OwedBackgroundTurn`
fix, paired with `#967` decoupled backlog drain vs `master` baseline; raw logs
in `C:\forge_workspace\bench-wfdue\pairs-s2-combo.jsonl`):

| | p50 | p95 | p99 | max | mean | full syncs | dir syncs | files | replacements | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| master (`cff8f5fb2b`) | 6.38 ms | 11.82 ms | 58.43 ms | 314.1 ms | 8.65 ms | 3,334 | 190 | 1,229 | 172 | 0/8 |
| `#967` drainer alone | 6.50 ms | 10.38 ms | 44.40 ms (7/7) | 209.6 ms | 7.74 ms | 3,417 | 208 | 1,300 | 193 | 1/8 |
| `#967` drainer + this bound | **5.99 ms** | **9.89 ms** (6/8) | **33.69 ms (8/8)** | **222.7 ms** (6/8) | **7.27 ms** (7/8) | **3,305** (6/8) | **181** (7/8) | **1,196** (6/8) | **166** (6/8) | **0/8** |

With `#967` eliminating `WFDUE` (`7–8/run → 0/run`), this bound cuts `p99` by
`-42.3%` vs `master` (`8/8` pairs) and `-24.1%` beyond `#967` alone, while
improving `p95` (`6/8`), `max` (`6/8`), `mean` (`7/8`), and sync/file/replacement
counts (`6/8–7/8`) with `0/8` failures.

### Historical pre-`#932`/`#943`/`#952`/`#956`/`#959`/`#967` baseline (`8db7f1e529`)

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, 10 alternating base (`8db7f1e529`) / after pairs. Both binaries
carry the same disabled, environment-gated profiling hooks. Medians:

| | p50 | p95 | p99 | max | mean | full syncs | footprint |
|---|---|---|---|---|---|---|---|
| base | 6.14 ms | 9.45 ms | 135.9 ms | 495 ms | 10.56 ms | 4,213 | 207.0 MB |
| after | 6.85 ms | 12.79 ms | 154.1 ms | 842 ms | 12.03 ms | 4,247 | 205.8 MB |

Instrumented runs (2 per side) show 15–17 false `planned_no_fit` stalls per
base run but 3–5 per after run. The remaining ones are commits whose data
frames alone exceed the headroom, or batches of about 400–500 frames meeting
a dirty headroom stuck near 410 of 1,024 frames while the committed backlog
is already empty: about 600 frames are held outside the backlog.

The end-to-end tail did not improve, and the medians above are worse, at
very high run-to-run variance (after max 404 ms–6.8 s; one extra base run
aborted at commit 897, inside its `planned_no_fit` burst, with
`RelationalDurabilityUnresolved`). The large stalls on both sides are:
* repack-checkpoint maintenance bursts of commits that are not WAL-first
  (up to 4.6 s);
* fenced background publications;
* backlog-due publications of a 2–2.4 MB committed chain (up to 2.1 s).

None of those is the successor bound.

## Run

```
python tools/lean/run_lean.py check specs/lean/successor_frame_bound/SuccessorFrameBound.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.
