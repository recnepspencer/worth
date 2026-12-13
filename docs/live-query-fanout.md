# Indexed Live equality dispatch

A rank edit with 10,000 distinct codes now visits one destination in
both layouts. The earlier [measurement and ceiling](#original-measurement-at-0c866023ff)
are preserved below. This comparison uses the same one-viewer workload
on `a2a930d727` and the indexed implementation at `096c14e8b740`. The
baseline still walks all watches and interests. The indexed run uses
no known-ID shortcut.

## What the dispatcher did

Each sample changed one position on one entity in one reader/field
group. Both head searches hit code 1. The destination union deduplicated
the two hits. There was one watch lookup, one interest lookup, one
release decision, one window publication, one callback, one evaluation
and one rank patch. There were zero ordinary or fallback visits.
Counts held with independent watches and one shared controller.

| Distinct codes | Old visits | New visits | Nodes entered before + after |
|---:|---:|---:|---:|
| 2 | 2 | 1 | 1 + 1 |
| 10 | 10 | 1 | 1 + 1 |
| 100 | 100 | 1 | 2 + 2 |
| 1,000 | 1,000 | 1 | 3 + 3 |
| 10,000 | 10,000 | 1 | 4 + 4 |

The committing thread requested 48,755 bytes in 221 allocations in
each of the 22 distinct-code samples, including the probes. Capacity
was one throughout, with additional runs at 256 and 1,024 for 2, 10
and 100 pages. The tree counts come from `IntervalIndex::stab`. Each
selected destination uses two ordered map lookups. Comparison counts
inside the standard library maps were not instrumented.

The following cases each changed just one rank. Both layouts gave the
same counts. The ordinary addition was one unindexed `ByRank` page
whose result stayed empty. Its callback and evaluation are included.
For the hidden case the only account was in an unreadable scope, so
the probe had no disclosed key and release suppressed every candidate.

| Shape | Pages | Hits before union | Ordinary / fallback | Visits and releases | Publications, callbacks and evaluations each | Patches |
|---|---:|---:|---:|---:|---:|---:|
| One extra ordinary | 1,001 or 10,001 | 2 | 1 / 0 | 2 | 2 | 1 |
| Same code | 1,000 | 2,000 | 0 / 0 | 1,000 | 1,000 | 1,000 |
| Same code | 10,000 | 20,000 | 0 / 0 | 10,000 | 10,000 | 10,000 |
| Hidden | 1,000 | 0 | 0 / 1,000 | 1,000 | 0 | 0 |
| Hidden | 10,000 | 0 | 0 / 10,000 | 10,000 | 0 | 0 |

All-match stabs entered 62 and 625 nodes per head respectively. Hidden
edits expanded membership without stabbing. The extra ordinary case
requested 54,299 bytes in 255 allocations at both sizes. All-match
and hidden edits grew with the population. At 10,000 pages their
respective totals were 57,811,067 bytes in 351,863 allocations and
45,342,386 bytes in 261,836 allocations.

## Paired release timings

Three fresh Linux x86-64 processes per cell, Rust 1.99.1, 16 logical
CPUs, one-minute guest load 2.93–4.81 at timed launches. Baseline ran
first in trials 1 and 3, indexed first in trial 2. Times in milliseconds
sum 200 commits through callback return at capacity one. No probes or
counting allocator in the timed processes. Host contention was substantial
and times varied widely. The visit counts are the repeatable result.
At two pages the median rose from 7.212 to 9.145 ms for independent
watches and from 7.995 to 11.825 ms for shared interests. At ten
independent pages it also rose, from 11.649 to 12.570 ms.

| Pages | Layout | Walk (ms) | Indexed (ms) |
|---:|---|---|---|
| 2 | Independent | 7.212, 11.615, 5.906 | 9.145, 12.074, 6.578 |
| 2 | Shared | 7.801, 14.340, 7.995 | 11.825, 16.129, 6.232 |
| 10 | Independent | 11.649, 12.696, 6.052 | 12.570, 13.001, 8.484 |
| 10 | Shared | 16.293, 31.339, 9.040 | 8.518, 11.821, 8.088 |
| 100 | Independent | 10.682, 11.546, 7.859 | 8.214, 17.015, 6.680 |
| 100 | Shared | 9.394, 13.055, 9.264 | 9.095, 20.487, 6.036 |
| 1,000 | Independent | 21.468, 56.429, 17.830 | 10.530, 13.308, 13.115 |
| 1,000 | Shared | 65.138, 46.802, 62.704 | 16.101, 14.839, 26.533 |
| 10,000 | Independent | 598.130, 728.084, 1294.668 | 54.602, 11.482, 13.844 |
| 10,000 | Shared | 388.345, 94.083, 130.390 | 31.434, 9.975, 15.417 |

At 10,000 pages the indexed independent / shared median setup times
including first polls were 1,306 / 1,497 ms, with 236,684 / 203,796 KiB
RSS after setup. The 200 ready polls took 18.3 / 13.8 ms, one forced
sweep of quiet handles 76.2 / 64.8 ms and drop 158.7 / 150.4 ms.
Peak RSS across timed trials was 238,828 KiB.

At 1,000 interests, median **ten**-commit times for walk → indexed were
53.9 → 61.7 ms independent and 86.2 → 87.7 ms shared for all-match,
46.6 → 45.3 ms and 47.7 → 42.8 ms for hidden, and 3.62 → 1.37 ms
and 2.55 → 1.18 ms with one extra ordinary page. The optimization targets
large disjoint sets. The broad cases still pay for each affected window.

## Reproducing indexed traversal

Use the fixture and rank assertions below. For the new implementation
count the entries of `matched.destinations` and the successful interest
lookups in `Home::notify_live` before footprint judgment. Count explicit
broad visits by `interest.range.is_none()` and row fallback by full or
shared coverage. In `Matches::route` count the rows in each group and
in `InversePredicates::stab` count callback entries and returned nodes.
Keep probes in a disposable build. Compare to the exhaustive source at
`a2a930d727`. Use one edit for the counting allocator, and run the same
fixture without instrumentation for timing. Repeat with all pages bound
to code 1, one additional ordinary query, and the account hidden.

Explicit aspect ranges remain a separate branch-wide traversal. Even
a miss without a footprint must settle disclosure to preserve lag on
failure. A posture transition may rekey every row posting on a watch.
This fixture does not time either cost, cold reopen, checkpoint depth,
multiple readers, HTTP dispatch or socket fan-out. No wall-clock gate
or overall logarithmic commit bound follows from these measurements.

## Delivery interrupts

A selected interest now uses the same dirty signal for data, failed
disclosure and posture changes. An interrupt leaves the subscriber's
cursor and publish arm intact. A raise during a running callback requests
another pass. The authority fence takes effect before notification and
survives regrant. Rebuild-only listeners keep the callback and its atomic
state in one allocation. They count missed commits without a window,
cursor or subscriber map. The timings above predate this change.

Run the Rust overlap and resync checks with
`cargo nextest run --locked -j 4 -p worth-query-host -p worth-signal -E 'test(host_quint_trace::delivery) | test(delivery_window) | test(one_slot_resync)'`.
The host trace holds a data callback on a fork while governance revokes
the reader on main. It records actual callback entries, queued delivery
validity and the rank reconstructed from page frames. Replay it with
`python -B tools/quint/run_quint.py trace proofs/quint/host/WatchDeliveryTrace.qnt proofs/quint/host/delivery.itf.json`.

## Rechecking the traversal ceiling at 7ff3cb5fe3

This revision already dispatches the ordered destination union. To
isolate traversal cost, a disposable fixture kept that union and compared
two ways to consume it. One traversed the branch's watches and interests
in order, removing matching destinations from the union. The other
removed the known opener directly. Both asserted an empty remainder
and passed the selected entry through the same judgment and release.
Neither variant is a timing of the shipping implementation.

A shared controller held 10,000 immediate pages at capacity one. Each
fresh process timed 200 rank commits through callback return, excluding
setup and polls. Each edit produced one callback and one evaluation.
Applying its frame gave the edited rank. All other pages stayed quiet.
These runs used Windows x86-64, Rust 1.99.1 release and a Ryzen 7 9700X
with 16 logical CPUs. CPU percentages were sampled before each launch.

| Trial | Walk ms | CPU | Known destination ms | CPU |
|---|---:|---:|---:|---:|
| 1 | 21.8708 | 100% | 10.6127 | 83% |
| 2 | 13.9899 | 28% | 7.6215 | 45% |
| 3 | 13.4939 | 34% | 6.5889 | 31% |

Trial two ran direct lookup first. Contention varied across launches.
Use the historical visit counts above for the scaling comparison.

## Original measurement at `0c866023ff`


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
2. In `worth-home/src/live.rs`, count each branch-matched watch
   and each inner loop entry **before** `matched.candidates`. Count
   nonempty slices, calls to `disclosed_change` and window publications
   separately. In `crates/worth-home/src/live/range.rs` count groups at `hits.route` and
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
