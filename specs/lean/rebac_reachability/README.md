# ReBAC transitive reachability, `throughAll`, and branch-pruning proofs (Issue #614)

`RebacReachability.lean` proves the core soundness properties for bounded
transitive ReBAC traversal, non-vacuous fail-closed universal steps
(`throughAll`), deny precedence, and dead-branch outsider short-circuiting.

What it does not claim:

- Point-vs-batch agreement. Subject reach enumerates with the forward walk
  (`path_evaluation::admitted::reach`); point checks (#777) are target-anchored
  and apply the same steps over recorded edges (`admitted/anchored/recorded.rs`).
  Agreement is certified by the randomized differential courts
  `crates/worth-court-relational-certification/.../authorization_reachability_oracle.rs`
  (decision, against an independent brute-force evaluator) and
  `.../relational/point_check/equivalence.rs` (decision and least witness,
  against an independent model and subject reach).
- The fork ceiling. Its roster is Verus-proved in
  `fork_ceiling/roster/mod.rs` and modeled in
  `proofs/lean/semantic_git/SemanticGit/ForkGrantCeiling.lean`.
- Deny paths with transitive or `all` steps. They are refused at declaration
  and plan validation (they could stop matching and let an allow grant), so
  `unless_dominance` only has to cover single-hop deny paths.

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
| `transRefl_reverse_iff` / `forward_reverse_equiv` | Bounded transitive closure and multi-hop chains are equivalent under forward and reverse traversal |
| `outsider_short_circuit_sound` | Empty allow reachability soundly prunes all deny paths and key reads |
