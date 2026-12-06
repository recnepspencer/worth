# Committed roots without a staged selection tail

`CommittedRootSelectionTail.lean` models what a WAL-first commit stages and
what the checkpoint that publishes its chain writes
(`worth-store/src/physical_runtime/record_serving/publication/`).

A successor root's *selection tail* is its previous-selector candidate,
current-selector candidate and catalog candidate. No reader, planner or
recovery path reads a tail before it is on media, and a checkpoint only ever
writes the published root's tail; an intermediate committed root is never
selected. On master (`55ad3c3554`) every WAL-first commit still encoded and
staged its tail as three dirty resident frames (retain, CRC verify, SHA-256),
checkpoint discarded every tail but the last, and when intermediate roots
stayed unwritten it decoded the published selectors and re-encoded them
linked to the retained root (`relink_to_retained_root`).

Now a WAL-first commit stages only what readers of its committed root reach
(`PublicationPlan::committed_root_frame_set`: manifests and the root
manifest). The committed delta carries a `RootSelectionTail` descriptor
(store identity, format, catalog publication, generation), and checkpoint
encodes the one tail it writes with `RootSelectionTail::linked_to(retained)`.
The decode-and-relink path is gone: per-commit publication and checkpoint use
the same encoder. Staged frames also no longer carry a SHA-256 digest; only a
data frame's WAL effect settlement consumes one, and it carries the digest
its WAL basis computed over the same stamped bytes
(`stage_wal_bound_frame`; `RetainedCopyProof`'s
`basis_digest_is_resident_digest`), so staging computes none. No WAL, checkpoint or
on-media format changes.

Measured on the `--release` `worth_sqlite_parity_probe` (`single_row_update`,
1,000 rows, `normal`, Ryzen 7 9700X, Windows 11; medians of 200-commit
windows from alternating base/after runs with temporary stage timers, since
removed). Staging the committed root (`stage_root_candidate`) fell from 80 to
69 µs (3 runs, default cadence) and from 110 to 82 µs (3 runs, a 96-entry
checkpoint trigger holding chain lengths equal, under concurrent machine
load). Of that, the unread root/manifest SHA-256 accounted for 15–19 µs (now
0) and the staged tail for 5–6 µs. Root planning is unchanged; its run-to-run
spread (±40 µs) bounds what end-to-end p50 can show, and p50 moved within
noise. Each WAL-first commit holds three fewer dirty frames, so with
synchronous maintenance the backlog bound published 11–12 times per 400
commits instead of 14, and mean commit latency fell from 32.5 to 30.0 ms.
Allocations per commit are unchanged (3,806).

## Run

```
python tools/lean/run_lean.py check specs/lean/committed_root_selection_tail/CommittedRootSelectionTail.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `checkpoint_writes_match_eager` | for every well-formed chain over a nonzero durable root and every retained root from the durable root to below the published one, the lazy checkpoint writes exactly the eager checkpoint's frames, tail artifacts, tail contents and order |
| `last_tail_matches` | the published delta's eagerly staged tail, relinked when the retained root is not its source, is the lazily linked tail |
| `lazy_checkpoint_refuses_unlinkable_retained` | a zero or non-older retained generation prevents publication (`FrameWriteback`), even if reader frames have already been written |
| `empty_chain_writes_nothing` | an empty chain writes nothing (`Ok(false)`) |
| `lazy_stage_has_no_tail` | a WAL-first commit stages no tail artifact |
| `stage_steps_independent_of_chain` | a commit's staging work is `dataFrames + readerFrames`, independent of the chain, total roots and catalog |
| `stage_saves_data_digests` | against staging that rehashed each data frame, one digest per data frame is gone and the staged frames are unchanged |
| `lazy_stage_saves_tail_and_reader_digests` | against master it saves three tail retains and one digest per data, reader and tail frame |
| `checkpoint_tail_steps_constant` | checkpoint encodes at most one tail whatever the chain length |
| `vector_*` | decided vectors replayed by `tail_matches_lean_conformance_vectors` in `root_candidate/selection_tail_tests.rs` |
| `mutant_link_predecessor_is_caught` | linking the tail to `published - 1` (a never-written intermediate root) differs from the eager checkpoint |
| `mutant_stale_tail_is_caught` | encoding a stale (first) delta's tail differs |
| `mutant_dropped_tail_is_caught` | a checkpoint that drops the deferred tail differs |

Selector and catalog encodings are modelled by the fields they carry; the
fixed-width codecs' round trip is the physical-format crate's tested
contract. `checkpoint_tail_is_byte_identical_to_the_relinked_eager_tail`
checks the compiled encoder against the superseded relink lane byte for byte
for every generation pair up to 12, and the court test
`checkpoint_selects_the_published_root_linked_to_the_retained_root` reads the
selection on media after a four-commit collapse and a single-commit
checkpoint, and after reopen.
