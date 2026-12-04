# Schema authority snapshots name a kind's schema only when it differs

`SchemaAuthorityInterning.lean` models the positional wire of a schema
authority snapshot
(`worth-relational-contracts/src/schema/data/authority_snapshot/encoding.rs`
and `decoding.rs`). Every canonical commit frame (format v14) carries one
snapshot. A kind writes `nil` in its schema slot exactly when it belongs to the
primary schema and version, and the explicit `[schema_id, version]` pair
otherwise. The decoder refuses an explicitly written primary schema and a
`nil` slot without a primary, so each snapshot has exactly one byte form.

On the Query court's 1-row Directory Home commit (22 entity kinds, 30 relation
kinds, one 56-byte schema id) the snapshot falls from 13,429 to 3,629 bytes
and the canonical commit frame from 24,445 to 14,644 stored bytes.

## Run

```
python tools/lean/run_lean.py check specs/lean/schema_authority_interning/SchemaAuthorityInterning.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`; zero changed mirror ranges.

## Theorems

| Theorem | Property |
|---|---|
| `roundtrip` | decoding restores exactly the encoded kinds, for every primary and kind list |
| `canonical` | a wire that decodes is the encoding of its result: one byte form per snapshot |
| `member_slots_cost_one` | when every kind belongs to the primary, each schema slot costs one byte whatever the id length |
| `explicit_slots_cost_the_schema` | the explicit form costs `3 + id length` per kind |
| `decodeM_steps` | decoding takes one step per kind |
| `mutant_lenient_decode_breaks_canonical` | accepting the primary written out admits a second byte form |
| `mutant_explicit_encode_breaks_roundtrip` | always writing the pair is refused by the decoder |

The snapshot digest is computed from its parts, not from these bytes, and is
unchanged; it is not modelled. The compiled codec is exercised by the Rust
tests in `authority_snapshot/encoding_tests.rs`;
`schema_interning_matches_lean_conformance_vectors` replays the three vectors.
