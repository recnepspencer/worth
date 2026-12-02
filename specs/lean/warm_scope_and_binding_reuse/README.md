# Warm-commit scope and binding reuse

`WarmScopeAndBindingReuse.lean` models the two stateful reuse boundaries the
warm `session.run` allocation cut introduces (sqlite-speed-commit-engine,
Buckets 1 and 5). The cut's other changes hold no state across calls and need
no model: lease lineages are walked in place instead of collected, a
reservation names its charged lineage prefix by sharing the immutable lease
node, and a run's cancellation sources share their parent's chain instead of
cloning a token list per scope.

- **Mutation binding reuse**
  (`worth-query-installation/src/application_operation/binding/mutation_binding_reuse.rs`).
  `installed_mutation_binding` ran up to three times per commit, each time
  rebuilding `Binding::descriptor()`, comparing it with the catalogue entry and
  reinstalling the principal binding. An installed schema's members and mutation
  catalogue are fixed at construction, so that validation is a pure function of
  the binding type. The schema instance now remembers a binding only after full
  validation succeeded and reuses it only for the exact identity and Rust binding
  type; a rebound schema starts empty and refusals are never remembered.
- **Kernel state cells**
  (`worth-execution/src/backend/meter/kernel_state_pool.rs`). Every admitted
  scope (about 400 per warm commit) allocated a 272-byte
  `Rc<RefCell<KernelState>>`. Each scope still builds its whole state; a
  per-thread pool of at most 32 cells lends only the cell. A cell returns to the
  pool only from its last owner and is vacated first, so nothing a finished
  scope held reaches a later one.

## Run

```
python tools/lean/run_lean.py check specs/lean/warm_scope_and_binding_reuse/WarmScopeAndBindingReuse.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed ranges among this
model's three mirror pins.

## Theorems

| Theorem | Property |
|---|---|
| `fast_equiv`, `fast_inv` | with reuse the lookup outcome equals full validation; remembered bindings stay what full validation yields |
| `refusal_never_masked`, `refusal_not_remembered` | a refused binding is refused with reuse too and never remembered |
| `impostor_takes_full_validation` | a same-identity binding of another Rust type pays full validation |
| `fresh_instance_takes_full_validation` | a new or rebound schema never reuses another instance's binding |
| `warm_hit_cost` | a remembered lookup costs one ordered-map probe, not the descriptor rebuild |
| `binding_vector_outcomes`, `binding_vector_steps` | decided trace replayed by `a_validated_mutation_binding_is_reused_without_masking_an_impostor` |
| `acquire_holds_exactly_the_new_state` | an acquired cell holds exactly the state its scope built, whatever the pool held |
| `acquire_keeps_pool_vacant`, `release_keeps_pool_vacant`, `release_bounded` | every pooled cell is vacant and the pool stays within its bound |
| `shared_cell_not_pooled` | a cell another owner still reaches is never pooled |
| `cell_vector` | decided trace replayed by the `kernel_state_pool` courts |
