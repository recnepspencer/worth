# When a sealed-page repack may skip its checkpoint and reuse its scan

`SealedRepackBounds.lean` models sealed-page repacking
(`worth-store/src/physical_runtime/record_serving/`). A repack moves the live
records of one sparse sealed segment generation onto fresh tail pages and
removes every page of that generation from membership. Its file then becomes
a displaced artifact that reclaim deletes.

Recovery replays the WAL from its basis's cutoff onto the basis root. A WAL
member at or after that cutoff that wrote a frame of the vacated generation
would make recovery redo onto a page that no root routes. On master,
`repack_checked` completed a fresh fuzzy checkpoint before every generation
to rule that out. The checkpoint was about a quarter of every repack pass.
Each generation was also read three times: selection read it, preparation
read it again, and planning read it again to check that the two agreed.

Now a repack completes a checkpoint only when the retained recovery horizon
does not cover the generation (`RecoveryHorizon::covers`). The horizon is the
WAL end of the newest checkpoint that this runtime's maintenance completed.
"Covers" means the newest page LSN the scan read is strictly below that end.
A fresh runtime's horizon is `0`, which covers nothing. One checkpoint covers
every generation that existed when it was admitted. Selection names its
candidates from the root that the pass began under, so a pass checkpoints at
most once before its steps.

Master's per-generation checkpoint had a second job: it captured a root past
the previous repack's source root. Reclaim needs such a root
(`checkpoint_covers`) before it may delete a vacated file. So a pass that
vacated anything completes one checkpoint after its steps. That checkpoint
covers every generation the pass vacated, including the last one, which
master left uncovered. It also becomes the next pass's horizon, so in steady
state a pass completes exactly one checkpoint where master completed one per
generation.

The selection scan travels with the prepared repack (`SealedRepackSource`).
Preparation uses it only under the root basis (generation and tree identity)
it was read under, and reads the generation again under any other root.
Planning uses the carried scan, or refuses with `RewriteSpanNotLive` when the
root has moved since.

The argument rests on two Store facts that the proof states as hypotheses:

* `WriteOnce`: one WAL member writes a segment generation file. Appends and
  page rewrites copy into a fresh generation.
* `NoSplit`: a checkpoint cutoff is a WAL frame boundary.

`bind_frames` stamps every WAL-bound data frame with its member's LSN.

## Run

```
python tools/lean/run_lean.py check specs/lean/sealed_repack_bounds/SealedRepackBounds.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib sealed_repack_source
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-court-application --test worth_store_court_application -- sealed_page_repack
```

## Theorems

| Theorem | Property |
|---|---|
| `covered_scan_has_no_redo_target` | under `WriteOnce` and `NoSplit`, a covered nonempty scan leaves recovery from that cutoff no frame of the generation to redo |
| `covered_monotone` | coverage by a retained horizon holds under every newer recovery basis |
| `unknown_horizon_covers_nothing` | horizon `0` covers no page LSN, genesis included, so the code fails closed |
| `pass_takes_at_most_one_checkpoint`, `pass_covered_takes_none` | before its steps, a pass whose candidates precede its first checkpoint's WAL end checkpoints at most once, and not at all when they are already covered; master checkpointed once per generation (`master_checkpoints`) |
| `pass_checkpoints_at_most_two`, `covered_pass_checkpoints_once`, `idle_pass_checkpoints_never` | with the trailing reclaim-coverage checkpoint, a pass completes at most two checkpoints, exactly one when its candidates are covered, and none when it vacates nothing |
| `pass_skips_only_covered` | every candidate a pass repacks without a checkpoint was covered at its turn |
| `prepare_scan_is_fresh`, `build_scan_is_fresh`, `build_scan_preserves_live_set` | the relocated records are exactly the current root's live records of the target: the carried scan stands in only under its own root basis |
| `vector_*` | the `sealed_repack_source/tests.rs` vectors |
| `mutant_*` | an inclusive horizon, an empty scan, "any completed checkpoint", a dropped `WriteOnce`, and reuse keyed by target or by root generation alone are each refuted by a concrete world |

The Rust unit tests kill the same mutants. `covers` with `<=` fails
`a_horizon_covers_only_page_lsns_strictly_below_its_exclusive_end`. A
`read_under` that compares only the generation fails
`a_scan_stands_in_only_under_the_root_basis_it_was_read_under`. An `advance`
that stores instead of taking the maximum fails
`a_late_older_checkpoint_never_lowers_the_retained_horizon`.

## Measured

The benchmark was the `--release` `worth_sqlite_parity_probe` workload
`single_row_update`: 1,000 rows, `normal` durability, background maintenance,
no warmup and 2,000 measured commits. It ran on the Home PC (Windows 11),
three runs per build. Base is `8678882364`. Phase figures come from temporary
timers and a process-wide fsync counter, which have since been removed.

One repacked generation (median of the per-run medians):

| phase | base | change, horizon covers | change, first repack of a runtime |
|---|---|---|---|
| select | 1.4–2.1 ms, 0 fsyncs | 1.7 ms, 0 fsyncs | 0.9 ms, 0 fsyncs |
| checkpoint | 57.7 ms, 9 fsyncs | skipped | 154 ms, 22 fsyncs |
| prepare (generation scans) | 0.9 ms (1) | 0.0 ms (0) | 0.0 ms (0) |
| execute (plan scans) | 142 ms (1), 18 fsyncs | 84 ms (0), 18 fsyncs | 82 ms (0), 17 fsyncs |
| total | 201 ms, 27 fsyncs | 87 ms, 18 fsyncs | 237 ms, 39 fsyncs |

A pass that vacated anything also completes one trailing checkpoint: 33–122
ms and 9 fsyncs, amortized over up to 16 generations.

Across the 2,000 commits (base runs / change runs):

| | base | change |
|---|---|---|
| generations repacked | 63 / 58 / 53 | 58 / 53 / 59 |
| checkpoints completed in the run | 71 / 67 / 61 | 13 / 13 / 13 |
| repack pass ms per generation, trailing checkpoint included | 168 / 317 / 213 | 94 / 108 / 101 |
| repack pass fsyncs per generation | 26.6 | 18.6 / 18.7 / 18.5 |
| generation scans and pages loaded per repacked generation | 3.7 scans, 6.3 pages | 1.7 scans, 4.6 pages |
| commit p50 / p95 ms | 6.3 / 16.8, 5.3 / 11.0, 3.2 / 7.7 | 3.6 / 5.4, 4.2 / 5.8, 3.1 / 4.4 |
| commit p99 / max ms | 1,148 / 5,050, 1,439 / 10,312, 775 / 6,661 | 643 / 3,069, 727 / 3,787, 584 / 2,897 |
| commit mean ms | 32.8 / 43.6 / 24.6 | 21.2 / 23.6 / 18.6 |
| whole-run files created / full syncs | 1,811 / 1,903, 1,894 / 1,996, 1,826 / 1,920 | 1,771 / 1,902, 1,730 / 1,857, 1,784 / 1,915 |

Repacking now completes 5 checkpoints per run where master completed 58. Each
generation costs about a third fewer fsyncs. The repack time per generation
roughly halves, and with it the reclaim writer hold that commits wait behind,
so commit p99 and max fall by about half.

The floor is now each repack's root step, about 80 ms and 18 fsyncs. That
step is not WAL-first, and reclaim still runs up to 2 x 16 of them under one
writer hold.
