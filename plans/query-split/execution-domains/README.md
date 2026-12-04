# Execution domain measurements

The historical reference point is master at `38986f942c`. The source model loads each execution
crate with its own Rust module and import scope, including cross-crate
re-exports. It groups the resolved modules using [the domain order](domain-order.json).
A reference is one source file and one resolved defining item or module.
Unexpanded macros, inferred receiver types, and unresolved paths are outside the
reference count.

| Measurement | Master at `38986f942c` | Step 1 ceiling snapshot |
| --- | ---: | ---: |
| Cross-domain references | 11,706 | 11,686 |
| Cross-domain type references | 7,679 | 7,664 |
| Upward edges | 40 | 40 |
| Upward references | 2,094 | 2,085 |
| Upward type references | 1,912 | 1,904 |
| Kernel upward references | 1,107 | 1,102 |

The gate uses the Step 1 counts to cap each upward edge in
[the coupling baseline](coupling-baseline.json). The order follows the proposed
topology in issue #773. F9 starts at zero and applies when the split introduces
the kernel crate.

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
