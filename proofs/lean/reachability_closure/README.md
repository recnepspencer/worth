# Maintained reachability closure: insertion and delete-and-rederive (#777)

Lean 4 proofs for the closure kernel of the `RelationReachability` derived
index (`crates/worth-relational-branch/src/indexes/data/relation_reachability/`).
The closure stores a pair `(x, y)` iff `y` is reachable from `x` in one or
more steps over the closure graph's edges. Each edge transition must keep
`closure = reach(graph)`, cycles included.

- Toolchain: `leanprover/lean4:v4.36.0`, no dependencies, zero `sorry`,
  `admit` or `native_decide`, `allowed_axioms: []`.
- Pins: `Insert.lean` and `Delete.lean` carry `proof-mirror:` SHA-256 pins
  to the kernel's `apply_relations`, `insert_edge`, `delete_edge`,
  `rederive_column`, `write_pair`, `remove_pair` and `ReachabilityEdges::set`.
- Commit shape: `apply_relations` applies every closure-edge deletion of a
  commit before any insertion, each over exactly the edge set the model
  step names (a relation moved to new endpoints is one deletion, then one
  insertion). The conformance trace records every one of these steps,
  moves and multi-relation commits included.
- Capacity is outside the model on purpose: it never changes what a step
  computes, only whether the commit is kept. Depth is judged after the last
  step over every pair written deeper than the limit; pairs are judged as
  they are written, which is the same verdict because the deletion phase
  never holds more pairs than the closure it started from and the insertion
  phase only adds. A refused commit discards the whole prepared state, so an
  accepted commit's closure is exactly the model's.

## Commands

```bash
python tools/lean/run_lean.py build proofs/lean/reachability_closure \
  --manifest proofs/lean/reachability_closure/theorems.json
python specs/proof_mirror_check.py

# Rust <-> model conformance
WORTH_REACHABILITY_TRACE=/tmp/reach.ndjson \
  cargo test -p worth-relational-branch --lib relation_reachability
(cd proofs/lean/reachability_closure && lake exe conformance /tmp/reach.ndjson)
```

## Theorems

| Module | Theorem | Property |
|---|---|---|
| `Insert` | `insert_closure` | Old closure plus `Through C u v` represents the graph with `u -> v` added. |
| `Delete` | `avoids_or_through` | An old path avoids the cut edge or joins a candidate pair. |
| `Delete` | `delete_closure` | Survivors plus the least re-derived candidates represent the graph without `u -> v`. |
| `Executable` | `insertStep_closure` | The executable insertion keeps `closure = reach(graph)`. |
| `Executable` | `rederive_sound` | Every re-derivation iterate holds only re-derived candidates. |
| `Executable` | `deleteStep_closure` | A settled executable delete-and-rederive keeps `closure = reach(graph)`. |
| `Witnesses` | `survivors_alone_drop_an_alternative_path` | Skipping re-derivation loses a pair a diamond's other side still joins. |
| `Witnesses` | `cycle_candidates_support_each_other` | Candidates on a cut cycle support each other, yet none is reachable: re-derivation must be least, not support-counted. |

## Conformance

`Conformance.lean` (`lake exe conformance <trace>`) checks every transition
the Rust differential test traces: the closure before is the closure of its
edges, an insertion's result equals `insertStep`, a deletion's result equals
`deleteStep` with a settled iterate, and every stored distance is the
breadth-first shortest distance after the step. The distance check is
computational: distances are not part of the closure theorems; the Rust
differential test (incremental equals rebuild) covers them as well.

Mutant check: making `delete_edge` skip `rederive_column` fails both the Rust
differential test and the conformance checker
(`step 6: the delete of (1, 2) disagrees with the model`).
