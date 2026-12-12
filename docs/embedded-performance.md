# Embedded read, delivery and settlement measurements

This compares release builds of WORTH at `d6137ff189` and this change on a
shared Windows machine. Both ran the same in-process procurement driver
with fresh database paths. No HTTP or serialization latency is included.
The baseline is a local rerun. Storage latency and contention varied
between runs, particularly for durable operations.

## Method and results

Before timing each build, the driver compared the emitted records in order
against SQLite WAL with NORMAL sync, plus FULL for workload 1. All 26,660
records matched byte for byte on each build and the eight group digests
matched the reference. The record counts were 10,000 CRUD, 5,000 catalog,
10/100/500 live, 1,000 rule checks, 50 branch and 10,000 workflow records.

Two serial passes per build, with the driver's warmup excluded. Latencies
are nearest-rank percentiles in **microseconds**, pooled over 202 samples
per operation except 2,000 per CRUD write and 20,000 point reads. Memory
is mean end minus start working set in MiB, **not peak**. Operations
sharing one process and measurement interval share the corresponding
memory figure. Windows working set can fall as the allocator releases pages.

| Operation | Old p50 | New p50 | Old p95 | New p95 | Old MiB | New MiB |
|---|---:|---:|---:|---:|---:|---:|
| insert | 3,605.3 | 3,550.7 | 8,924.6 | 6,335.4 | 28.385 | 18.719 |
| update | 3,618.1 | 3,281.9 | 8,123.5 | 5,577.7 | 13.715 | 7.818 |
| point | 19.3 | 9.1 | 37.1 | 10.0 | 0.379 | 0.453 |
| delete | 3,670.4 | 3,426.5 | 6,043.2 | 5,804.4 | 25.297 | 16.373 |
| catalog | 75,845.0 | 28,978.7 | 143,363.3 | 48,467.1 | 0.418 | 3.568 |
| live100 | 4,926.3 | 3,998.3 | 10,402.3 | 8,771.8 | 17.979 | 0.889 |
| live1000 | 10,495.9 | 6,351.4 | 12,224.2 | 9,731.8 | 177.912 | 10.914 |
| live5000 | 38,877.6 | 16,831.6 | 58,745.5 | 19,762.9 | 893.506 | 51.969 |
| revalue | 26,376.9 | 21,938.1 | 59,393.1 | 57,472.1 | 143.717 | 71.885 |
| rollback | 15,315.3 | 13,229.6 | 33,750.6 | 44,114.3 | 143.717 | 71.885 |
| fork | 3,402.0 | 3,673.0 | 5,262.4 | 5,248.5 | 105.129 | 57.568 |
| branch_edits | 14,122.7 | 13,112.0 | 17,692.5 | 16,380.5 | 105.133 | 57.572 |
| preview_merge | 8,483.0 | 8,062.1 | 10,932.2 | 10,415.9 | 105.133 | 57.568 |
| branch_total | 26,125.8 | 24,982.9 | 31,833.1 | 31,202.7 | 105.133 | 57.568 |
| approve | 11,187.3 | 11,266.7 | 14,122.6 | 16,573.9 | 1.137 | 1.773 |
| stale | 10,587.7 | 10,591.1 | 15,177.7 | 14,622.1 | 1.141 | 1.777 |
| reopen | 28,451.6 | 24,591.9 | 38,006.8 | 34,814.1 | 2.787 | 3.145 |

The first optimized pass had a slower rollback tail. To check variability,
a separate run alternated the two builds in old, new, new, old order
for workloads 4 and 2 with the same harness and sample counts. The
control used the baseline sources under a separate Cargo package version.

| Operation | Old p50 | New p50 | Old p95 | New p95 | Old MiB | New MiB |
|---|---:|---:|---:|---:|---:|---:|
| revalue | 20,945.5 | 17,781.8 | 26,210.4 | 25,349.1 | 142.926 | 72.410 |
| rollback | 11,537.9 | 10,441.5 | 13,765.7 | 12,361.3 | 142.938 | 72.410 |
| catalog | 58,931.3 | 21,192.5 | 66,587.4 | 24,817.6 | 0.445 | 4.533 |

## Live

As in [the fanout study](live-query-fanout.md), routing visits and
subscriber work are counted separately. One session opens immediate
pages over 10,000 items. Each page selects
revision by SKU. One edit changes SKU zero's revision. The driver times
the commit and polling the matching pages. At 5,000 subscriptions the two
passes each delivered 51,000 callbacks and counted 56,000 logical
evaluations including initialization and the warm edit, on both builds.

