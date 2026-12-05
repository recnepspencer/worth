# Execution-stack placement: calibrated red zones

`ExecutionStackBounds.lean` models when `run_with_execution_stack` and
`run_with_read_execution_stack` (`crates/worth-execution/src/execution_stack.rs`)
run an owner operation or a public read on the caller's stack, when they pay
for a fresh segment, and how much stack the operation is guaranteed either way.

Before this change every build used a 4 MiB red zone, sized for 3.08 MiB
unoptimized peaks. Default Windows threads have 1 MiB (main) or 2 MiB (std)
stacks, so every outermost entry in `--release` created an 8 MiB fiber, faulted
fresh stack pages in, and freed it: 78–275 µs per Directory Home operation, and
about 24 µs even for an empty callback. Builds without `debug_assertions` now use a
1.5 MiB red zone; `debug_assertions` builds keep 4 MiB. Segments stay 8 MiB.

## Read tier (#747)

The 1.5 MiB owner red zone still exceeds a 1 MiB main thread, so every
canonical warm point read (`point_read_warm`) on the default Windows main
thread paid an 8 MiB fiber: ~85 µs of a ~105 µs read. Public reads
(`WorthQueryApplicationQueryRequest::execute`) now enter through
`run_with_read_execution_stack`, which makes the same decision with
`READ_EXECUTION_STACK_RED_ZONE_BYTES`: 512 KiB without `debug_assertions`,
the owner 4 MiB with them. A read fits a 1 MiB main thread in place; any owner
entry the read reaches still decides with the owner red zone. Owner entries,
including the one writes open through, are unchanged.

Owner intervals could not shrink enough for one red zone to fit a 1 MiB thread:
they need 656–932 KiB in five workloads (below), spread across Query commit,
opening and close paths.

### Interval measurements

A temporary probe (not committed) entered every selected entry on a fresh
8 MiB segment spent down to exactly N bytes, then searched N in release
binaries. The smallest passing N is the stack one interval needs before its
next entry:

| Workload | Owner entries (all) | Read entry only |
|---|---|---|
| `point_read_warm`, measured reads, 1k and 10k rows | — | 151 KiB |
| `point_read_warm` whole run (cold first reads, checksum), 1k / 10k rows | — | 212 / 215 KiB |
| `cold_reopen_and_first_read` | 776 KiB | 245 KiB |
| `single_row_update` / `close_clean` / `session_run_update` | 776 / 776 / 761 KiB | 215 KiB |
| `batch_insert` | 251 KiB | — |
| `authored_workflow` | 857 KiB | 227 KiB |
| `observable_workflow` | 932 KiB (Home close → derived-view disposal) | 154 KiB |
| `ordinary_product_workflow` | 765 KiB | 221 KiB |
| `advanced_product_branching` | 656 KiB | 145 KiB |

The largest owner interval (932 KiB) stays under the 1 MiB bound, so the owner
constants keep their 1.5× margin. The largest read interval (245 KiB) is under
the 256 KiB read bound, and the 512 KiB read red zone is twice that bound. A
fresh 1 MiB main thread then runs a read in place up to 484 KiB of caller depth.
Each warm point read enters exactly one execution-stack entry and no nested one.

## Measurements

Windows 11, Ryzen 7 9700X, release binaries with a temporary probe that
disabled growth or overrode the red zone (not committed):

| Workload | Result |
|---|---|
| `target_dx_1_2_3_5_8_…` Directory court, growth disabled | release passes on 896 KiB threads, overflows on 832 KiB; unoptimized passes on 2048 KiB, overflows on 1792 KiB |
| `authored_workflow`, `observable_workflow` examples on the 1 MiB main thread | release overflows with growth disabled; passes with a red zone of 896 KiB, overflows with 768 KiB |
| `ordinary_product_workflow`, `advanced_product_branching`, Bank `inbound_completion` | release fits the 1 MiB main thread with growth disabled |
| 873 of 874 court tests, release, growth disabled, 1 MiB threads | no overflow (one slow cost test did not finish within the 30-minute run) |
| 859 court tests, release, 1.5 MiB red zone, 1,664 KiB threads (every entry runs in place with barely the red zone) | no overflow, with the probe and again on the final build; the 34–36 failures are assertion failures that also fail with the original 4 MiB constants |
| Final build, release, 1 MiB threads and the 1 MiB main thread | the Directory court and all four certification examples pass |
| `remaining_stack()` at entry | 1,016,960 B on a fresh 1 MiB main thread; 2,021,872 B on a 2 MiB test thread |

