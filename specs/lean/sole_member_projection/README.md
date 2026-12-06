# Sole-member settled-root admission

`SoleMemberProjection.lean` models how the root publication admits a group of
one settled member
(`worth-store/src/physical_runtime/record_serving/planning/settled_root_projection/validation/sole_member.rs`).

Every WAL-first commit stages its root as a group of one member. On master
that member went through the group admission (`validate_members`): a
`BTreeSet` of its records, of its payload ranges, of its placements, of its
drops and of its segment pages, then a probe of every drop against the
placements. About 11 allocations and 3 µs per commit, all to compare the
member with itself.

Now `validate` sends a group of one to `validate_sole_member`. The member is
the group's first, so the source-root, policy and capacity-transition checks
compare it with itself; every `saw_*` flag starts clear; its budget is
`0 + x`. Its placements, drops, segment updates and removals are keyed maps and
sets, so none repeats a key by itself. What remains are its own relations, in
the group's order:

1. its records are distinct: one comparison per neighbour on a strictly
   increasing batch, the group's set insertion otherwise;
2. its payload ranges neither repeat nor overlap: the same
   `insert_payload_range` over a fresh set;
3. no page is both updated and removed: one merge walk over the two sorted
   key runs;
4. no record is both dropped and placed: one merge walk.

Groups of two or more members keep `validate_members` unchanged.

## Run

```
python tools/lean/run_lean.py check specs/lean/sole_member_projection/SoleMemberProjection.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib sole_member
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `insertAll_spec`, `insertAll_nil` | the group's set insertion succeeds exactly on a duplicate-free list |
| `recordsDistinct_spec` | the increasing fast path with the set fallback decides exactly `Nodup` |
| `sortedIntersect_spec` | on strictly increasing key runs the merge walk finds a shared key exactly when one exists |
| `pages_unique`, `drops_conflict` | the group's page set and drop probe reduce to the merge walk on keyed runs |
| `sole_eq_group` | for keyed placements, drops, updates and removals the sole admission is the group admission, denial for denial |
| `mutant_fast_path_only_refuses_distinct_records` | the fast path alone refuses a distinct batch out of order |
| `mutant_reordered_checks_change_the_denial` | checking drops before pages reports a different denial when both conflict |
| `vector_admissions` | an admitted member, a repeated record, a payload denial before a page conflict |

## Rust courts

`validation/sole_member/tests.rs`:

- `the_sole_member_admission_refuses_exactly_as_the_group_admission`: every
  record list of length at most three over two identities (every order and
  repetition), every placement and drop subset of three records, every
  segment update and removal subset of two pages; the sole admission equals
  `validate_members` on the group of that member, and every outcome is
  reached.
- `payload_ranges_refuse_repeats_and_overlaps_as_the_group_admission`:
  disjoint, repeated and overlapping ranges, and a repeated record refused
  before any range.
- `sorted_key_runs_intersect_exactly_when_they_share_a_key`: every pair of
  subsets of five keys against `BTreeSet::is_disjoint`.

## Measured

A temporary `--release` commit probe (WAL-first `CheckpointSync`, 200 warmup
and 2,000 measured commits, stage spans and a counting allocator; removed
after measuring), 14 alternating base/change pairs, medians of the per-run
p50 (this change together with `specs/lean/free_space_update_runs`):

| | r=1 base | r=1 change | r=10 base | r=10 change |
|---|---|---|---|---|
| `merge_settled_root_projections` p50 | 2.80 µs | 0.40 µs | 4.80 µs | 0.70 µs |
| `merge_settled_root_projections` allocations / bytes | 10.8 / 3.06 KB | 0 / 0 | 12.4 / 3.52 KB | 0 / 0 |
| `stage_settled_root` p50 | 36.80 µs | 33.90 µs | 53.80 µs | 50.30 µs |
| `stage_settled_root` allocations / bytes | 93.5 / 90.3 KB | 80.7 / 86.3 KB | 114.7 / 110.6 KB | 100.4 / 106.2 KB |

The merge was faster in 14 of 14 pairs at both widths, `stage_settled_root`
in 11 of 14. Whole-commit p50 moved by less than run-to-run noise (225.95 to
221.05 µs at r=1, 312.70 to 307.50 µs at r=10, 8 of 14 pairs each).
