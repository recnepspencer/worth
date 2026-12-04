# Execution domain measurements

The baseline is master at `38986f942c`. The source model loads each execution
crate with its own Rust module and import scope, including cross-crate
re-exports. It groups the resolved modules using [the domain order](domain-order.json).
A reference is one source file and one resolved defining item or module.
Unexpanded macros, inferred receiver types, and unresolved paths are outside the
reference count.

The merged tree has 11,706 cross-domain references, including 7,679 type
references. Forty upward edges carry 2,094 references, including 1,912 type
references. The kernel accounts for 1,107 upward references. The gate compares
each upward edge with its ceiling in [the coupling baseline](coupling-baseline.json).
The order follows the proposed topology in issue #773. The named kernel crate
does not exist yet, so F9 starts at zero and applies when that crate appears.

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
