# Installed operation meanings confirmed once per schema record

`ConfirmedOperationMeanings.lean` models one warm-commit change in
`worth-query-installation`:

- `validate_application_operation` runs on every warm commit through the
  operation admission checks in `worth-query-execution-query`, and its last step,
  `meaning_matches`, recompiled the installed operation's portable contract,
  re-resolved its operation compilation, re-installed its graph reads (each
  native projection contract re-canonicalized and re-digested) and
  recompiled its contracts, only to compare them with the contracts the
  operation already carries.
- A package index's schema record now holds `ConfirmedOperationMeanings`
  (`application_operation/installed/meaning_reuse.rs`): per operation name,
  the one installed backing whose meaning that record last confirmed. The
  record's declaration and the backing are both immutable, so the answer for
  that pair is fixed. A hit requires the exact backing (`Arc::ptr_eq`; the
  record holds the `Arc`, so its address cannot be reused). Refusals are never
  remembered, a newer backing of the same name replaces the slot, and a
  rebuilt record starts empty. Every check before the meaning step (runtime,
  generation, schema presence, package identity, authority seal) still runs
  on every call.

## Run

```
python tools/lean/run_lean.py check specs/lean/confirmed_operation_meanings/ConfirmedOperationMeanings.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `fast_equiv` | with the memo, the answer equals the full recompile-and-compare |
| `fast_inv` | every remembered backing stays confirmed by its record and sits under its own name |
| `refusal_not_remembered` | a refused meaning never changes the memo |
| `fresh_inv`, `fresh_takes_full_check` | a new or rebuilt record starts empty and pays the full check |
| `one_backing_per_name` | confirming a backing evicts any other backing of that name |
| `warm_hit_cost`, `first_then_warm` | a hit costs one ordered-map probe, independent of the contract size; after one confirmation every repeat is a hit |
| `vector_outcomes`, `vector_confirms`, `vector_steps`, `vector_eviction` | decided trace replayed by the Rust court `confirmed_operation_meanings_reproduce_the_lean_model_vectors` |

The Rust court is `worth-query-installation`
`application_schema_tests::confirmed_operation_meanings`; the warm-commit
allocation ceiling is `worth-query-court-decl-host-integration`
`host::application_home::warm_commit_allocations`.
