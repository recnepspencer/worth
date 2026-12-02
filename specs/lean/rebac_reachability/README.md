# ReBAC transitive reachability, `throughAll`, and branch-pruning proofs (Issue #614)

`RebacReachability.lean` proves the core soundness properties for bounded
transitive ReBAC traversal, non-vacuous fail-closed universal steps
(`throughAll`), single-pass reverse/subject reachability, dead-branch outsider
short-circuiting, branch-pruned `lookup_resources`, and fork-ceiling
intersection.

## Run

```
python3 tools/lean/run_lean.py check specs/lean/rebac_reachability/RebacReachability.lean
python3 specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` (zero `sorry`, no axioms outside
`propext`, `Classical.choice`, `Quot.sound`) and all `proof-mirror:` SHA-256
ranges matching.

## Theorems

| Theorem | Property |
|---|---|
| `step_monotone` / `iterReach_monotone` / `iterReach_monotone_rel` | Single-hop and bounded transitive reachability are monotone in frontier and graph edges |
| `iterReach_increasing` | Increasing the finite depth bound never shrinks reachable scopes |
| `lfp_stabilizes` | Once a round discovers no new entity, every deeper bound stabilizes identically (cycle-safe early stop) |
| `strict_emits_on_self_loop` / `strict_isolated_not_emitted` | Strict transitive steps (`1..=max_depth`) emit `start` only via a real cycle, never for isolated nodes |
| `throughAll_vacuous_fails_closed` | Empty predecessor set always fails closed |
| `throughAll_monotone` | `throughAll` is monotone in its prior frontier |
| `throughAll_revoked_by_new_unsatisfied_predecessor` | Adding a new unsatisfied predecessor revokes `throughAll` |
| `evalStep_monotone` / `evalStepsFrom_empty` | Every lowered traversal step is monotone and preserves empty frontiers |
| `unless_dominance` | Matching deny paths always dominate allow paths |
| `revocation_no_escalation` | Removing allow edges or adding deny paths never escalates access |
| `subject_reach_equiv` | Single-pass `subjectReach` matches point-by-point `policyAllowed` on every scope |
| `transRefl_reverse_iff` / `forward_reverse_equiv` | Bounded transitive closure and multi-hop chains are equivalent under forward and reverse traversal |
| `outsider_short_circuit_sound` | Empty allow reachability soundly prunes all deny paths and candidate lookups |
| `branch_pruning_sound` | Reading keys only on `subjectReach ∩ T` equals scanning `T` under `policyAllowed` |
| `fork_ceiling_intersection_sound` | Intersecting fork and ceiling reach sets matches point-by-point fork admission |
