# Lease-only admission for the warm `session.run` key seed

`WarmSessionPrep.lean` models one warm `session.run` change (milestone
`sqlite-speed-commit-engine`, Phase 4A: warm session commit preparation).

`session.run` derives its automatic idempotency key from four durable
coordinates of the selected branch head: branch name, lifecycle incarnation,
reference generation and selected commit
(`worth-query-host/src/session/auto_key.rs`). It used to get them from a full
selection: admit the occurrence, check the owner, retain an application basis,
and bind the selected program interpretation. Then it dropped everything except
those four values. Probe 0's first preparation step runs the same full
selection again in the same advancement and maps a refusal the same way
(`Request(ProductSelection(_))`). Nothing that can fail runs in between.

The seed now calls `WorthQueryProductEntry::admit_lease`
(`worth-query-execution-query/src/domain_computation/primary_graph/product_operation/context.rs`,
forwarded by `worth-query-execution`). It runs the same foreign-phase,
occurrence-admission and owner checks as `select`, retains no application basis,
binds no program, and returns only the branch lease. Nothing is cached: each
call admits the occurrence again, so the lease always names the current head.

## Run

```
python tools/lean/run_lean.py check specs/lean/warm_session_prep/WarmSessionPrep.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`. The mirror check should report
zero changed ranges among this model's three pins.

## Theorems

| Theorem | Property |
|---|---|
| `admit_of_select` | whenever selection yields a lease, lease admission yields the same lease, so the seed is unchanged |
| `admit_refusal_is_select_refusal` | every lease-admission refusal is selection's refusal |
| `admit_ignores_query_basis` | lease admission depends on no application basis and no program binding |
| `run_equiv` | the whole call (seed, then probe 0's selection) has the same outcome either way. This includes basis and program refusals, which now come from probe 0's selection with the same denial |
| `seed_tracks_head` | a lease admitted after a commit names the new head, so a used head's seed is never repeated |
| `warm_run_saves` | the warm call does one application-basis retention and one program binding fewer |
| `vector_outcomes`, `vector_steps` | a decided warm trace: an owned head, a moved head, a foreign owner and a basis refusal |

The Rust courts check the same properties on the real owners, in
`worth-query-court-decl-host-integration`:

- `certification::runtime_world_branching::selected_product_lifecycle::branch_lease_admission`:
  - `admitted_lease_carries_the_selected_head_coordinates` (equivalence, plus a moved-head twin);
  - `admitted_lease_does_no_query_basis_work`;
  - `admitted_lease_refuses_foreign_and_retired_tokens_as_selection_does` (negative twins).
- `host::application_home::warm_session_run_scaling::warm_session_run_allocations_do_not_grow_with_row_count`
  checks that warm `session.run` allocations at 10x the rows stay within 1.10x.

The existing seed courts in `worth-query-court-decl-host-macros`
(`unified_hard_dx::durable_auto_key_seed_and_exhaustion_courts`) still pin the
seed bit for bit across a Directory Home reopen.
