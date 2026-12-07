# Output demand protocol

`OutputDemand.qnt` projects the current row of one semantic source with two
interested callers, one prerequisite row, and one retained source. The Rust
registry keeps distinct observation-generation keys and stops older same-source
rows when a restoration replaces them. The registry court checks row retirement,
exact settlement handoff and deferral while an older generation holds an
advance. The phases and observation stages
follow `application_output_demand/registry.rs` and `registry/row_stage.rs`.
Admission distinguishes Ordinary, Required and Recovery. A publication
checkpoint, request-local driver and process-local source attachment each have
their own lifetime. Crash discards volatile interests and claims. Reopen can
readmit the durable source and publication using the identity checks at the
owner boundary. The model abstracts the full runtime, producer, schema, query
and source identity checks as family and identity comparisons.

The stage `Ready` records receipt delivery/readiness in the registry.
Certification at a selected observation is a later action. For example, a
producer can publish an aspect that its source read recorded as absent. The
registry holds the resulting Ready receipt while certification refuses it as
superseded. `RawReadyCurrent` captures the stronger claim about the registry
stage and has a counterexample with all rules enabled. The existing own-effect absence court specifies this distinction in its
`assert_born_stale_absence_for_test` assertions.

| Protected property | Rule | Rust owner | Mutant module |
|---|---|---|---|
| `SingleDriver` | `SINGLE_DRIVER` | `registry/progression.rs::begin_record`, `registry/progression/checkpoint_finish.rs` | `CompetingDrivers` |
| `ReadyRequiresCurrentOutput` | `READY_REQUIRES_CURRENT_OUTPUT` | `registry/row_stage.rs`, `producer/demand/checkpoint_delivery.rs`, `producer/demand/progression/validated/ready.rs::certify_ready` | `PrematureReady` |
| `CleanupRespectsInterests` | `CLEANUP_RESPECTS_INTERESTS` | `registry/cleanup/terminal.rs::take_terminal_cleanup_step` | `InterestedCleanup` |
| `RequiredKeepsPrerequisites` | `REQUIRED_KEEPS_PREREQUISITES` | `registry/prerequisite_claims.rs`, `registry/required_work.rs`, `registry/cleanup/terminal.rs` | `UnheldPrerequisite` |
| `ReadmissionChecksIdentity` | `READMISSION_CHECKS_IDENTITY` | `registry/source_custody/cold_readmission.rs`, `producer/execution/source_readmission.rs`, `producer/demand/progression/rejoin.rs` | `ForeignReadmission` |

`Safety` is the conjunction, checked with `--verify 10`. Each mutant turns off
one rule and is checked against that rule's property at the same depth.

`OutputDemandProgress.qnt` checks `BoundedProgress` with **`--verify 6`**.
The admission transition is followed by at most five steps to `Output` or
`Failed` with a retained caller, a driver that keeps taking enabled progress
steps, at most one prerequisite completion, and a fixed external head.
`UnattendedProgress` exposes the stronger head-only claim's counterexample.
For example, a request-local denial can return Running to Scheduled, so new
callers can repeatedly interrupt progress at the same head. The bound covers
protocol transitions in this finite model. It gives no scheduler or wall-clock
deadline and makes no claim about arbitrary prerequisite depth.

`RestoredCheckpoint` starts with an idle Ready after workspace undo has
displaced its publication while retaining the same semantic source. The first
advance admits the verified checkpoint, and the second certifies the new Ready
without changing the selected head. `StaleSemanticJoin` leaves the stale Ready
in place on refresh and violates the same bound.

## Verify and replay

```sh
spec=specs/quint/output_demand
python3 tools/quint/run_quint.py check "$spec/OutputDemand.qnt" OutputDemandSafety Safety --verify 10
python3 tools/quint/run_quint.py check "$spec/OutputDemandProgress.qnt" DrivenProgress BoundedProgress --verify 6
python3 tools/quint/run_quint.py check "$spec/OutputDemandProgress.qnt" RestoredCheckpoint RestoredReadyProgress --verify 3
python3 tools/quint/run_quint.py refute "$spec/OutputDemandProgress.qnt" StaleSemanticJoin RestoredReadyProgress --verify 3
while read -r mutant invariant; do
  python3 tools/quint/run_quint.py refute "$spec/OutputDemandMutants.qnt" "$mutant" "$invariant" --verify 10 || exit 1
done <<'MUTANTS'
CompetingDrivers SingleDriver
PrematureReady ReadyRequiresCurrentOutput
InterestedCleanup CleanupRespectsInterests
UnheldPrerequisite RequiredKeepsPrerequisites
ForeignReadmission ReadmissionChecksIdentity
MUTANTS
python3 tools/quint/run_quint.py refute "$spec/OutputDemand.qnt" OutputDemandSafety RawReadyCurrent --verify 10
python3 tools/quint/run_quint.py refute "$spec/OutputDemandProgress.qnt" UnattendedProgress BoundedProgress --verify 6
```

The demand court emits ITF snapshots from two existing scenarios. The selected
execution court contributes one request-local stop and one terminal stop. The
published-take court records an authentic publication, a competing checkpoint
claim and restoration of that checkpoint. Replay checks registry phase, row
stage, interest count, prerequisite count and published receipt presence. Caller
labels 1 and 2 name the two actual handles within each trace. The model's
progress monitor and revision abstraction are outside the trace projection.

```sh
trace_dir=$(mktemp -d)
WORTH_OUTPUT_DEMAND_ITF_DIR="$trace_dir" \
  cargo nextest run -j 4 --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-execution-primary-graph-application-output-demand
python3 tools/quint/run_quint.py trace specs/quint/output_demand/OutputDemandTrace.qnt "$trace_dir"/*.itf.json
```

The trace observer is compiled into the court. Quint runs separately from
Cargo and the normal `./loop edit` compile closure.
