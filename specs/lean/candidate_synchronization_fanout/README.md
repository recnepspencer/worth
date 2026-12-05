# A root publication's candidate synchronizations run concurrently

`CandidateSynchronizationFanout.lean` models how
`workspaces/worth-store` synchronizes the candidate artifacts of one root
publication before it replaces the bootstrap catalog.

## Change

`publish_taken_chain` (committed-chain and checkpoint publications) and
`synchronize_root_publication_candidate` (certified root preparation)
synchronized their candidate artifacts one after another. Each
synchronization is a root-publication work that is admitted, executed and
settled on its own. It is a durability barrier over bytes already written
to a distinct file, so no ordering among them is observable.

On the measured Windows NVMe host, with 2,000-commit `single_row_update`
at `8858806a1c`:

* a publication synchronized a median of 20 artifacts (12–57);
* a synchronization cost 2.8 ms: 0.26 ms to open, 2.49 ms of
  `FlushFileBuffers`, and 0.14 ms of admission and close;
* the sync loop took a median of 58 ms of a 98 ms `publish_taken_chain`
  (p90 168 ms, max 469 ms);
* catalog replacement took 10.9 ms and namespace synchronization 2.8 ms.

Flushes of distinct files overlap on the device. 20 flushed 4 KB files
took 30.7 ms on one thread, 14.3 ms on 8 and 8.3 ms on 20.

The change has two parts:

* The `RootPublication` effect key now carries an access
  (`../candidate_synchronization_admission`). A candidate synchronization
  declares `Synchronize`, so the synchronizations of one publication admit
  beside each other. Catalog replacement and namespace synchronization still
  declare `Write`, so each excludes every other root step.
* `candidate_synchronization.rs` runs the works on up to 16 workers: the
  calling thread plus scoped helpers. Each worker takes the next artifact in
  canonical order until none is left or one has failed. While the media
  orders operations exactly (`orders_operations_exactly`: a fault or pause
  schedule is installed), one worker runs them in canonical order. That is
  the serial loop, so `MediaFaultSchedule` ordinals keep their meaning.

The caller replaces the catalog only after every worker has joined and
every artifact has synchronized. If any synchronization failed, or was never
taken, the publication is refused before the catalog replacement, exactly as
before (`CommittedPublicationFailure::ArtifactSynchronization`; root
preparation revokes serving and requires inspection).

## Measured

`worth_sqlite_parity_probe --workload single_row_update --measured 2000`,
`--release`, 20 alternating pairs of `8858806a1c` and this change, medians
of the 6 pairs in which both arms completed. The Windows host was shared
with other compilations (load about 45%; base p50 9.8 ms against 4.8 ms when
quiet):

| | p50 | p95 | p99 | max | mean | full syncs | dir syncs | files | replacements | footprint |
|---|---|---|---|---|---|---|---|---|---|---|
| base | 9.84 ms | 31.5 ms | 218.3 ms | 1,252 ms | 18.8 ms | 3,848 | 333 | 1,659 | 252 | 204.2 MB |
| after | 9.57 ms | 23.5 ms | 145.9 ms | 568 ms | 14.4 ms | 3,575 | 246 | 1,457 | 229 | 204.8 MB |

p95, p99, max and mean improve in 5 of 6 pairs, and p50 in 3. Both arms hit
the pre-existing `ProductUnpublished(OpenAttemptRetained)` commit refusal:
base in 12 of 20 runs, after in 4 of 20. Those runs are excluded.

Two instrumented single runs (`WORTH_PROF`) on a quieter host gave:

* p99 62.8 → 38.6 ms, max 241 → 219 ms and mean 7.37 → 6.68 ms, with
  equal sync and replacement counts;
* `publish_taken_chain`: median 98.5 → 37.4 ms;
* its candidate synchronization phase: 58.5 → 10.5 ms (p90 168 → 16.3 ms).

After the change, 16 of the 20 slowest commits are WAL-first commits that
publish inline:

* `WFDUE`: the committed backlog reaches its hard bound; commit median
  58.8 → 37.6 ms;
