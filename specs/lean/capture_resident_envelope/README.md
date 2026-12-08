# Complete capture admits resident commits without decoding them (GAP-023)

`CaptureResidentEnvelope.lean` models how Native Complete checkpoint capture
admits each uncovered original frame
(`worth-relational-durability/src/durability/authority/checkpoint_complete/`).

## Root cause

A frame's stored seal binds its stored tokens to the digest its header
records, but only expanding the tokens shows that they encode the payload the
header names. The superseded capture proved that by expanding the logical
payload into memory and decoding a twin of the envelope, then compared the
twin's positioned payload commitment with the commit's resident envelope. For
a resident commit the twin was dropped right after the comparison: it existed
only to check the frame.

At 20k documents in the Directory footprint profiler, one ingest frame of
100.7 MB expanded to 138.9 MB beside the frame, and its decode then requested
another 338.3 MB of transient memory. The close capture was refused under the
256 MiB maintenance allowance (`PolicyMemoryExhausted { requested: 338276423 }`)
and cold reopen replayed the whole journal. Separately, canonical output
copied every held frame into 4 MiB checkpoint pieces while the frames were
still held, so capture briefly held every uncovered frame twice.

## Change

- `resident_envelope_leaf_for_request` (`request_agreement.rs`) streams the
  frame's table expansion into `StreamingPayloadDigest`
  (`worth-relational-contracts`, `payload_digest/streaming.rs`), proving the
  header digest without buffering the expansion. It then requires the
  resident envelope's positioned payload commitment to equal that digest and
  returns the commitment's envelope leaf. Nothing is decoded.
- `read_canonical` (`source.rs`) uses that agreement for resident commits. A
  commit with no resident envelope is still decoded and checked against its
  source index entry, and the decoded envelope is the one capture keeps.
- `read_canonical` cuts each admitted frame into its checkpoint members
  straight away and releases the whole-frame buffer. Canonical output shares
  those pieces instead of copying every frame beside itself.
- `prepare` emits managed-index chunks after the canonical output and regions.
  A refused Directory Home checkpoint aborts the staging session and releases
  the records it made durable.
- The on-disk format is unchanged.

Directory Home Complete capture now uses the checkpoint staging session for
permanent members as well as isolated managed-index chunks. It passes each
verified canonical piece to the session as it is encoded. The session keeps
its locator and publication adopts the staged record. The original frame and
at most one encoded piece remain live during this part of capture. Retained
captures still own their payloads. `streamed_admission_le_retained` and
`vector_streamed_keeps_one_piece` model the encoded payload bound. The bound
excludes the locator roster and other Complete capture data.

## Run

```
python tools/lean/run_lean.py check specs/lean/capture_resident_envelope/CaptureResidentEnvelope.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED`, with no `sorry`, no `native_decide`,
and no axiom outside `propext`, `Classical.choice` and `Quot.sound`. The
mirror check reports zero changed ranges.

## Theorems

| Theorem | Property |
|---|---|
| `admit_accepts_iff` | the new admission accepts exactly the frames and residents the superseded one accepts |
| `resident_agrees`, `agreement_fixes_authority` | an accepted resident has the decoded twin's commitment, so under collision resistance (explicit hypotheses) it has the twin's authoritative fields and recorded inputs |
| `admitted_leaf_eq_frame_leaf` | the carried leaf is the hash of the frame's canonical field |
| `admitted_consumers_agree`, `row_new_eq_old`, `capture_new_eq_old` | every captured row, and so the whole capture, is equal |
| `admit_refuses_foreign_resident` | a resident body the frame does not encode is refused |
| `admission_new_lt_old` | a resident commit costs its frame plus its pieces, which is less than its frame plus its decode |
| `output_new_le_old` | canonical output holds the pieces once, not every frame plus a copy |
| `work_new_le_old`, `work_new_linear` | a resident commit skips the expansion copy, the decode and the canonical check, and work stays linear in history |
| `vector_old_refused`, `vector_new_fits` | the measured 20k ingest frame exceeds 256 MiB under the old admission and fits under the new one |
| `mutant_unproved_header_is_caught` | comparing the resident with the header without the streamed proof admits a resident that a resealed frame does not encode |

## Rust evidence

- `worth-relational-contracts` `payload_digest::streaming::tests`: the
  streamed digest equals the slice digest for every MessagePack marker family
  and every chunking, and it refuses exactly what the slice grammar refuses
  (trailing bytes, truncation, missing, duplicate or unknown fields, table
  references, overlong children, depth 1024).
- `worth-relational` `tests::durability::contracts::canonical_commit_artifact`:
  - `complete_capture_of_a_large_resident_commit_needs_less_memory_than_decoding_it`:
    the real complete capture of a Home with a 594 KB resident commit needs
    less memory than decoding that commit's frame (least admitting ceilings,
    found by bisection). On `master` the capture needed 7,133,184 bytes,
    against 7,131,136 for the decode.
  - `refusals::resident_envelope_leaf_is_the_frame_canonical_field_hash_for_every_retained_commit`
    (equivalence over a mixed history, including a 192 KiB entity);
  - `refusals::a_resident_owner_its_frame_does_not_encode_is_not_agreed`;
  - `refusals::a_header_resealed_to_name_another_resident_is_refused_by_the_streamed_logical_proof`
    (the mutant above, in Rust).
