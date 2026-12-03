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
