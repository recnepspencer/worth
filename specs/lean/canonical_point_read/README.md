# Canonical warm point read

`CanonicalPointRead.lean` models the canonical Query point read's warm path
(#747). There is one read engine. A warm read either reuses the security
decision its plan admitted on the exact registered snapshot it reads
(`exact_public_access` in `authorized_read/validation.rs`), or it runs the full
cold admission. The model proves that composition is the cold canonical read,
that reuse fails closed, and that the warm path's Query-owned cost does not
depend on the row count. It also covers the shared observed-source Query name
(`one_shot/outcome.rs`, built once in `binding/compilation.rs`).

| Site | Before (`0d77c0f998`) | After |
|---|---|---|
| Observed-source `query_identifier` (`complete_one_shot_with_capture`) | `Arc::new(name.to_owned())` per completed read: 2 allocations | `Arc::clone` of the installed Query's `shared_name`: 0 allocations |

## Run

```
python tools/lean/run_lean.py check specs/lean/canonical_point_read/CanonicalPointRead.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry`, no warning and no axiom
outside `propext`, `Classical.choice` and `Quot.sound`; zero changed ranges.

## Theorems

- Equivalence: `eligible_of`, `eligible_reads_its_basis`, `warm_equiv_cold`.
- Fail closed: `not_eligible_of_ne`, `fail_closed_incarnation`,
  `fail_closed_head_move`, `fail_closed_wrong_branch`, `fail_closed_pin`,
  `fail_closed_revocation`, `fail_closed_disclosure`, `fail_closed_history`,
  `fail_closed_expiry`, `fail_closed_foreign_security`, `refused_is_cold`,
  `missing_key_same_outcome`, `wrong_branch_same_outcome`.
- Cost: `warm_steps_bound`, `warm_independent_of_rows`,
  `warm_allocates_nothing`, `shared_name_equal`,
  `shared_name_allocates_nothing`, `shared_name_saves_two`.
- Mutants: `mutant_no_basis_check_serves_a_moved_head`,
  `mutant_no_exact_check_reads_after_revocation`,
  `mutant_no_expiry_check_reads_after_expiry`,
  `mutant_no_history_check_skips_the_cutoff`, `mutant_per_source_name_grows`.

## Rust courts

In `workspaces/worth-query/crates/worth-query-court-decl-host-integration/tests/worth_query_court_decl_host_integration/host/application_home/`:

- `warm_point_read_allocations.rs`: allocations per warm read are flat from
  1k to 10k rows and across 10× checkpoint history (≤ 1.10×).
- `warm_point_read_admission/twins.rs`: a missing key and a retired branch get the
  cold read's typed outcome on a warm request.
- `warm_point_read_determinism.rs` and `warm_point_read_admission.rs`: branch
  delete and recreate under the same name, pinned versus live head, and
  revocation of live and pinned reads, checked against the cold one-shot oracle.

In `workspaces/worth-query/crates/worth-query-installation/src/application_query/tests/installed_identity.rs`,
equivalent installed handles share one `shared_name` `Arc`, equal to `name()`.