Mean registration RSS growth, before any edit, includes the initial poll.

| Handles | Old MiB | New MiB |
|---:|---:|---:|
| 100 | 15.799 | -0.391 |
| 1,000 | 173.963 | 7.330 |
| 5,000 | 881.162 | 39.156 |

At 5,000 handles this was a 22.5-fold reduction. The negative result for
100 handles reflects process memory released during this interval.

A separate, instrumented build varied only delivery capacity. The default
here is **10,000 retained items per subscription**. Old backing storage
reserved and initialized 16 bytes per slot. That is 800,000,000 bytes
(762.94 MiB) of 923,102,040 live heap bytes above the seeded home with
5,000 handles after first poll. The remaining 123,102,040 bytes were
117.40 MiB. The new total is 41,085,872 bytes (8.02 KiB per handle).
These are net requested heap bytes from a counting allocator. The Windows
process counters are working set and private commit (PagefileUsage),
neither measures uncommitted address space.

| Capacity | Old slot reservation MiB | Old heap | New heap | Old RSS | New RSS | Old private commit | New private commit |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 0.08 | 117.48 | 39.18 | 121.96 | 41.61 | 127.35 | 42.98 |
| 256 | 19.53 | 136.93 | 39.18 | 141.41 | 41.61 | 147.40 | 42.98 |
| 1,024 | 78.13 | 195.52 | 39.18 | 200.19 | 41.57 | 207.19 | 42.99 |
| 10,000 | 762.94 | 880.34 | 39.18 | 883.38 | 41.54 | 890.60 | 43.61 |

New slot reservation is zero before publications at every capacity.
The verified logical ring still determines slot, lag and retirement. The
vector grows geometrically up to that limit. Sustained publishing can
still fill it, even with prompt consumers. A saturated window keeps its
backing storage until dropped.

| Mixed workload stage, capacity 10,000 | Old heap MiB | New heap MiB | Old RSS MiB | New RSS MiB |
|---|---:|---:|---:|---:|
| After opening and installing callbacks | 854.13 | 30.10 | 851.83 | 29.35 |
| After initial polls with all reset frames held | 882.68 | 41.53 | 883.38 | 41.54 |
| After releasing reset frames | 880.34 | 39.18 | 883.38 | 41.54 |
| After three edits | 880.64 | 39.50 | 883.68 | 41.91 |
| After dropping handles, session remains | 0.83 | 0.81 | 5.69 | 4.84 |

Open and callback setup took 283.3 → 91.2 ms, initial polls through frame
release 858.7 → 142.6 ms, and drop 151.2 → 22.4 ms in this split-lifecycle
probe. These are single observations with instrumentation overhead.
Holding reset frames added 2,458,752 heap bytes on either build. The
remaining steady-state savings come mainly from omitting the per-handle
signal scheduling graph for immediate delivery. Temporal gates still run
on the graph. First poll need only narrow again for a refold. Session
tracking now amortizes weak-handle sweeps over subsequent opens, reducing
time inside tracking from 9.29 to 0.54 ms over 5,000 opens.

| SKU pattern | Destination visits | Callbacks | Logical evaluations | Candidate rebuilds old → new |
|---|---:|---:|---:|---:|
| 5,000 distinct | 5,000 | 1 | 1 | 1 → 1 |
| 500 identical matches, 4,500 other keys | 5,000 | 500 | 500 | 500 → 1 |
| All identical | 5,000 | 5,000 | 5,000 | 5,000 → 1 |

Counts are per warmed edit. Visits follow from the unchanged branch loop
over all registered interests. Callback and evaluation totals were asserted
by the driver. Function counters measured physical rebuilds. There is no
sharing of cursor, subscription, ranked tree, frame, diff, pacing or wake
state. A session's single recent successful rebuild can serve another
unfolded page with the same reader including purpose, resolved declaration,
parameters, previous size and exact start and end marks including commit,
branch and disclosure fingerprint. Both result sizes must be at most one.
Branch or posture changes, initial polls, failures and folds are excluded.
Every handle still checks authority and fences delivery. The memo holds
disclosed slots only, no snapshot or pin. The session keeps only a weak
reference. Distinct or interleaved transitions can miss.

## Price update and rollback

