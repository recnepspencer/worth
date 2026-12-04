# Advancement answers from the retained cadence memo

`CadenceMemoUpkeep.lean` models how checkpoint advancement schedules a
checkpoint (`worth-store-application/src/checkpoint/`). Background upkeep wakes
for two reasons: a checkpoint that may be due, and a WAL-first committed backlog
at its soft bound.

The commit side already asked the retained exact inspection (`CadenceMemo`)
before waking anyone. A backlog wake skips that check by design, because the
backlog must drain. The upkeep cycle then ran `after_advancement`, which always
walked: it read the header of every uncovered entry in all five checkpoint
journals. Uncovered entries accumulate until a checkpoint covers them (4,096
entries or 64 MiB by default), so every drain cost O(entries since the last
checkpoint).

Now `after_advancement` asks the memo first and walks only when the memo cannot
prove the answer. The memo's own contract is unchanged: it answers only for the
coverage it was taken at, re-evaluates every request-free trigger, and refuses
on any count or payload crossing.

## Run

```
python tools/lean/run_lean.py check specs/lean/cadence_memo_upkeep/CadenceMemoUpkeep.lean
python specs/proof_mirror_check.py
cargo test -p worth-store-application --lib not_due_maintenance
```

## Theorems

| Theorem | Property |
|---|---|
| `memo_proves_inspection_not_due` | a memo from a complete not-due inspection, over journals that only grew since, proves not due only when the walk reports not due |
| `advance_eq_walk` | advancement answers exactly as the superseded always-walking advancement |
| `stale_coverage_proves_nothing`, `count_crossing_proves_nothing`, `payload_crossing_proves_nothing` | moved coverage, a count trigger or a payload crossing never lets the memo answer |
| `advance_steps_bounded`, `walk_steps_grow` | when the memo answers, advancement takes one step per journal; the walk visits every uncovered entry |
| `vector_*` | the scenario replayed by `a_retained_not_due_inspection_answers_advancement_without_journal_reads`. That test counts pool frame accesses: base 39, change 0 |
| `mutant_growth_blind_memo_is_caught` | a memo that ignores growth since its inspection answers not due across a payload crossing |

## Measured

The benchmark was the `--release` `worth_sqlite_parity_probe` workload
`single_row_update` (1,000 rows, `normal`, background upkeep) on the Home PC
(8C/16T, Windows 11), 3 alternating runs of 1,200 commits per build, with
temporary timers that have since been removed.

| | base | change |
|---|---|---|
| upkeep cycles that walked journals | 56–59 per run | 0 (32 cycles, each answered by the memo or by a count trigger) |
| upkeep thread time in `cadence::inspect` | 1,476–1,513 ms per run | 0 ms |
| longest walk | 112 ms, 33,388 routing-block loads (commit ~640) | ≤ 11 loads |
| routing-block loads beside a commit (window mean) | 180, 447, 1,021 (commits 1–600) | 35, 39, 38 |

The walk ran on the upkeep thread, but every header read took the residency
pool's lock that commits also take. End-to-end commit p50 moved within noise
(3.64–3.83 ms base, 3.66–3.70 ms change).

## Not addressed here

From about commit 700, checkpoints in this workload never complete. Each
attempt captures every uncovered journal payload (230–350 ms, growing). Each
is then refused with `CheckpointPublicationInFlight` by a concurrent canonical
publication (`crates/worth-relational-durability`), then with
`PublicationBusy`. The next cycle captures again from scratch. These repeated
captures cause the root-planning p90 of about 1 ms after commit 900, in base
and change alike. That owner is outside this change.