So one optimized interval between two entries needs between 768 KiB and 1 MiB,
and the model's bound is 1 MiB. The 1.5 MiB red zone gives a 1.5× margin over
that bound (the unoptimized constants give 1.3×), and still leaves 484 KiB of
caller depth on a 2 MiB thread before it grows. A threefold margin would exceed
a 2 MiB thread, and any 1.5× margin exceeds a 1 MiB thread, so 1 MiB main
threads still grow in every build.

## Run

```
python tools/lean/run_lean.py check specs/lean/execution_stack_bounds/ExecutionStackBounds.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `available_covers_red_zone`, `operation_within_red_zone_fits` | when a segment holds the red zone, every entry, in place or grown, leaves an operation at least the red zone |
| `unoptimized_sound`, `optimized_sound` | both configurations satisfy that condition |
| `unoptimized_peak_within_red_zone` | 3.08 MiB fits the unoptimized red zone |
| `optimized_red_zone_margin`, `optimized_peak_fits_every_entry` | the optimized red zone is 1.5× the measured bound, which therefore fits every entry |
| `optimized_two_mib_thread_runs_in_place` | an entry within 484 KiB of a fresh 2 MiB thread's base allocates no segment |
| `nearly_spent_caller_grows` | a caller below the red zone always gets a segment |
| `nested_entry_stays_on_segment` | entries nested on a grown segment run in place until it is spent to the red zone |
| `margin_red_zone_grows_on_one_mib_thread`, `optimized_one_mib_thread_grows` | a 1 MiB thread cannot hold an optimized interval with a 1.5× margin |
| `threefold_margin_grows_on_two_mib_thread` | a 3× margin would grow on every 2 MiB thread too |
| `mutant_unoptimized_red_zone_grows_on_two_mib_thread` | the previous optimized constants allocate a segment on every default-thread entry |
| `mutant_undersized_segment_breaks_safety` | a segment below the red zone leaves a grown operation short |
| `mutant_inverted_decision_breaks_safety` | growing only when the red zone remains strands a spent caller |
| `mutant_main_thread_red_zone_misses_the_bound` | a red zone small enough for the 1 MiB main thread is below the margin |
| `read_unoptimized_is_owner_configuration` | `debug_assertions` reads keep the owner configuration |
| `read_optimized_sound`, `read_red_zone_margin`, `read_peak_fits_every_entry` | the read red zone is twice the measured read bound, which fits every read entry, in place or grown |
| `read_one_mib_thread_runs_in_place` | an optimized read within 484 KiB of a fresh 1 MiB thread's base allocates no segment |
| `owner_one_mib_thread_still_grows` | an owner entry at the same depth still grows |
| `growth_monotone` | a caller with less stack than one that grows also grows |
| `read_grows_only_where_owner_grows` | the read tier never grows where the owner tier runs in place |
| `read_nearly_spent_caller_grows` | a read caller below the read red zone always gets a segment |
| `mutant_read_red_zone_misses_owner_bound` | the read red zone cannot serve owner operations |
| `mutant_owner_configuration_for_reads_grows_on_one_mib_thread` | reads on the owner configuration keep the 1 MiB main-thread segment |

## Conformance

The `proof-mirror:` pins cover the owner and read red-zone constants, the
segment constant, both entries and their shared `grow_below` decision. `stacker::maybe_grow` and its Windows stack limit
are third-party source (stacker 0.1.25), cited in the model header rather than
pinned. The tests in `crates/worth-execution/src/tests/execution_stack.rs`
replay the model on real thread stacks:
`optimized_execution_stack_runs_in_place_on_a_default_two_mib_thread`
(`optimized_two_mib_thread_runs_in_place`; fails with the previous 4 MiB
optimized red zone), `execution_stack_runs_in_place_when_the_caller_holds_the_red_zone`,
and `execution_stack_grows_a_nearly_spent_caller_stack_once_for_nested_entries`
(`nearly_spent_caller_grows`, `available_covers_red_zone`,
`nested_entry_stays_on_segment`; fails with growth removed or a 1 MiB segment),
`read_execution_stack_placement_on_a_one_mib_thread_follows_the_profile`
(`read_one_mib_thread_runs_in_place`, `owner_one_mib_thread_still_grows`,
`read_unoptimized_is_owner_configuration`; fails in release with reads on the
owner red zone) and `read_execution_stack_grows_a_nearly_spent_caller`
(`read_nearly_spent_caller_grows`). The integration court
`warm_point_read_stack_placement` observes a real Directory point read from
the stack addresses of its allocations, compared with the caller's own stack
range: in place on a 1 MiB thread in release, on a fresh segment in debug and
from a nearly spent caller.

The model does not measure stack use itself: the bounds come from the runs
above, and an owner or read change that deepens optimized frames past them
needs a new measurement. A read that starts effectful owner work must reach it
through an owner entry.
