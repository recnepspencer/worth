# Touched-scoped live-record sidecar scan

`SidecarScanScope.lean` models which partitions the `LiveRecordRequiresSidecar`
commit invariant inspects
(`worth-relational-mutation/src/validation/engine/evaluator/record_surface_rules/live_record_sidecars.rs`).
The scan used to enumerate every world partition twice even when the proposal
carried its touched partition list. Every ordinary application commit issues a
fresh partition, so that enumeration grew with commit history. The scan now
visits the touched list directly and keeps world discovery only for sources
without one.

## Run

```
python tools/lean/run_lean.py check specs/lean/sidecar_scan_scope/SidecarScanScope.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `untouched_list_scope_is_reference` | without a touched list, the scoped and reference scans agree |
| `touched_scope_scans_reference_partitions` | with a touched list, both scans inspect exactly the same partitions, given the `touched_partition_ids` contract |
| `touched_visits_are_list_bounded` | with a list naming only world partitions, the scan visits each listed id once, independent of world size |
| `reference_visits_world` | the reference visited at least every world partition |

The `decide` vectors at the end mirror the Rust unit court
`live_record_sidecars/scan_scope_tests.rs`.
