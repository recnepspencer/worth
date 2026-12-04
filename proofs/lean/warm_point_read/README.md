# Canonical point reads

Ordinary and repeated point reads share Query admission, Native snapshot
projection, disclosure, and receipt construction. Installed bindings and
reviewed graph work can be reused across requests. Each request selects its World
occurrence, checks authentication and any fork ceiling, and evaluates applicable
ReBAC requirements. Native projection and S8 disclosure run on every read.

A runtime may carry one successful principal mapping to another live read. The
key includes the runtime, exact World occurrence and committed head, component
basis, principal identity and binding, and installed query. A hit requires the
selected Native snapshot to remain readable and World to confirm the exact head.
Pinned requests resolve their principal independently. Inside one read, the
public principal-only plan carries the admission facts into execution only when
fresh security admission returns the same registered snapshot.

`CanonicalSelection.lean` and `CanonicalPointRead.qnt` model the two coordinates
of a retained read. The World occurrence includes the lifecycle incarnation,
and the retained data coordinate identifies one commit in that occurrence.
Undo and redo can move a live head independently of a retained observation.
A principal or grant can be revoked and policy can refuse or restrict a read
while the caller holds the historical coordinate.

The production pins in `CanonicalSelection.lean` cover the shared occurrence
check and its callers. Single reads and retained batches reject a historical
pin from a different occurrence before using its data basis.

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
python3 tools/quint/run_quint.py refute \
  specs/quint/warm_point_read/CanonicalPointRead.qnt \
  ReusesRevokedPrincipal MatchesReference --verify 6
```

Each seeded host court uses 256 seeds by default. Set `WORTH_DST_SEEDS=10000` for a
larger run and `WORTH_DST_TRACE_DIR` to retain ITF observations. The ITF commit
and incarnation labels are local to each trace. The court compares the rows
and actual Relational version against the canonical query and the owner-issued
World observation before encoding those labels.

```sh
python3 tools/quint/run_quint.py trace \
  specs/quint/warm_point_read/CanonicalPointReadTrace.qnt \
  <trace.itf.json>
```
