# Commit effects

The model follows one original writer through preparation, its durable WAL
member, product publication, and reopen. Crash is enabled at every modeled
barrier. A declared effect requires its outbox row to appear with the native
commit. A native commit may remain in unpublished custody while World still
selects its predecessor. The mutants expose a missing staged row, a
separately persisted row, and a row lost on reopen.

```sh
model=specs/quint/commit_effects
python3 tools/quint/run_quint.py check "$model/CommitEffects.qnt" CheckedCommitEffects AtomicCommitEffects --verify 6
for mutant in OmitsDeclaredRecord FlushesRecordSeparately DropsRecordOnReopen; do
  python3 tools/quint/run_quint.py refute "$model/CommitEffectsMutants.qnt" "$mutant" AtomicCommitEffects --verify 6
done
```

The Directory Home courts observe the World head, native commit, and native
outbox row count independently. They abandon the Home after canceling
at the World comparison or after an acknowledged publication, and observe
the same boundaries after reopen.

```sh
trace_dir=$(mktemp -d)
WORTH_COMMIT_EFFECTS_ITF="$trace_dir" \
  python3 scripts/application_build.py cargo nextest run -j 4 \
    --manifest-path workspaces/worth-query/Cargo.toml \
    -p worth-query-court-decl-host-integration -E 'test(commit_record_atomicity)'
python3 tools/quint/run_quint.py trace "$model/CommitEffectsTrace.qnt" "$trace_dir/"*.itf.json
```
