# Generation-ordered record identities

`GenerationOrderedRecordIdentity.lean` models how a commit allocates record
identities (`worth-store/src/physical_runtime/record_serving/identity.rs`)
and how the record routing tree absorbs them
(`record_serving/access/manifest_routing/planner*`).

A record identity is `(allocation_epoch: [u8; 16], ordinal: u64)` with the
derived lexicographic order, and the record routing tree is keyed by it. On
master `allocate_candidate_record_identities` filled the whole epoch from
`getrandom`, so each batch landed at a uniformly random position of the tree.
That cost two things on every commit chain:

* The copy-on-write rewrite re-chunks a touched leaf by capacity, so a middle
  insert into a full leaf leaves a one-entry leaf behind. Once enough such
  leaves accumulate the root sits above
  `required_tree_level(record_count, capacity)`, the packed-height check in
  `incremental_when_packed` fails, and the commit rebuilds the whole tree
  (`rebuild_for_successor_capacity`): 13 to 14 full rebuilds per 1,000
  commits in the file-growth probe.
* A WAL-first commit appending to the tail page re-places every record on it.
  Those records' identities were random, so one page's records were spread
  over unrelated leaves and each commit rewrote paths to all of them.

The epoch is now `successor_generation.to_be_bytes() ++ 8 getrandom bytes`,
with `successor_generation = current_root.generation() + 1` checked (overflow
is `RecordIdentityExhausted`). The planning root advances one generation per
committed WAL-first delta (`select_committed`) and survives reopen, so a
commit's records sort after every record of every earlier generation. Batches
planned against the same root (members of one group) share the prefix and
differ in the random half, which the existing `manifest.locate` collision
check still guards. The on-disk identity layout is unchanged.

## Run

```
python tools/lean/run_lean.py check specs/lean/generation_ordered_record_identity/GenerationOrderedRecordIdentity.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib record_serving::identity
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-court-store-replication-physical-blob-journeys --test worth_store_court_store_replication_physical_blob_journeys -- identity_process
```

## Theorems

| Theorem | Property |
|---|---|
| `epoch_strict_mono`, `identity_strict_mono`, `be_strict_mono` | a smaller generation gives a strictly smaller epoch and identity, whatever the random suffixes and ordinals |
| `epoch_ne_zero` | a generation `>= 1` never gives the all-zero epoch `PersistedRecordIdentity::new` refuses |
| `successor_eq_none_iff`, `successor_pos` | the successor generation fails closed exactly at `u64::MAX` and is otherwise positive and larger |
| `rewrite_append` | the planner's rewrite (merge, capacity chunks, `partition_point` routing, splice) of a right-packed subtree with keys above all of its keys yields full trees and one right-packed last tree with its keys followed by the new ones |
| `raise_packed` | the root loop turns such a list into one right-packed root |
| `count_complete`, `count_packed`, `count_root_lower`, `requiredLevel_eq`, `root_level_is_required` | a right-packed root's level is `required_tree_level` of its record count |
| `commit_keeps_packed_height`, `first_commit_is_packed` | every append-only commit keeps the incremental plan: no full rebuild, for any capacity `>= 2` and any record count |
| `packed_leaves`, `mem_leaf_at`, `window_leaf_span`, `newest_keys_leaf_span` | the leaves of a right-packed tree are capacity-sized runs of its keys, so the newest `k` keys lie in at most `ceil(k / c) + 1` leaves, independent of the record count |
| `vector_generation_*`, `vector_successor_max`, `vector_epoch_255_before_256` | the byte vectors asserted by `identity.rs` tests |
| `vector_ordered_commits_never_rebuild`, `vector_ordered_batches_never_rebuild` | 40 single-key commits (capacity 4) and 12 three-key commits (capacity 2) in key order never rebuild |
| `mutant_scattered_commits_rebuild` | the same 40 keys in a scattered order (as random epochs place them) rebuild 11 times |
| `mutant_random_position_insert_raises_root` | one key inserted between routed keys leaves the root above `required_tree_level` |
| `mutant_little_endian_prefix_breaks_order` | a little-endian generation prefix orders generation 256 before 255 |
| `mutant_zero_generation_breaks_nonzero` | using the current generation (zero for a fresh root) with an all-zero suffix gives the refused all-zero epoch |

The model keys records by `Nat` and drops placements, which do not affect the
tree shape. Drops are not modelled: the claim covers appends and route updates
of existing keys. The model's rewrite and root loop carry fuel so the kernel
can evaluate the vectors; the theorems hold for any fuel above the tree level.

## Measured

Home PC (Ryzen 7 9700X, Windows 11, NVMe), base `27c3885fc7`. Structural
counts are deterministic. Latency figures are noisy because another build
shared the machine.

A temporary file-growth probe in `wal_first_commits` (debug; 1,000 WAL-first
commits, a committed-backlog publication every 25; temporary planner
counters, since removed):

| | base | change |
|---|---|---|
| 96 B inline: full-tree rebuilds | 14 | 0 |
| 96 B inline: routing blocks per incremental plan (mean / last 100 / max) | 12.7 / 10.6 / 35 | 2.7 / 2.2 / 4 |
| 96 B inline: files created per publication (median / max) | 37 / 81 | 8 / 10 |
| 12,000 B extents: full-tree rebuilds | 14 | 0 |
| 12,000 B extents: routing blocks per incremental plan (mean / max) | 2.8 / 4 | 2.0 / 3 |
| 12,000 B extents: files created per publication (median / max) | 32.5 / 43 | 5 / 6 |

The `--release` `worth_sqlite_parity_probe` workload `single_row_update`
(1,000 rows, `normal`, warmup 50, 2,000 measured commits), two runs per build:

| | base | change |
|---|---|---|
| files created per run | 5,217 / 5,244 | 1,865 / 1,837 |
| chain publications creating 10 or more files: count, files each | 49, 58 to 159 | 40, 14 to 39, plus one ~610 |
| routing-block files left on disk | 5,289 | 762 |
| p50 / p95 | 4.12 / 5.54 ms, 4.09 / 5.54 ms | 5.16 / 6.97 ms, 3.89 / 11.31 ms |
| p99 / max | 925 ms / 2.59 s, 911 ms / 2.78 s | 807 ms / 5.37 s, 868 ms / 10.47 s |
| mean | 26.1 / 25.9 ms | 24.0 / 32.6 ms |

Chain publications create far fewer files, but they still take about 850 ms,
so file count is not what makes a foreground chain publication slow in the
full stack. With the change, each run also has one foreground operation that
creates about 610 files with about 133 replacements and 300 directory syncs,
and it is that run's maximum. A temporary trace showed it is not a chain
publication: every chain writes exactly one root. Its owner is not yet
identified. Final state checksums are identical (`022d81745f60d7fa`).

The Rust tests kill the same mutants: a little-endian prefix fails
`a_later_generation_orders_after_every_earlier_identity`, dropping the `+ 1`
fails `the_successor_generation_is_positive_and_fails_closed_at_u64_max`, and
master's all-random epoch fails the court test
`generation_ordered_identities_append_one_routing_path_per_publication_across_reopen`.
