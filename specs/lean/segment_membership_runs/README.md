# Segment-membership updates as one sorted run

`SegmentMembershipRuns.lean` models how a commit's page-membership updates
reach the copy-on-write segment-membership tree
(`worth-store/src/physical_runtime/record_serving/access/segment_membership/`,
`update_planning.rs` and `update_planning/update_runs.rs`).

On master `plan_segment_membership_updates` chained the placement planner's
sorted update map and removal set into a new `BTreeMap`. Then
`assign_updates` copied every key into a map per child at every branch level,
and `merge_leaf` collected the leaf into a map, applied the updates and
collected it back.

Now `sorted_page_updates` merges the map and set once into one strictly
increasing vector, refusing a page both set and removed as master did. Every
branch level hands each child a borrowed slice of it: the same clamped
partition point and counted comparisons, with a decreasing child index
refused as damage. This is the discipline of the routing rewrite,
`specs/lean/contiguous_update_runs`, whose `runs` model now also pins this
`assign_updates`. `merge_leaf` merges the leaf and its slice in one pass, and
an unsplit leaf moves its entries into its block.

## Run

```
python tools/lean/run_lean.py check specs/lean/segment_membership_runs/SegmentMembershipRuns.lean
python tools/lean/run_lean.py check specs/lean/contiguous_update_runs/ContiguousUpdateRuns.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib update_runs
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `sortedRun_spec` | the merged run refuses exactly when a page is both set and removed; otherwise it is strictly increasing with the chained map's lookup |
| `merge_spec` | the one-pass merge refuses exactly when it removes a page the leaf lacks (master's `remove(..).ok_or(Damaged)`); otherwise it is strictly increasing with master's map-merge lookup (`applied`) |
| `sorted_ext` | strictly increasing keyed lists with the same lookup are equal, so both results are master's, entry for entry |
| `merge_above`, `sortedRun_above` | neither merge introduces a key below its inputs' |
| `vector_merge`, `vector_sorted_run` | the shapes of `update_runs/tests.rs` |
| `mutant_lenient_removal_is_caught` | a merge that drops an absent removal silently accepts what master refused |
| `ContiguousUpdateRuns.assignment_eq` | each child's slice is the per-key map assignment, and the decrease check passes on every admitted branch |

## Rust courts

`update_planning/update_runs/tests.rs`: the sorted run against the chained map
in every world of four keys (4^6), the merge against the map merge for 32 leaves
under 3^5 update choices, the runs and their comparison counts against a
per-key map assignment for three branch layouts and every subset of 13
keys, borrowing from the one run at 1× and 10× the records, and the damage
cases.

## Measured

`--release` commit probe (`commit_probe`, 64-byte records, 2,000 commits, 10
alternating pairs, medians), `plan_segment_membership`:

| records | µs | allocations | bytes |
|---|---|---|---|
| 1 | 3.04 → 1.88 | 11.0 → 6.2 | 4,909 → 1,727 |
| 10 | 6.45 → 3.87 | 19.3 → 6.5 | 33,859 → 12,210 |
