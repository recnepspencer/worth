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
memo, so each block would be validated fresh on its first read (two frame
CRC32C passes and a decode) and decoded again on each memo-reusing read.

Now `stage_root_candidate` keeps the exact bytes of the routing and
membership blocks it staged (`stage_frame_returning_bytes`; the resident copy
was proved equal to them, `RetainedCopyProof`), up to 64 KiB, and a
successful `stage_committed_member` replaces the residency's one-commit slot
with them. A reader admits a carried block only when:

- the reference names the carried artifact (generation and block);
- every resident byte equals the carried bytes;
- the serving incarnation is live;
- the scope predicate fresh validation checks holds: the frame seal equals
  the reference checksum, and the decoded block's tree
  identity and reference (generation, block, level, first and last key) are
  the reader's.

A manifest-block reference names its frame's seal: the CRC32C of the header
and payload stored in the frame's 48 header bytes (`durable_frame_seal`). The
carried admission compares that stored seal with the reference, which reads
no payload byte. On an encoded carry the stored seal is the checksum fresh
validation recomputes (`admit_eq_full`), and a carry whose stored seal no
longer names the reference is refused (`refuses_unverified_carry`), as fresh
validation refuses it.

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
`tests/carried_manifest_seal_binding.rs` checks the changed-seal refusal
against the same fresh admission and the shared decode.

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
