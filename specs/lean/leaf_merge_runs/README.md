# Routing-leaf merge by untouched runs

`LeafMergeRuns.lean` models how a copy-on-write routing rewrite merges one
routing leaf with its share of the commit's sorted updates and drops
(`worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/leaf_updates.rs`).

On master `merge_leaf` advanced one record at a time through the leaf, the
updates and the drops, taking the minimum of the three heads at every step, so
every untouched entry cost three peeks, a minimum and a push. A commit touches
a small window at the right edge of a leaf (the newest records and the records
a tail-page copy-forward re-places), so most of a leaf is untouched.

Now the merge is driven by the updates and drops. `RunMerge::take_entry`
copies every entry below the next update or drop with one
`extend_from_slice`, then takes the entry for that record itself, if the leaf
has one. An update then replaces or inserts its route unless the next drop
names the same record, and the trailing drops and the untouched rest finish
the leaf.

## Run

```
python tools/lean/run_lean.py check specs/lean/leaf_merge_runs/LeafMergeRuns.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib leaf_updates
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `takeEntry_spec` | on a strictly increasing leaf, `take_entry` splits it into the run below the record, the record's own entry (its lookup) and the strictly increasing rest above it |
| `runMerge_spec` | on strictly increasing entries, updates and drops the merged leaf is strictly increasing, its lookup is the map merge (`applied`), and the insert and removal counters are the map merge's |
| `runMerge_eq_map_merge` | with `sorted_ext`, the merged leaf equals any strictly increasing list with the map-merge lookup, entry for entry: the court oracle `map_merge` |
| `mutant_inclusive_run_keeps_replaced_route` | copying the run up to and including the record keeps the replaced route beside its update: not strictly increasing, stale lookup |
| `mutant_push_before_drop_keeps_dropped_route` | pushing an update before consulting the drop at its record keeps a dropped route |
| `vector_replace_insert_drop` | a replace, an insert, a present and an absent drop on one leaf |

The Rust court
`one_pass_merge_equals_the_map_merge_for_every_leaf_over_five_records`
compares `merge_leaf` with `map_merge` on every leaf, update set and drop set
over five records, counters included.

The same rewrite moves an unsplit branch level into its block instead of
cloning it, as leaves already did (`level_blocks`), and reuses one coordinate
scratch for every leaf's uniqueness check.
`specs/lean/generation_ordered_record_identity` proves `level_blocks` writes
exactly the `chunks` it models (`levelBlocks_eq_chunks`).

## Measured

A temporary `--release` commit probe (WAL-first `CheckpointSync`, 200 warmup
and 2,000 measured commits, stage spans and a counting allocator; removed
after measuring), 12 alternating base/change pairs, medians of the per-run
p50:

| | r=1 base | r=1 change | r=10 base | r=10 change |
|---|---|---|---|---|
| `plan_manifest_updates` p50 | 15.05 µs | 12.95 µs | 18.60 µs | 16.45 µs |
| `plan_manifest_updates` allocations / bytes | 22.0 / 34.97 KB | 18.55 / 30.73 KB | 31.0 / 47.15 KB | 26.5 / 40.30 KB |
| `merge_leaf` p50 per leaf | 1.50 µs | 0.60 µs | 1.50 µs | 0.70 µs |
| commit allocations / bytes | 425.7 / 373.4 KB | 422.5 / 369.2 KB | 594.8 / 456.5 KB | 590.6 / 449.8 KB |

Whole-commit p50 moved by less than run-to-run noise (224.7 to 220.2 µs at
r=1, 258.3 to 257.5 µs at r=10).
