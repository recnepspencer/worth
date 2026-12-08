# Projection stream revocation

The model counts a peer sequence only when the delivered view changes. The
bounded buffer retains the latest authorized view. It can coalesce pending
changes or end the stream with `Lagged` when disclosed changes exceed capacity. A
signed reply retains the challenge's original deadline across a partition.

```sh
python tools/quint/run_quint.py check specs/quint/projection_stream_revocation/ProjectionStreamRevocation.qnt ProjectionStreamRevocationChecked invariant --verify 12
python tools/quint/run_quint.py check specs/quint/projection_stream_revocation/ProjectionStreamRevocation.qnt CoalescedProjectionChecked invariant --verify 12
quint test specs/quint/projection_stream_revocation/ProjectionStreamRevocationMutants.qnt --main=EveryCommitSpendsPeerSequence --backend=typescript
quint test specs/quint/projection_stream_revocation/ProjectionStreamRevocationMutants.qnt --main=ReceiptAnchorsLease --backend=typescript
quint test specs/quint/projection_stream_revocation/ProjectionStreamRevocationMutants.qnt --main=HiddenCommitLags --backend=typescript
WORTH_PROJECTION_TRACE_DIR=/tmp/worth-projection-itf cargo test --locked --manifest-path workspaces/worth-net/Cargo.toml -p worth-net-courts --test http hidden_tenant_commits
python tools/quint/run_quint.py trace specs/quint/projection_stream_revocation/ProjectionStreamTrace.qnt /tmp/worth-projection-itf/paired-projection.itf.json
python tools/quint/run_quint.py trace specs/quint/projection_stream_revocation/ProjectionStreamTrace.qnt /tmp/worth-projection-itf/capacity-one-projection.itf.json --module LaggedProjectionTrace
lean specs/lean/projection_noninterference/ProjectionNonInterference.lean
python specs/proof_mirror_check.py
```

The paired-world court records production peer-sequence and cursor observations
for deterministic replay. It independently compares the decrypted HTTP/2 bytes.

For the 10,000-commit working-set court, build `worth-net-courts --test http`
with `cargo test --no-run --locked` and pass its executable path to
`workspaces/worth-net/crates/worth-net-courts/measure_projection_rss.ps1` on
Windows. The script compares the peak working sets of separate processes that
run the same commit burst, with the control stream closed before the burst.
