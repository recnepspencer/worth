# Install-time meaning reused on the warm session path

`InstalledOperationReuse.lean` models two warm `session.run` changes
(milestone `sqlite-speed-commit-engine`, Phase 4: install-time lowering):

- An installed schema reuses each operation it has already installed and
  catalogued (`worth-query-installation/src/application_operation/installed/instance_reuse.rs`).
  `installed_mutation_binding` resolved its operation through
  `from_installed_schema` two to three times per commit, and every call
  re-resolved, recompiled, re-derived graph obligations, re-encoded and
  re-digested the operation contract, then compared the result with the
  catalogue entry it had already registered. The schema instance now
  remembers an installation only after the shared catalogue accepted it and
  reuses it only for the exact requested name and both Rust type identities.
  A rebound schema starts empty; refusals are never remembered. The
  catalogue now retains the operation's own `Arc` backing instead of a copy.
- Signal's built-in resource policy registry is frozen once per process
  (`worth-signal/src/data/resource/policy_registry/registry/mod.rs`). Every
  per-commit Bridge Signal runtime built it twice.

Measured on the `--release` parity probe (`single_row_update`, 1k rows, 20
warm-up and 50 measured commits, both durabilities): 16,921 to 13,747 heap
allocations and 3.10 MB to 2.60 MB allocated per warm commit.

## Run

```
python tools/lean/run_lean.py check specs/lean/installed_operation_reuse/InstalledOperationReuse.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `fast_equiv` | with reuse, the outcome and the catalogue equal the full installation's |
| `fast_inv` | every remembered backing stays what the full installation yields and the catalogue's entry |
| `hit_is_full` | a reuse hit is exactly the full installation's successful outcome |
| `refusal_never_masked`, `refusal_not_remembered` | a refused installation is refused with reuse too and never remembered |
| `type_mismatch_takes_full_installation` | a same-name impostor type pays the full installation and meets its refusal |
| `fresh_instance_takes_full_installation` | a new or rebound schema instance never reuses another instance's installation |
| `warm_hit_cost`, `warm_repeat_cost`, `first_then_warm` | a warm call costs one ordered-map probe, independent of the contract size; after one successful installation every repeat is warm |
| `vector_outcomes`, `vector_steps` | decided trace replayed by the Rust court `installed_operation_reuse_reproduces_the_lean_model_vectors` |
| `builtIn_equiv`, `builtIn_inv`, `builtIn_warm_cost` | the built-in registry is always the one frozen registry; after the first call each call is one shared clone |

The Rust courts check the same properties on the real owners:
`worth-query-installation` `application_schema_tests::installed_operation_reuse`,
`worth-signal` `built_in_registry_is_frozen_once_and_equals_a_fresh_freeze`, and
the allocation ceilings in `worth-query-court-decl-host-integration`
`host::application_home::warm_commit_allocations`.
