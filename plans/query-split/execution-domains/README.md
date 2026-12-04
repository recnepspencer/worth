# Execution domain measurements

The historical reference point is master at `38986f942c`. The source model loads each execution
crate with its own Rust module and import scope, including cross-crate
re-exports. It groups the resolved modules using [the domain order](domain-order.json).
A reference is one source file and one resolved defining item or module.
Unexpanded macros, inferred receiver types, and unresolved paths are outside the
reference count.

| Measurement | Master at `38986f942c` | Step 1 at `03f4c3e681` | Vocabulary moves |
| --- | ---: | ---: | ---: |
| Cross-domain references | 11,706 | 11,686 | 12,527 |
| Cross-domain type references | 7,679 | 7,664 | 8,543 |
| Upward edges | 40 | 40 | 38 |
| Upward references | 2,094 | 2,085 | 1,943 |
| Upward type references | 1,912 | 1,904 | 1,763 |
| Kernel upward references | 1,107 | 1,102 | 1,033 |

| Ratchet | Step 1 | After vocabulary moves |
| --- | ---: | ---: |
| F1 Split modules | 47 | 47 |
| F2 Source twins | 0 | 0 |
| F3 Cross-crate trait implementations | 94 | 94 |
| F4 Erasure and downcasts | 623 | 623 |
| F5 Forwarding | 480 | 480 |
| F6 Cross-crate re-exports | 2,608 | 2,558 |
| F7 Unreachable public items | 1,367 | 1,367 |
| F8 Compatibility mechanisms | 15 | 15 |
| F9 Kernel feature names | 0 | 0 |

The gate caps each upward edge using [the coupling baseline](coupling-baseline.json).
Direct owner imports also make more downward references visible to the source
model. F9 applies when the split introduces the kernel crate.

## Vocabulary placements

| Previous owner | Destination | Declarations moved |
| --- | --- | ---: |
| Runtime request opening, feature layers | Execution contracts | 15 |
| Attempt runtime and feature modules | Attempt provider, authored resolution, elevation closure, and workflow observation | 7 |
| Lineage feature modules | Lineage handler outcomes, commit and dispatch vocabulary, traversal denials, read vocabulary, and output lineage | 15 |
| Query application discovery | Workflow observation | 1 |
| **Total** | | **38** |

The advancement denial now shares the resource and interruption vocabulary in
execution contracts. The advancement phase is already owned by execution runtime.
Its sealed request custody remains there and execution callers use its owning
facade. Handler outcomes live with the handler contract. Their concrete denial
conversions still preserve the original error source. Attempt retirement uses
its concrete denial directly and drops the second name.

The 195-type estimate in #773 came from identifier matching on an earlier
revision. The Step 1 graph resolves upward references to 416 structs, 124 enums,
and nine type aliases. This candidate set includes facade exports and types
that carry phase, recovery, or allocation custody. The remaining Step 2 inventory needs further review against those
owners. In particular, the composition-level Home retirement denial carries
feature-specific causes. The output-demand denial carries native cleanup and the
denial kind carries feature-specific evidence. Moving either as a unit requires
lower contracts for that evidence and custody.

[The frozen commit list](churn-commits.txt) includes execution family edits
from November 22, 2026 UTC onward and excludes commits that changed more than
150 files. The replay measures reuse in the four horizontal execution crates.
Changes to a substrate crate still reach the layers that depend on it.
[The before score](churn-baseline.json) is a median of zero reusable
production lines, with 198 full recompiles across 306 commits (64.71%).
[Edit reach](edit-reach-baseline.json) records the affected packages for each
execution crate in every measured workspace.

Run the following from the source revision being measured.

```sh
python3 scripts/query_split/module_coupling.py domains workspaces/worth-query/crates \
    plans/query-split/execution-domains/domain-order.json --out /tmp/execution-coupling.json
python3 scripts/query_split/churn_replay.py score --execution-family \
    plans/query-split/execution-domains/churn-commits.txt --out /tmp/execution-churn
python3 scripts/query_split/structural_measures.py --execution-family --out /tmp/execution-structure
cargo run --manifest-path tools/boundary-check/Cargo.toml -- execution-baseline --root .
```
