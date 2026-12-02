# CRC32C slicing-by-8 proofs

`Crc32cSlicing.lean` models the Store's CRC32C
(`worth-store-physical-format/src/record_framing/crc32c.rs`), which seals and
verifies every durable frame, manifest block, root manifest, catalog and
checkpoint record. The checksum used to run the bit-at-a-time definition:
eight register steps per byte, about 40 µs per 4 KiB frame in `--release`.
A plain WAL-first Home commit seals, admits and rebinds its data and root
frames dozens of times, so this definition was most of the Store's CPU per
commit. The production checksum now consumes eight bytes per round from eight
256-entry tables built at compile time from the same bit step.

The proofs show the replacement changes no byte and no verdict: the
production checksum equals the bit-at-a-time definition for every byte
sequence and every split into parts.

## Run

```
python tools/lean/run_lean.py check specs/lean/crc32c_slicing/Crc32cSlicing.lean
```

Expected: `Lean kernel audit PASSED`. No unfinished proofs and no axiom
outside `propext`, `Classical.choice` and `Quot.sound`.

## Theorems

| Theorem | Property |
|---|---|
| `bitStep_eq` | `bit_step`'s mask form is "shift, then XOR the polynomial when bit 0 was set" |
| `bitStep_xor`, `steps_xor` | register steps are linear over XOR |
| `steps_add`, `steps_low_zero` | steps compose; over clear low bits they are a right shift |
| `sarwate_eq` | `byte_round` equals eight bit steps of `crc ^ byte` |
| `tab_succ`, `tab_eq` | `TABLES[k][i]` is the register after byte `i` and `k` zero bytes |
| `wordRound_eq` | one `word_round` equals eight bytes of the definition |
| `update_eq`, `foldl_update`, `checksum_eq_spec` | `checksum` equals the definition on every input and every part split |
| `updateRounds_eq`, `rounds_consume_every_byte` | `n` bytes take `n / 8` word rounds and `n % 8` byte rounds, each byte consumed once |
| `rounds_bound`, `page_rounds` | at most `n / 8 + 7` rounds against `8 n` register steps; a 4 KiB page takes 512 rounds instead of 32768 |
| `castagnoli_check_value`, `split_check_value`, `empty_checksum`, `table_entries` | decided vectors |

## Conformance

The Rust court `record_framing/crc32c_equivalence.rs` reproduces the decided
vectors (`checksum_reproduces_the_lean_model_vectors`). It also checks the
production checksum against an independent bit-at-a-time oracle for every
length 0..=67 and every two-part split, and on 4 KiB to 64 KiB frames split
around a frame header's checksum field. It derives every table entry from
the bit step and counts the executed rounds: eight bytes per word round, one
round per tail byte.

## Drift guard

The header's `-- proof-mirror:` lines pin `bit_step`, `slicing_tables` with
`TABLES`, and `word_round`, `byte_round`, `update` and `checksum`.
`python specs/proof_mirror_check.py` reports any pinned range whose source
changed. After reviewing the proofs against the new code, refresh the pins.