The fixture has one vendor, one item, 500 orders, 500 lines and 500 stock
lots. All 500 `units * parent.price` values change. The timed success
includes a read of `store.lots` on StockLot with Read ability, selecting
only value, limit 500, no predicate, grouping or explicit sort. The caller
sums all 500 projected values. It does not use the order lines or a
materialized aggregate. The failed write also changes price and deactivates
the vendor. The table-scoped invariant follows Order → Item → Vendor,
reads pending and active and rejects after all 500 orders. The driver
rechecks the vendor and every lot outside each timed operation.

A probe after invariant checking found the same **distinct read counts**
on both builds for success and refusal. Branch and home counts are separate.

| Stage | Branch points | Branch ranges | Home points | Home ranges |
|---|---:|---:|---:|---:|
| After invariant checking | 3,004 | 2,009 | 1 | 4 |
| Prepared success | 3,004 | 3,009 | 2 | 504 |

The graph previously stored space for three range keys inside every
dependency. With 7 dependencies × 208 bytes × 500 lots, vectors alone cost
728,000 bytes per retained successful revision. Immutable range bounds
now live separately and can be reused if exactly equal, with the summary
recomputed. Reserving from the previous read count and reusing the tracked
subject placement within an evaluation leaves 6 dependencies × 80 bytes ×
500 = 240,000 vector bytes, excluding shared bounds. Warmup plus 100
measured successes and interleaved refusals grew live heap by 129,494,361 →
62,013,041 bytes measured between starts of warmup and last iteration.
This includes retained history. It is not the allocation size of a rollback.

Per edit the producer still made 1,500 field requests and 500 range scans.
Tracked point calls fell from 3,000 to 2,500. The fence now consumes
recorded keys without diagnostic source rereads. An identical phased write
set reuses the settled row tree. Paths are built once per declaration,
breadth-first walks avoid redundant per-level collections and consecutive
subjects can share their already tracked endpoint. No check is reordered.
In one instrumented success the inclusive times for settlement, its read
fence and scoped constraints were 10.76 → 8.61, 3.26 → 1.61 and 4.69 →
4.27 ms respectively. These times overlap. A refusal still settles the 500
outputs and checks the entire requested scope before returning the error.
The order-of-magnitude latency goal was not reached.

## Governed reads

`store.catalog` orders by SKU and selects SKU and sensitive unit cost with
limit 10,000. Among 10,000 candidates, 5,000 rows are visible and 2,500
costs withheld. One access now reuses the last row's rights and the last
partition tally, bounded by its audience and facts. A field mask holds
its first 64 bits inline. The scan uses each directory placement directly,
keeping the row disclosure gate, visible-only budget and projected versus
disclosed counters. Single-ID batches avoid sorting and full-row decoding
avoids building an extra ordinal list.

Per catalog read the probes counted 20,000 → 10,000 row tallies, 60,010 →
10,012 target tallies, 60,024 → 30,024 relationship lookups and 10,000 →
0 redundant point placement lookups. Point reads performed one row tally
instead of six. The scan still buffers placements and disclosed rows, and
can leave more working set resident after a query.

## Clean reopen

This measures a new handle and first governed row read after closing a
10,000-item database, with the OS cache still available. A cold handle
does not imply a cold disk. The first three opens loaded zero checkpoint
nodes eagerly and replayed 0, 1 and 2 records as the incarnation advanced.
In a baseline timed probe, Home open took 36.02 ms including 23.18 ms in
Store open, 0.56 ms WAL scan, 1.63 ms loading pages and 12.64 ms advancing
the incarnation. A separate media probe saw 6.223 ms sync, 10.136 ms
atomic replacement and 6.276 ms sync. The first timed open read 17 pages.
No eager full-table pass was evident.
Only first-read work changed. Timing variation on reopen should not be
attributed to a recovery optimization. Integrity checks, syncs, checkpoint
codec, replay and installed-slot checks are unchanged.

## Verification notes

The authorization, relational and host suites passed 1,080 tests, signal
passed 142, the four crate doctests passed and the release DST court passed
30, including the hidden-write and hidden-relation transcript twins.
The conformance runs used the committed LF bytes of the nine Lean and
Quint fixtures that Windows had checked out with CRLF. The compile-fail
tests used a fresh isolated trybuild cache after an earlier timeout.

The release signal performance court passed 8 of 9 in the full verification
run. The hot-settle absolute threshold was 10.545 microseconds. On the
same machine a baseline control recorded 35.910 microseconds, 74 allocations
and 24,600 bytes per settle. The changed build recorded 23.973 microseconds,
44 allocations and 10,520 bytes at the same 30 evaluations per settle.
The absolute time gate remains unmet. No thresholds were changed.
