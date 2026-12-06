# Cross-branch relational substrate

Two live writers can invoke operations against the same observed head. The
global owner chooses one publication order. An unconditional write uses the
current view when it enters the owner's guard, so two updates to disjoint rows
can both land. A conditional write compares its revision inside that guard
after global authorization, so a denied caller cannot obtain the current
revision through a stale denial. A fresh snapshot from any environment selects
the same completed global history. An already opened snapshot retains its
original selection.

The Quint model separates invocation from settlement, records each completed
write in a journal, and checks row observations against journal prefixes. It
models two tracked keys, one globally granted actor, one actor who can gain a
branch-local grant, and a sandbox that can observe global state. Native
relations between declared members stay within the source's truth class.
`-1` represents an unconditional write and `-2` represents a revision from
another Home. The model projects authorized row changes to counters and assumes
valid actions and successful Native commits. Reads assume current global grants
admit the reader and compare values at the pinned data revision. Index validation,
checkpoint and WAL recovery are exercised by the Rust courts.

Lean proves that any finite publication order preserves agreement with its
serial journal, including arbitrary row keys and revisions. It also proves
that an exact CAS distinguishes Homes, disjoint updates survive, branch grant
changes cannot alter global admission, a sandbox refuses without effects, and
global Native relation targets must declare global placement. The Rust
conformance probe compares real admission outcomes and denial payloads with
the Lean model across Home, revision and posture cases.
[Lean model](../../lean/cross_branch_substrate/GlobalRelationalWorld.lean)

```sh
model=specs/quint/cross_branch_substrate
lean_model=specs/lean/cross_branch_substrate
quint test "$model/GlobalRelationalWorld.qnt" --main=CheckedGlobalRelationalWorld --backend=typescript
python -X utf8 tools/quint/run_quint.py check "$model/GlobalRelationalWorld.qnt" CheckedGlobalRelationalWorld GlobalSubstrateSafety --samples 2000 --steps 16 --verify 6
while read -r mutant invariant; do
  python -X utf8 tools/quint/run_quint.py refute "$model/GlobalRelationalWorldMutants.qnt" "$mutant" "$invariant" --verify 4 || exit 1
done <<'MUTANTS'
CompareBeforePublication ExactCompareAndSet
CompareBeforeAuthorization GlobalOnlyAuthority
AcceptsBranchGrants GlobalOnlyAuthority
SandboxCanPublish SandboxRefusal
ForkReadsItsOriginalHead SharedVisibility
AdmitsCrossTruthEdge TruthSeparation
MUTANTS
python tools/lean/run_lean.py check "$lean_model/GlobalRelationalWorld.lean"
python "$lean_model/check_conformance.py"
python specs/proof_mirror_check.py
```

The court trace uses revision offsets from the initial public snapshot and
identifies two row updates by their independently observed payloads. Snapshots
carry both row observations. A write can omit row observations when its
revision is the returned commit sequence from an overlapping execution.
Replay checks the typed outcome, revision, and any observed row values against
the checked model. Set `WORTH_GLOBAL_SUBSTRATE_ITF` to an output directory when
running the Memory Home court and pass the resulting traces to the repository
replay runner.

```sh
WORTH_GLOBAL_SUBSTRATE_ITF=$(mktemp -d)
export WORTH_GLOBAL_SUBSTRATE_ITF
python scripts/application_build.py cargo nextest run \
  --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-decl-host-integration -E 'test(global_substrate::)'
python -X utf8 tools/quint/run_quint.py trace "$model/GlobalRelationalWorldTrace.qnt" "$WORTH_GLOBAL_SUBSTRATE_ITF"/*.itf.json
```


## Global principal registry

The principal model checks a main branch and a fork that both predate
onboarding. The data read can be pinned while principal admission selects
the current global revision. The model also checks that branch grants leave
global onboarding authority unchanged. Its mutants select branch or pinned
identity, or use a branch grant to admit onboarding.

The registry courts record the public read receipt, the observed global
revision, and the admitted or refused outcome. Replay those observations
against the model with `WORTH_PRINCIPAL_REGISTRY_ITF` set during the courts.

```sh
model=specs/quint/cross_branch_substrate
quint test "$model/PrincipalRegistry.qnt" --main=CheckedPrincipalRegistry --backend=typescript
python -X utf8 tools/quint/run_quint.py check "$model/PrincipalRegistry.qnt" CheckedPrincipalRegistry RegistrySafety --samples 10000 --steps 16 --verify 7
python -X utf8 tools/quint/run_quint.py trace "$model/PrincipalRegistryTrace.qnt" "$WORTH_PRINCIPAL_REGISTRY_ITF"/*.itf.json
```
