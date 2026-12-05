# Warm point read execution

`WarmPointReadExecution.lean` models the shared installed graph participation
names on the canonical Query point read (#747 Part 4). A runtime installs its
graph participation once; its authority and provider names never change while
it serves. `PrimaryGraphParticipationCustody` builds one shared copy of each.
Every read's admitted plan (and so its receipt), its graph-work session and its
governance binding hold those shared names. The binding also holds the
session's branch coordinate rather than a copy of its name. The model proves
that each read still names exactly what the per-read copies named, so warm and
cold receipts, sessions and bindings are unchanged. It proves that
`matches_session` decides the same on the relational branches every graph-work
session holds, and that the names cost no allocation per read.

| Site | Before (`68f48b0b37`) | After |
|---|---|---|
| Plan `graph_authority_identity` (`admission/finish.rs`, `finish/prepared_permission.rs`) | `to_string` per read: 1 allocation | `Arc::clone` of the custody's name: 0 |
| Plan `provider_identity` (same sites) | `to_string` per read: 1 allocation | `Arc::clone`: 0 |
| Graph-work session `provider` (`graph_obligation/session.rs`) | `to_owned` per read: 1 allocation | `Arc::clone` of the custody's name: 0 |
| Governance binding `provider` (`decision/binding.rs`) | `to_string` per read: 1 allocation | `Arc::clone` of the session's: 0 |
| Governance binding `branch` (`decision/binding.rs`) | `BranchId` clone per read: 1 allocation | `TruthBranchIdentity` clone (shared `Arc<BranchId>`): 0 |

## Run

```
python tools/lean/run_lean.py check specs/lean/warm_point_read_execution/WarmPointReadExecution.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry`, no warning and no axiom
outside `propext`, `Classical.choice` and `Quot.sound`; zero changed ranges.

## Theorems

- Equivalence: `plan_names_equal`, `session_name_equal`,
  `governance_names_equal`, `read_names_equal`, `receipt_names_equal`,
  `warm_receipt_eq_cold`, `matches_after_iff_before`, `charge_equal`.
- Cost: `read_allocates_no_names`, `read_saves_five`,
  `reads_allocate_no_names`, `reads_save_five_each`,
  `installed_once_then_free`.
- Mutants: `mutant_foreign_share_changes_receipt`,
  `mutant_no_branch_check_accepts_other_branch`.
