# Canonical point reads

Ordinary and repeated point reads share Query admission, Native snapshot
projection, disclosure, and receipt construction. Installed bindings and
reviewed graph work can be reused across requests. The request still selects a
World occurrence and obtains fresh authorization before observation.

`CanonicalSelection.lean` and `CanonicalPointRead.qnt` model the two coordinates
of a retained read. The World occurrence includes the lifecycle incarnation,
and the retained data coordinate identifies one commit in that occurrence.
Undo and redo can move a live head independently of a retained observation.
A principal or grant can be revoked and policy can refuse or restrict a read
while the caller holds the historical coordinate.

The original standing-admission models in this directory and in
`specs/quint/warm_point_read/WarmPointRead*.qnt` document the deleted design and
its counterexamples. Their cost theorems describe that model. The installed
read path is mirrored by the production pins in `CanonicalSelection.lean`.

## Verification

```sh
python3 tools/lean/run_lean.py build proofs/lean/warm_point_read \
  --manifest proofs/lean/warm_point_read/theorems.json
python3 specs/proof_mirror_check.py

python3 tools/quint/run_quint.py check \
  specs/quint/warm_point_read/CanonicalPointRead.qnt \
  CanonicalPointReadSafety MatchesReference --verify 6
python3 tools/quint/run_quint.py refute \
  specs/quint/warm_point_read/CanonicalPointRead.qnt \
  ReusesRetiredIncarnation MatchesReference --verify 6
python3 tools/quint/run_quint.py refute \
  specs/quint/warm_point_read/CanonicalPointRead.qnt \
  ReusesStaleDisclosure MatchesReference --verify 6
```

The host court uses 256 seeds by default. Set `WORTH_DST_SEEDS=10000` for a
larger run and `WORTH_DST_TRACE_DIR` to retain ITF observations. The ITF commit
and incarnation labels are local to each trace. The court compares the rows
and actual Relational version against the canonical query and the owner-issued
World observation before encoding those labels.

```sh
python3 tools/quint/run_quint.py trace \
  specs/quint/warm_point_read/CanonicalPointReadTrace.qnt \
  <trace.itf.json>
```
