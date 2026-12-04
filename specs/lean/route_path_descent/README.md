# Selected routes of a copied page through one kept route path

`RoutePathDescent.lean` models how a commit appending to the published tail
page reads the current selected routes of the records already on that page
(`worth-store/src/physical_runtime/record_serving/access/manifest_routing/`).

Copying the tail page forward gives every record on it a new placement, so
each record's selected route is read first (`remap_existing_page_records`).
On master every record descended the routing tree from the root through
`ManifestReader::locate`. Each descent loaded, integrity-admitted and fully
decoded every block on its path again. The records of a page mostly share one
leaf, so this re-decoded the same root and leaf about 14 times per commit.

Now `ManifestReader::selected_inline_routes` returns a cursor that keeps the
decoded block of each level of its previous descent (`RoutePath`). A level
whose block reference is the one the descent needs again is read from the
path. Any other level is loaded and replaces the path from that level down.
`ManifestReader::locate` and the cursor share one descent (`locate_through`),
so the answers cannot drift. The two maintenance rewrites that copied pages
the same way (`rewrite_pages`, `selected_segment_rewrite`) use the cursor too.

The cursor compares whole references at every level instead of answering from
the cached leaf whenever its range holds the record: format-level branch
validation checks sibling order rather than parent-child nesting, and
`locate_through` does not rely on nesting assumptions.

## Run

```
python tools/lean/run_lean.py check specs/lean/route_path_descent/RoutePathDescent.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib route_descent
```

## Theorems

| Theorem | Property |
|---|---|
| `kept_eq_fresh`, `locateKept_eq_locate`, `runKept_eq_runFresh` | for every tree, child choice and record sequence, a kept path answers exactly as fresh descents, refused loads included, and stays coherent with the loader |
| `fresh_loads_every_level` | a fresh descent loads one block per level it visits |
| `kept_loads_le_fresh` | a kept path never loads more than a fresh descent |
| `shared_path_loads_nothing` | a record whose descent visits references the path holds loads nothing |
| `vector_*` | the trees and probes of `route_descent/tests.rs`, with the same answers and load counts (2 then 3 loads kept, 10 fresh) |
| `mutant_depth_keyed_path_is_caught` | a path keyed by depth alone answers a record of another leaf from the wrong leaf |
| `mutant_leaf_range_shortcut_is_caught` | answering from the cached leaf by range routes a record the descent does not reach |

The Rust tests kill the same depth-keyed mutant: replacing the reference
comparison in `RoutePath::block` with `true` fails all four `route_descent`
tests.

## Measured

The benchmark was the `--release` `worth_sqlite_parity_probe` workload
`single_row_update` (1,000 rows, `normal`, warmup 50, 300 measured commits)
on the Home PC (Ryzen 7 9700X, Windows 11). Each figure is the median of 3
alternating runs per build of the per-stage p50 over commits 101–350, taken
with temporary timers that have since been removed.

| | base (`1d2ed026e7`) | change |
|---|---|---|
| routing-block loads per commit | 39.2 | 16.8 |
| tail-page copy-forward append (route remap) | 69 µs | 34 µs |
| `prepare_payload_plan` | 128 µs | 84 µs |
| whole Store commit (`publish_led`) | 847 µs | 778 µs |

The same change also replaces `merge_leaf`'s `BTreeMap` round trip with one
sorted pass (2.3 → 1.7 µs per leaf, about 5.4 leaves per commit; exhaustively
checked against the map merge over every leaf, update and drop set of five
records) and renders the WAL member's declared identity into one buffer
instead of one `String` per byte (6.5 → 0.3 µs).

End-to-end commit p50 stays within run-to-run noise (about ±200 µs): 3.79 →
3.66 ms `normal`, 5.38 → 5.42 ms `full`, with identical final state checksums.