* `WFPLAN`: the pessimistic successor-frame bound exceeds the headroom, so
  the commit publishes and then runs a legacy root publication; commit
  median 177 → 113 ms.

Both triggers are unchanged in count and are separate follow-ups.

## Run

```
python tools/lean/run_lean.py check specs/lean/candidate_synchronization_fanout/CandidateSynchronizationFanout.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib candidate_synchroniz
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store-physical-backend media_orders_operations_exactly
```

## Theorems

| Theorem | Property |
|---|---|
| `inv_step`, `reach_inv` | the shared-counter invariant holds in every interleaving of any number of workers |
| `catalog_replaced_only_if_every_artifact_synchronized` | a catalog replacement implies every artifact was taken and synchronized |
| `failed_synchronization_never_replaces`, `denied_or_indeterminate_never_replaces`, `stopped_never_replaces` | one denied or indeterminate synchronization, taken or not, refuses the replacement |
| `every_synchronized_replaces`, `joined_unstopped_takes_all` | without a failure the workers take every artifact and the catalog is replaced |
| `joined_taken_prefix`, `untaken_follows_a_failure` | the taken artifacts are a canonical prefix; an untaken artifact follows a recorded failure, so the canonical walk in `root_candidate_execution.rs` meets the failure first |
| `serial_prefix_always_taken`, `single_worker_takes_serial_prefix`, `single_worker_is_serial_loop`, `serial_mem` | every worker count takes at least what the serial loop took, and one worker takes exactly that |
| `ordered_media_runs_one_worker`, `worker_count_pos`, `worker_count_le_max` | ordered media keep the serial loop; otherwise between 1 and 16 workers |
| `ordered_media_bounded_runs_one_worker`, `bounded_worker_count_pos`, `bounded_worker_count_le_max`, `bounded_worker_count_le_queue_headroom`, `bounded_worker_count_eq_one_when_commands_le_two`, `bounded_worker_count_le_permits`, `bounded_worker_count_le_members`, `bounded_worker_count_le_bytes`, `unbounded_workers_oversubscribe_bounded_capacity` | `capacity_worker_bound` clamps fan-out to every configured `PhysicalWorkCapacity` dimension (including `QUEUE_PROGRESS_HEADROOM = 1` when `commands > 1`), killing the unbounded oversubscription mutant |
| `defer_inv_step`, `defer_reach_inv`, `deferred_replaces_only_if_every_synchronized`, `deferred_all_synchronized_replaces`, `deferred_untaken_follows_a_failure`, `dropping_deferred_on_stopped_leaves_hole_before_failure` | parallel workers retreating from pre-effect capacity deferrals drain serially on the sole caller while preserving fail-closed catalog replacement and canonical-prefix walk safety |
| `fanout_span_le_serial`, `fanout_span_below_serial`, `one_worker_span_is_serial` | with flushes of cost `c` overlapping, `n` artifacts on `W` workers take `⌈n/W⌉·c` rather than `n·c` |
| `vector_median_publication`, `vector_largest_publication`, `vector_ordered_media_is_serial` | 20 artifacts: 49.8 ms → 5.0 ms; 57 artifacts: 141.9 ms → 10.0 ms; ordered media stay serial |

The Rust tests in `candidate_synchronization/tests.rs` exercise the same
loop on real threads:

* every index is taken exactly once without a failure;
* a failure refuses, and only indices after a failure are left untaken;
* one worker takes exactly the serial prefix;
* an untaken or failed index refuses the replacement;
* several workers overlap, one never does.

`candidate_synchronizations_of_distinct_artifacts_admit_beside_each_other`
fails with `Err(Conflict)` when the candidate synchronization's root key is
restored to `Write`.

## Scope

* The span model assumes a uniform flush cost and full device overlap.
  Measured overlap is partial; `Measured` gives the real effect.
* Opening a file and admitting its synchronization are unchanged: their
  cost (0.4 ms per artifact) now overlaps too.
* A helper thread that fails to spawn leaves fewer workers. Every safety
  theorem holds for any worker count of at least 1.
