# Complete capture keeps the resident envelope (GAP-019)

`CaptureResidentEnvelope.lean` models the Native Complete checkpoint capture
read of uncovered original frames
(`worth-relational-durability/src/durability/authority/checkpoint_complete/`).

## Root cause

Cold Directory Home reopen at the SACE 20k scale was 31.8 times the 1k reopen
because the reopen path switched, not because one path is quadratic:

1. Capture `read_canonical` decoded every uncovered original frame, proved it
   against the commit's resident envelope by the positioned payload
   commitment, and then **retained the decoded twin** for the life of the
   capture. That cost 8.4 times the frame bytes, about 58 MB for each 6.9 MB
   import frame. The original image then expanded every frame a second time
   to hash its canonical field.
2. From about 3–5k symbols on, the close checkpoint and every automatic
   checkpoint were refused under the 256 MiB default maintenance allowance
   (`PolicyMemoryExhausted`), or the 2^30 work allowance ran out in the
   original image.
3. With no checkpoint landing, every cold reopen replayed the whole journal.
   Replay is linear in symbols, at about 5.6 s per 1k symbols. A 1k Home
   restores from its close checkpoint in about 2.8 s instead.

## Change

- `admitted_envelope` (`source.rs`) keeps the commit's **resident** envelope
  once the frame agrees with it, and drops the decoded twin. A journal-backed
  commit with no resident keeps the decoded envelope, as before.
- `agreed_envelope_leaf_for_request` (`request_agreement.rs`) and
  `payload_commitment_in_context` (`payload_commitment.rs`) return the
  envelope leaf that the agreement already computed. The original image
  serializes that carried leaf instead of expanding each frame again
  (`original_image.rs`).
- The on-disk format is unchanged. The leaf is the same SHA-256 over the same
  canonical field bytes, and the admission accepts and refuses exactly what it
  did before.

## Run

```
python tools/lean/run_lean.py check specs/lean/capture_resident_envelope/CaptureResidentEnvelope.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry`, no `native_decide` and no
axiom outside `propext`, `Classical.choice` and `Quot.sound`. The mirror check
should report zero changed ranges among this model's five pins.

## Theorems

| Theorem | Property |
|---|---|
| `admit_accepts_iff` | the new admission accepts exactly when the superseded one does, whether resident or journal-backed |
| `admitted_leaf_eq_frame_leaf` | the carried leaf is exactly the hash of the frame's canonical field that the original image used to recompute |
| `agreement_fixes_authority`, `admitted_consumers_agree` | under collision resistance (explicit hypotheses), an accepted resident agrees with the decoded twin on every authoritative field and on the recorded inputs |
| `row_new_eq_old`, `capture_new_eq_old` | every captured row, and so the whole capture, is equal |
| `admit_refuses_foreign_resident` | a resident body that the frame does not encode is refused (corruption twin) |
| `retained_new_le`, `retained_old_ge`, `retained_new_le_old` | the new capture retains at most one decoded envelope, while the old one retained every decoded envelope |
| `work_new_add`, `work_new_linear` | capture work is a sum of O(frame) terms per commit, two O(payload) passes fewer than before, so it is linear in history |
| `vector_old_refused`, `vector_new_fits` | the measured 10k-symbol capture: ten 6.9 MB frames with 58 MB decoded twins exceed 256 MiB before the fix and fit after it |
| `mutant_unverified_resident_is_caught` | keeping a resident without the agreement would keep a body the frame does not encode |

Every capture consumer of the retained envelope reads only fields inside the
payload commitment. Those fields are symbol texts, commit, schema version,
caller association, semantic result, patch, branch context, branch cell
checkpoint, record allocations, lineage, the authoritative payload and the
recorded inputs. The authoritative projection leaves out only diagnostics and
derived index artifacts, and capture reads neither.

## Rust evidence

- `worth-relational` `tests::durability::contracts::canonical_commit_artifact`:
  - `agreed_envelope_leaf_is_the_frame_canonical_field_hash_for_every_retained_commit`
    (equivalence, including a 192 KiB entity);
  - `agreed_envelope_leaf_refuses_a_resident_body_its_frame_does_not_encode`
    (negative twin).
- `worth-store-court-application`
  `consumer_acceptance::large_home_reopen::many_row_capture::many_row_commits_checkpoint_within_a_frame_bounded_allowance_and_reopen_unchanged`:
  six 3,000-row commits checkpoint under a 128 MiB maintenance allowance and
  reopen with every digest unchanged.

## Measured

All runs are `--release` on the Home PC, using the SACE `worth_index_scale`
probe (import, close, cold `open_directory`, then reads). Base is
`e74cb47828`. The machine was shared with other builds, so wall times carry
about ±15% noise.

Capture memory, from charged reservations in instrumented runs of the 10k
close capture:

| | base | this change |
|---|---|---|
| `read_canonical` retained | 196 MB after 3 of 10 frames, then `PolicyMemoryExhausted` | 70.8 MB for all 10 frames |
| original image | n/a (refused earlier) | completes (it ran out of work in an intermediate cut that kept the second expansion) |
| first refusal | Native capture, `read_canonical` | managed-index member encode (160.7 MB requested), see below |

Court (`many_row_capture`, six 3,000-row commits, 128 MiB maintenance
allowance):

| | base | this change |
|---|---|---|
| automatic checkpoint | refused: `Native(Capture(Request(PolicyMemoryExhausted { requested: 16129736, admitted: 12526249 })))` | lands; reopen digests equal |

In calibration on this change, the court lands at 96 MiB and above and is
refused at 88 MiB and below.

SACE cold reopen (paired runs, same binary layout):

| symbols | base cold reopen | this change | reopen path |
|---|---|---|---|
| 1,012 | 5.19 s | 5.17 s | restores the close checkpoint, both |
| 10,010 | 54.7 s | 50.6 s | replays the journal, both |
| 20,020 | 112.5 s | 104.1 s | replays the journal, both |

The SACE scale is not fixed by this change alone. The 10k and 20k close
captures now get past the Native read, but they are refused at the two later
walls below, so their reopen still replays. In every run the reopened Home
answered the probe's post-reopen index check (exactly the edited symbol).
Full reopened-state equality is the court's digest comparison.

## Not addressed here

The capture frontier moves, but the SACE 10k and 20k close captures still fail
on two later walls, so their cold reopen still replays:

- `worth-store-relational/src/section/checkpoint/members.rs` copies every new
  checkpoint member into a fresh `Vec` and reserves its bytes again (5k:
  157.9 MB requested, 51.4 MB admitted). Removing the copy needs
  `AnchoredRecordMember::New` to borrow or share its bytes, which is an API
  change across the store's transport and about 15 court files.
- The managed-index checkpoint member is one O(index) blob, about 160–180 MB
  at 10k and about 320 MB at 20k. Making it incremental needs an on-disk
  format change.
- Replay itself (`worth-query-host` `readmit_query_world`) grows slightly
  faster than linear: 6.8 s at 5k and 17.2 s at 10k.
