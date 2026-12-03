# Remembered journal head headers

`JournalHeadMemo.lean` models the ordered-journal head memo
(`worth-store/src/physical_runtime/ordered_journal/head_memo.rs`). A bundle
used to read every journal's head record back from storage to frame its
successor; a completed bundle now remembers each journal's committed head
header, keyed by the head's persisted record identity, and the next plan uses
it only when the selected head anchor names exactly that record. Taking it
removes it, a completed bundle replaces it, and reopen starts empty.

## Run

```
python tools/lean/run_lean.py check specs/lean/journal_head_memo/JournalHeadMemo.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `stepM_inv` | every remembered header is the header its record decodes to |
| `run_equiv`, `cold_run_equiv` | memoized and read-every-head runs answer every plan with the same header over any interleaving of persists, commits, plans and reopens |
| `remembered_plan_reads_nothing`, `commit_then_plan_reads_nothing` | a plan on the head the last completed bundle committed reads no record |
| `stale_anchor_reads_and_keeps` | a plan on any other head reads its record and leaves the memo unchanged |
| `vectorTrace_reads`, `vectorTrace_out` | decided trace replayed by the Rust court `head_memo_reproduces_the_lean_model_vectors` |

The court `a_bundle_framed_on_a_chained_bundle_head_keeps_every_jump_pointer`
checks the Rust realization of `commit` (`decoded_as`) against media: bundles
framed on remembered chained heads keep every jump pointer, before and after
recovery.
