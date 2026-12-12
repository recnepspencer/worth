# Live equality fan-out at `0c866023ff`

One viewer held immediate `OpenByCode` pages for distinct codes, with one
open account at code 1. Editing its rank produced **one callback, one page
evaluation and one single-field patch** in both layouts. The relational
dispatcher still visited every interest. A shared controller reduced the
watch count to one while retaining separate query windows.

## Counting a single rank edit

| Pages | Independent watches | Shared watches | Interest visits in either layout | Interval nodes entered, old + new |
|---:|---:|---:|---:|---:|
| 2 | 2 | 1 | 2 | 1 + 1 |
| 10 | 10 | 1 | 10 | 1 + 1 |
| 100 | 100 | 1 | 100 | 2 + 2 |
| 1,000 | 1,000 | 1 | 1,000 | 3 + 3 |
| 10,000 | 10,000 | 1 | 10,000 | 4 + 4 |

Each edit changed one position on one entity in one reader/field group.
The two stabs returned one hit each for the same interest. One destination
had nonempty candidates, reached disclosure and published to its window.
There were zero ordinary or fallback visits. The signal court allocator
counted 226 allocations requesting 49,499 bytes on the committing thread
in every instrumented case. These samples include the probes.

The fixture used a manual clock, serial workers and a RAM home. Window
capacity was one. At 2, 10 and 100 pages the counts also held at capacities
256 and 1,024, changing only capacity. At 100 pages, process RSS after
setup was 11,868 / 12,188 / 13,428 KiB respectively for independent
watches and 11,436 / 11,836 / 12,924 KiB for the controller.

## How much could skipping the walk save?

Three fresh Linux x86-64 release processes per case, rustc 1.99.1, 16
logical CPUs available, one-minute load 0.98–0.99 at launch. Times in ms
sum 200 separate rank commits through callback return, excluding polls,
setup and drop. Neither timed build included counters. The experimental
build knew the sole destination in advance, so these figures estimate
headroom before paying for real destination selection and maintenance.

| Pages | Layout | Existing walk | Known destination |
|---:|---|---|---|
| 100 | Independent | 7.827, 8.229, 5.756 | 6.946, 7.749, 5.201 |
| 100 | Shared | 7.708, 10.203, 5.784 | 7.334, 6.877, 4.983 |
| 1,000 | Independent | 14.282, 18.651, 12.883 | 6.198, 8.757, 5.280 |
| 1,000 | Shared | 13.222, 13.318, 10.914 | 5.901, 9.969, 5.515 |
| 10,000 | Independent | 114.273, 130.436, 90.613 | 8.794, 5.491, 6.871 |
| 10,000 | Shared | 72.644, 65.916, 65.034 | 7.684, 7.515, 5.366 |

At 10,000 pages the existing walk's median setup including initial polls
took 703 / 870 ms (independent / shared), with 238,200 / 203,952 KiB RSS.
Polling the ready page 200 times took 11.9 / 8.0 ms. One extra sweep of
the other 9,999 pages took 31.3 / 28.2 ms. Drop took 71 / 60 ms. Peak
RSS across the baseline timing runs reached 238,904 KiB. Registration
includes weak-list maintenance, and each interest owns a preallocated window.

The small-case timings overlap. At 10,000 pages the traversal accounts for
substantial work in this one-hit fixture. This does not establish the cost
of a replacement, multiple readers, all-match or uncertain edits, cold
reopen, HTTP slots or socket fan-out. No timing threshold runs in CI.

## Reproducing the comparison

Run the [host scenario](../crates/worth-query-host/tests/suite/live_footprints/wakes.rs)
with `cargo nextest run --locked -j 4 -p worth-query-host -E 'test(a_parameter_move_leaves)'`.
It checks watch counts and delivery through public APIs at 2, 10 and 100.
For internal counts use a disposable source copy with that fixture:

1. Open pages in descending code order, independently or through one
   `viewer.live_streams()`. Set `HomeConfig::live_capacity` as above.
   Poll each once before measurement. Keep every handle alive.
2. In `worth-relational/src/home/live.rs`, count each branch-matched watch
   and each inner loop entry **before** `matched.candidates`. Count
   nonempty slices, calls to `disclosed_change` and window publications
   separately. In `home/live/range.rs` count groups at `hits.route` and
   unique IDs in `hits.by_watch`. In `indexes/inverse.rs` record the
   return value of `IntervalIndex::stab` and the length of its hit vector.
   Wrap the edit in `signal_perf_court::allocations_during` in the court.
3. Remove the probes. At capacity one, set successive ranks 2 through
   201. Poll code 1 after each commit. Check the ID, sole rank field and
   value each time. Poll every other page after the first edit and check
   all pages again at the end. Require exactly 200 callbacks, evaluations
   and patches on code 1 and zero on every other page.
4. In a second disposable build, replace only the two loops after
   `live.matched` with branch-checked lookups of the known watch and
   interest. With no prior subscriptions these IDs are `(N-1, N-1)`
   independently and `(0, N-1)` when shared. Keep candidate narrowing,
   footprint judgment, disclosure, publication and callbacks intact.
   Repeat step 3 with identical assertions. Discard the shortcut.
