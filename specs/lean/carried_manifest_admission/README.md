# Carried manifest-block admission

`CarriedManifestAdmission.lean` models how a WAL-first commit hands the
routing, segment-membership and free-space membership blocks it staged to the
next commit's reads of them
(`worth-store/src/physical_runtime/integrity/resident_admission/carried_manifest.rs`,
`record_serving/access/manifest_routing/reader.rs`,
`record_serving/access/segment_membership.rs`,
`record_serving/planning/free_space_routing/reader.rs`).

Every single-writer append rewrites the root and tail leaf of the record
routing tree, the segment-membership tree and the free-space tree, and the
next commit reads those blocks again: `last_inline_placement` and `load_reusable_segment`
while planning, and `append_to_last_page` and `record_manifest` while
projecting the successor root. Staged frames carry no resident validation
memo, so master validated each block fresh on its first read (two frame
CRC32C passes, the whole-frame checksum its parent reference names, and a
decode) and decoded it again on each memo-reusing read.

Now `stage_root_candidate` keeps the exact bytes of the routing and
membership blocks it staged (`stage_frame_returning_bytes`; the resident copy
was proved equal to them, `RetainedCopyProof`), up to 64 KiB, and a
successful `stage_committed_member` replaces the residency's one-commit slot
with them. A reader admits a carried block only when:

- the reference names the carried artifact (generation and block);
- every resident byte equals the carried bytes;
- the serving incarnation is live;
- the scope predicate fresh validation checks holds: the whole-frame
  checksum equals the reference checksum, and the decoded block's tree
  identity and reference (generation, block, level, first and last key) are
  the reader's.

The whole-frame checksum is not a pass over the bytes. A sealed frame's
checksum of every byte follows from the frame checksum stored in its 48 header
bytes (`sealed_frame_artifact_checksum`, proved in
`specs/lean/crc32c_field_restamp`), and the two are equal exactly when the
frame verifies (`sealed_artifact_eq_iff_verified`). The carried admission
compares that derived checksum with the reference. On an encoded carry this
is the full-checksum binding it replaces (`admit_eq_full`). A carry whose
stored frame checksum does not verify is refused (`refuses_unverified_carry`),
as fresh validation refuses it, where the full-checksum carry admitted it
whenever the projection bound (`full_admitted_unverified_carry`).

The first admission pays one projection and holds the decoded block, behind an
`Arc`, with its scope. Later reads of the same scope in the commit share it:
the routing reader hands the `Arc` to the route-path cursor
(`RoutePath`) and to the copy-on-write rewrite, so no read copies a carried
or freshly admitted routing block. Anything else, including a cold reload that differs in a
byte, another tree, another capacity the block exceeds or a dead incarnation,
takes fresh admission unchanged.

## Trust boundary

Fresh validation also verifies the frame seal (header and payload CRC32C,
kind, and the declared record format against the Store's). The carried path does not recompute it: the carried bytes
are the format encoder's output in this incarnation, and the encoder seals
what it encodes. The model states that as the `Staged.encoded` field (the
codec's own encode-then-validate contract). The Rust court
`tests/carried_manifest_admission.rs` checks it on real encoded blocks against the
production fresh admission (`admit_resident_root_routing_block`,
`admit_resident_segment_membership_block`,
`admit_resident_free_space_membership_block`).
`tests/carried_manifest_derived_checksum.rs` checks the unverified-carry
refusal against the same fresh admission and the shared decode.

## Run

```
python tools/lean/run_lean.py check specs/lean/carried_manifest_admission/CarriedManifestAdmission.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `admit_sound` | a carried admission returns what fresh validation of the same resident bytes returns |
| `read_eq_fresh` | with any slot of encoder-sealed carries, a read admits exactly what fresh validation admits |
| `every_read_fresh` | after any history of commits replacing or clearing the slot, every read equals fresh validation |
| `stale_carry_harmless` | which carry the slot holds never changes an answer |
| `unsealed_refused` | a damaged frame fresh validation refuses stays refused |
| `refuses_other_bytes`, `refuses_other_artifact`, `refuses_dead_incarnation`, `refuses_other_checksum`, `refuses_other_scope` | each fail-closed twin |
| `admit_eq_full` | on an encoded carry the derived-checksum admission equals the full-checksum admission, input for input |
| `refuses_unverified_carry`, `full_admitted_unverified_carry` | a carry whose stored frame checksum does not verify is refused; the full-checksum carry admitted it |
| `held_eq_admit` | returning the held decoded block equals admitting afresh |
| `fromStaged_encoded`, `fromStaged_bounded` | the carry holds only staged, sealed frames and never exceeds the cap |
| `carried_saves`, `derived_saves_one_pass`, `commit_crc_saving` | per block, fresh validation's three CRC32C passes and `n` projections become no pass and one projection; the full-checksum carry paid one pass per block |
