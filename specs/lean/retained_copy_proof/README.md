# Retained candidate copy proof

`RetainedCopyProof.lean` models how Store proves that a candidate frame's
buffer-pool copy is the submitted candidate before any Store effect
(`record_serving/residency/candidate_frame_residency`). The proof used to be
two whole-frame CRC32C passes (at construction and over the resident copy);
it is now one comparison of the resident copy with the submitted bytes.

## Run

```
python tools/lean/run_lean.py check specs/lean/retained_copy_proof/RetainedCopyProof.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` and `0 changed`.

## Theorems

| Theorem | Property |
|---|---|
| `exact_admits_only_what_prior_admitted` | the exact check admits nothing the checksum check refused |
| `faithful_verdicts_agree` | a faithful copy is admitted by both checks |
| `admitted_copy_is_bit_identical`, `admitted_copy_checksum_unchanged` | admitted bytes are the submitted bytes: no sealed frame or WAL byte changes |
| `prior_admits_a_changed_copy`, `exact_refuses_the_changed_copy` | a five-byte CRC32C collision was admitted before and is refused now |
| `exact_refuses_every_changed_copy` | every differing copy is refused |
| `checksum_bytes_per_frame`, `commit_checksum_bytes` | CRC32C bytes per proved frame drop from `2 n` to `0` |
| `compare_steps_bounded` | the comparison visits at most `n` positions |
| `basis_digest_is_resident_digest`, `carried_digest_matches_prior` | a staged data frame's WAL basis digest is its resident payload's digest, so staging carries it instead of hashing again |
| `staging_digest_bytes` | bytes hashed while staging data frames drop from their total to `0` |
