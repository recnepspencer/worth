Preparation reborrows the admitted Source and original request through
a callback. The prepared object must belong to this invocation, audience
and observation.

```compile_fail
use worth_relational::facade::runtime::{
    CustomInvariantScopePlanner, PreparedManagedIndexSourceRead,
};
fn full(planner: &CustomInvariantScopePlanner<'_>, prepared: &PreparedManagedIndexSourceRead) {
    let _ = planner.consume_managed_index_source(prepared, |source, _| source);
}
```

The preparation callback can consume the Source within the loan:

```
use worth_relational::facade::runtime::{
    CustomInvariantScopePlanner, PreparedManagedIndexSourceRead,
};
fn delta(planner: &CustomInvariantScopePlanner<'_>, prepared: &PreparedManagedIndexSourceRead) {
    let _ = planner.consume_managed_index_source(prepared, |source, _| source.proposed_root().is_ok());
}
```
