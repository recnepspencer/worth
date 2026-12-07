# Signal branch overlay verification

Run the protocol model and both key-dimension mutants from the repository
root with Quint and a Java runtime available.

```sh
model=specs/quint/signal_branch_overlay
python -X utf8 tools/quint/run_quint.py check \
  "$model/signal_branch_overlay.qnt" SignalBranchOverlay Invariants \
  --samples 10000 --steps 20 --verify 4
python -X utf8 tools/quint/run_quint.py refute \
  "$model/signal_branch_overlay_mutants.qnt" MissingDisclosureScope \
  DisclosureNonInterference --verify 1
python -X utf8 tools/quint/run_quint.py refute \
  "$model/signal_branch_overlay_mutants.qnt" MissingSchemaVersion \
  NoSchemaVersionCrossTalk --verify 1
```

The seeded court opens the same authored program in Memory and Directory
Homes, executes both leaf edits in seeded order, then closes and reopens
Directory. Each ITF observation contains the edits, both comparison values,
work counts, initial watch values and retirement deliveries. Quint derives the
expected values and work from the two sources, their join and the downstream
chain. A cutoff at the source or at the join changes the expected work.

```sh
export WORTH_SIGNAL_OVERLAY_DST_DIR="$(mktemp -d)"
cargo test --locked --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-decl-host-macros \
  --test worth_query_court_decl_host_macros seeded_signal_overlays_replay_after_cold_directory_reopen
python -X utf8 tools/quint/run_quint.py trace "$model/signal_branch_overlay.qnt" \
  "$WORTH_SIGNAL_OVERLAY_DST_DIR"/*.itf.json --module SignalBranchEditTrace
```

The seeded court defaults to 256 seeds. Use `WORTH_DST_SEEDS=10000` for the
full nightly sample locally. The scheduled workflow distributes it across
four seed ranges using `WORTH_DST_SEED_OFFSET`. Use a fresh trace directory for
each run so replay covers exactly that run's observations.
