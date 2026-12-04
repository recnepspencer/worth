# ReBAC authorization and keyset pages

The model varies committed edges, transitive depth, universal prerequisites,
the cursor, and page width. Its deny invariant compares grants against the
complete prohibition even when the observation had a smaller depth budget.
Its page invariant compares the result with the exact sorted suffix and
checks the continuation key and remaining-work flag.

The Host DST opens the same installed policy on four committed graphs
before and after a subfolder revocation and a new universal predecessor.
The trace records 256 seeded requests. Replay computes each response from
the fixture's graph rather than inferring its grants from the Rust page.

```sh
python3 tools/quint/run_quint.py check specs/quint/rebac/Rebac.qnt \
  RebacChecked invariant --samples 1000 --steps 12 --verify 4
python3 tools/quint/run_quint.py refute specs/quint/rebac/RebacMutants.qnt \
  DropTransitiveDeny TransitiveDenyDominatesAllow --verify 4
python3 tools/quint/run_quint.py refute specs/quint/rebac/RebacMutants.qnt \
  IgnoreKeysetCursor CursorExcludesPrefix --verify 4

WORTH_DST_TRACE_DIR=/tmp/rebac-itf cargo nextest run -j 4 \
  --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-decl-host-macros -E 'test(seeded_revocations_and_prohibitions)'
python3 tools/quint/run_quint.py trace specs/quint/rebac/RebacTrace.qnt \
  /tmp/rebac-itf/rebac_*.itf.json
python3 specs/proof_mirror_check.py
```
