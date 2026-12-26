import PostCheckpointEquivalence

/-!
# RelationalSignal root module

Re-exports `PostCheckpointEquivalence`.
-/

/- Assumptions & Code-Path Map
System guarantee: `RelationalSignal` packages the post-checkpoint settlement
equivalence theorems over the unified paged `BranchDerived` representation.

Assumptions:
  A1 See `PostCheckpointEquivalence.lean` for the code-path map covering
     crates/worth-signal/src/graph/commit.rs (`Marking`) and
     crates/worth-relational/src/derived/checkpoint.rs (`put_heads`, `take_heads`).
-/
