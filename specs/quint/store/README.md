# Inline generation retirement

The model follows durable root history, the serving retirement index, and WAL
intent and completion. It exercises a 64 KiB reclaim window, repacks in the
16–512 KiB range, leases rebuilt as unsealed, and crashes on either side of
the directory barrier. The ring mutant drops work while the server stays open.
The lease mutant keeps a rebuilt unsealed binding at its expiry checkpoint.

Use Quint's TLC backend to exhaust the finite model and verify both mutants.
The temporal check assumes that maintenance eventually admits each ready file,
that directory synchronization can eventually succeed despite crashes, and
that durable intents eventually complete.

```sh
model=specs/quint/store/inline_generation_retirement.qnt
quint typecheck "$model"
quint run "$model" --n-threads=2 --max-samples=1000 --max-steps=24 \
  --invariants ZeroPermanentDiskOrphans NoReclaimHeadOfLineDeadlock \
  NoLivePageReclaimed ReclaimAtMostOnce ExpiredUnsealedBindingRetires
quint verify "$model" --backend tlc \
  --invariants ZeroPermanentDiskOrphans NoReclaimHeadOfLineDeadlock \
  NoLivePageReclaimed ReclaimAtMostOnce ExpiredUnsealedBindingRetires
quint verify "$model" --backend tlc --no-invariant --temporal RetireUnpinnedFiles
quint verify "$model" --backend tlc --init=initRingDrop \
  --invariants ZeroPermanentDiskOrphans
quint verify "$model" --backend tlc --init=initUnsealedSkip \
  --invariants ExpiredUnsealedBindingRetires
```

The Directory court runs 256 seeds by default. The filesystem observer checks
the exact generation file at the cut, restores its directory entry in the
unsynchronized unlink case, and checks the live record and the settled file
inventory after a cold open. The ITF replay projects one file per seed onto
the model and checks its visibility at each observed step.

```sh
export WORTH_STORE_RETIREMENT_ITF_DIR="$(mktemp -d)"
cargo nextest run -j 4 --manifest-path workspaces/worth-store/Cargo.toml \
  -p worth-store-court-recovery-runtime-replication-production-entry-accumulator-only-pending-wal \
  -E 'test(superseded_inline_generations_settle_after_power_loss_cuts)'
python3 specs/quint/store/replay_retirement_itf.py "$WORTH_STORE_RETIREMENT_ITF_DIR"
python3 tools/lean/run_lean.py check specs/lean/store_retirement/Retirement.lean
python3 specs/proof_mirror_check.py
```

Set `WORTH_STORE_RETIREMENT_SEEDS=10000` for the nightly workload.

# Managed mutation workers and extent batch admission

The model tracks parked and active workers, exited handles, failed attempts,
and the range budget used by a batch of extents and fresh arena tails. Rust
courts use the managed mutation start port, the worker pool's actual dispatch
and join, and the allocator's locked reservation. They record ITF traces for
256 seeds in each family. Set `WORTH_STORE_WORKER_SEEDS=10000` for the nightly
workload.

```sh
model=specs/quint/store/worker_admission.qnt
python3 tools/quint/run_quint.py check "$model" worker_admission safe --samples 256 --verify 10
export WORTH_STORE_WORKER_ITF_DIR="$(mktemp -d)"
cargo nextest run -j 4 --manifest-path workspaces/worth-store/Cargo.toml \
  -p worth-store -p worth-store-court-store-replication-physical-record-journeys-durability-admission \
  -E 'test(worker_pool_tests) | test(worker_unwind) | test(batch_reservation)'
python3 tools/quint/run_quint.py trace "$model" "$WORTH_STORE_WORKER_ITF_DIR"/*.itf.json
```

For the panic-settlement mutation, keep `pool.failed` unchanged in the
Quint `panic` transition and run `tools/quint/run_quint.py refute` with
`--verify 4`. Disarm the Rust `WorkerSettlement` at construction and run
the concurrent worker unwind court. The model must find a pending attempt
after panic and the court must time out observing that attempt's terminal
state.
