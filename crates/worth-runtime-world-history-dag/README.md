# `worth-runtime-world-history-dag`

This crate implements commit generation, parent selection, merge-base and
first-parent reachability, and exclusive history walks. Import these operations
and their types through `worth_runtime_world_history_dag::facade`.

`RetainedHistory` supplies commit ordinals, generations, and ordered parent
edges from the caller's retained view. A root has generation zero and each
successor is one generation above its newest parent. A walk reports a typed
denial when a required commit is missing or the visit budget is exhausted.
World provides that view from its history catalog and owns request metering,
retention, branch admission, and publication.

Run the independent set-oracle and parent-selection tests with
`cargo nextest run -p worth-runtime-world-history-dag --lib`. Set
`WORTH_SEMANTIC_GIT_TRACE_DIR` to an existing directory to emit the same
`merge_base.ndjson` and `parent_edges.ndjson` traces for Lean conformance.
The Verus suite checks the production bodies in `src/dag`.
