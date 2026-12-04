# ReBAC transitive reachability, `throughAll`, and branch-pruning proofs (Issue #614)

`RebacReachability.lean` proves the core soundness properties for bounded
transitive ReBAC traversal, non-vacuous fail-closed universal steps
(`throughAll`), deny precedence, and dead-branch outsider short-circuiting.

- Transitive and universal paths may deny. A transitive deny observation
  refuses if its bounded search has not established saturation. Strict
  traversal seeds the closure from the one-hop neighborhood.
- The ordered scope index seeks strictly after the cursor and takes the
  bounded prefix. The remainder supplies the next page.
- Point-vs-batch agreement. Subject reach enumerates with the forward walk
  (`path_evaluation::admitted::reach`); point checks (#777) are target-anchored
  and apply the same steps over recorded edges (`admitted/anchored/recorded.rs`);
  a path whose transitive steps must saturate keeps the forward walk.
  Agreement is certified by the randomized differential courts
  `crates/worth-court-relational-certification/.../authorization_reachability_oracle.rs`
  (decision, against an independent brute-force evaluator) and
  `.../relational/point_check/equivalence.rs` (decision and least witness,
  against an independent model and subject reach).
- The fork ceiling. Its roster is Verus-proved in
  `fork_ceiling/roster/mod.rs` and modeled in
  `proofs/lean/semantic_git/SemanticGit/ForkGrantCeiling.lean`.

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
| `transitive_deny_dominates_allow` | A reachable transitive prohibition precludes grants even when the configured depth is shorter than a witness |
| `keyset_seek_complete` / `keyset_page_ordered` / `keyset_page_complete` / `keyset_pages_disjoint` | The seek excludes exactly the prefix through the cursor, and the bounded ordered page partitions the suffix without overlaps |
| `keyset_resume_at_last` | Seeking after the previous page’s last key returns precisely the unserved tail |
| `revocation_no_escalation` | Removing allow edges or adding deny paths never escalates access |
| `transRefl_reverse_iff` / `forward_reverse_equiv` | Bounded transitive closure and multi-hop chains are equivalent under forward and reverse traversal |
| `outsider_short_circuit_sound` | Empty allow reachability soundly prunes all deny paths and key reads |
