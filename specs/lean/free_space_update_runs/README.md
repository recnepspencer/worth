# Free-space leaf merge by one sorted run

`FreeSpaceUpdateRuns.lean` models how the free-space successor rewrite merges
one free-space leaf with its share of the commit's updates
(`worth-store/src/physical_runtime/record_serving/planning/free_space_routing/successor/update_runs.rs`).

On master `rewrite_inner` copied the commit's update map into a `BTreeMap` per
child at every level, `apply_updates` collected each touched leaf into a
`BTreeMap`, applied the leaf's updates one key at a time (an insert counted
when `insert` returned `None`, a removal when `remove` returned `Some`) and
collected the map back into a vector.

Now the request's update map is read once into a sorted run
(`sorted_updates`). Each child borrows its contiguous slice of it
(`assign_updates`, the split of `specs/lean/contiguous_update_runs`, counted
on the discovery counter exactly as before, a decreasing child index refused
as `Damaged`). `merge_leaf` walks the decoded leaf and its slice together:
it pushes the entries below each update's key, takes the entry at the key,
pushes an available update (an insert when no entry was taken) or drops the
key (a removal when one was), then pushes the untouched rest. An unsplit leaf
moves into its block; a split leaf copies its chunks as before.

## Run

```
python tools/lean/run_lean.py check specs/lean/free_space_update_runs/FreeSpaceUpdateRuns.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib free_space_routing
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `takeEntry_spec` | on a strictly increasing leaf the `next_if` loops split it into the entries below the key, the key's own entry (its lookup) and the strictly increasing rest above it |
| `fold_spec` | the master's map fold over distinct keys is, key for key, the update where there is one and the starting entry elsewhere, with its insert and removal counts in closed form |
| `mergeLeaf_spec` | on a strictly increasing leaf and updates the merged leaf is strictly increasing, its lookup is `applied` and its counts are `inserted` and `removed` |
| `mergeLeaf_eq_fold` | the merge's lookup and counts are the map fold's from the leaf, and with `sorted_ext` it is the only strictly increasing list with that lookup: the oracle's collected map |
| `mutant_unconditional_insert_overcounts` | counting every available update as an insert overcounts a replacement |
| `mutant_skip_equal_keeps_exhausted_entry` | an exhausted update that does not take the entry at its key keeps it |
| `vector_replace_insert_exhaust` | an insert, a replacement, an absent and a present exhaustion on one leaf |

## Rust courts

`successor/update_runs/tests.rs`:

- `the_one_pass_merge_is_the_map_merge_for_every_small_world`: every leaf
  over five segments under every available, exhausted or untouched choice;
  entries and counts equal the map merge.
- `runs_equal_the_map_assignment_and_its_comparisons_for_every_small_world`:
  three branch layouts under every subset of thirteen keys; runs and counted
  comparisons equal the per-key map assignment.
- `every_child_borrows_its_run_at_one_and_ten_times_the_keys`.
- `a_key_moving_left_or_a_run_without_children_is_damage`.

The existing `successor` courts (splits, repacks, height changes, streaming
repack cost) run unchanged on the new merge.

## Measured

The same probe as `specs/lean/sole_member_projection` (14 alternating pairs):
the free-space projection fell from 9 to 7 allocations and from 2,232 to
1,296 bytes per commit at both widths, and its p50 from 2.55 to 2.30 µs at
r=1 and from 3.85 to 3.50 µs at r=10 (10 and 9 of 14 pairs).
