# Contiguous update runs in the routing rewrite

`ContiguousUpdateRuns.lean` models how the copy-on-write rewrite of the record
routing tree hands each child of a branch its share of the commit's updates
and drops
(`worth-store/src/physical_runtime/record_serving/access/manifest_routing/planner/`).

On master `assign_updates` built a `BTreeMap` of placements and a `BTreeSet` of
drops per child, copying every record once per level it descended, and
`rewrite` read each touched block into an owned decoded copy. In the
`--release` commit probe this was about 3.5 µs per commit at one record and
8 µs at ten.

Now `rewrite_root` borrows the commit's sorted placement map and drop set once
as two vectors of references. Every level slices them: `assign_updates` takes
each record's child index (the clamped partition point over the children's
last keys, counted on the discovery counter exactly as before), counts the
run length of each child (`run_lengths`) and splits the slices with
`split_at`. `merge_leaf` merges the decoded leaf with its two runs in one
pass, and `write_leaves` moves an unsplit leaf's entries into its block
instead of copying them.

The child index of a strictly increasing run of records never decreases for
any list of last keys (`childOf_mono`), because the predicate `last < record`
only gains on later records. The runs are then exactly the map assignment
(`runs_eq_byMap`, `assignment_eq`). `run_lengths` still refuses an index that
decreases (`decrease_refused`) as `Damaged`: the admitted tree cannot show it,
and it guards against a split that would silently mis-assign.

## Run

```
python tools/lean/run_lean.py check specs/lean/contiguous_update_runs/ContiguousUpdateRuns.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib assignment
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `partitionPoint_mono`, `childOf_mono` | a later record never belongs to an earlier child, for every list of last keys |
| `runs_eq_byMap` | on a run along which the child index never decreases, the counted split equals the per-child filter, child for child |
| `check_passes` | the decrease check passes on every such run |
| `assignment_eq` | for strictly increasing records under any last keys, the check passes and the runs are the map assignment |
| `decrease_refused` | a child index that moves left is refused |
| `copy_saving` | the map assignment copies every update and drop; the runs copy none |

## Rust courts

`planner/assignment_tests.rs`:

- `runs_equal_the_map_assignment_and_its_comparisons_for_every_small_world`:
  three branch layouts, every update subset and a stride of drop subsets; the
  runs equal a map-assignment oracle, discovery counter included.
- `every_child_borrows_its_run_from_the_commit_at_one_and_ten_times_the_records`:
  every child's run points into the commit's slices, at 1× and 10× the
  records per child.
- `a_child_index_moving_left_is_damage_not_a_misassignment`: `run_lengths`
  counts a monotone index list and refuses a decreasing one.

`planner/leaf_updates/tests.rs` keeps the merge courts on the run inputs.

The free-space successor rewrite
(`planning/free_space_routing/successor/update_runs.rs`) splits its sorted run
of free-space updates by the same `assign_updates`; its court
`runs_equal_the_map_assignment_and_its_comparisons_for_every_small_world`
covers three layouts under every subset of thirteen keys, and its leaf merge
is `specs/lean/free_space_update_runs`.
