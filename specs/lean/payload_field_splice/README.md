# Splice the canonical artifact from the Original payload

`PayloadFieldSplice.lean` models how route reservation produces the
`canonical` field of a prepared commit artifact
(`worth-relational-durability/src/durability/canonical_commit_artifact/prepared_payload.rs`).

Every ordinary Relational commit encodes its canonical envelope twice during
`stages::publish`. Root capture writes the Original v4 tuple (retained as the
root's payload and hashed for its digest and visibility), and route
reservation writes the Authoritative artifact map (hashed into the commit
artifact's canonical leaf). The two projections carry the same field values
in different framing; only the schema authority snapshot, the diagnostics
summary, the derived index artifacts and the reserved strategy slot differ.

The tuple writer (`payload_encoding/field_splice.rs`, `SpanRecorder`) now
records where each shared value's bytes land in the payload. Route
reservation takes the prepared root's Original evidence and writes the
artifact map with `WireSplice`: `rmp_serde` still writes the map header, every
key and every unshared value, and each shared value is copied from its span.
MessagePack never encodes a value differently by position, so the bytes are
identical to the single-pass serializer. Both writers walk one field list
(`wire_projection::visit_fields`), so the serde path and the splice path cannot
drift. `capture` refuses evidence prepared for any other envelope allocation;
checkpoint member capture, which has no prepared root, still serializes.

The model proves the recorder's spans sound, the splice equal to the
reference whenever the spans hold the shared values, their composition,
refusal on a missing span and on foreign evidence, and a step bound that does
not depend on the shared bytes copied. Concrete vectors are replayed on the
compiled writers by `field_splice_matches_lean_conformance_vectors`; two
mutants (a recorder that records end offsets, a splice that reads a
neighbouring field's span) are killed in Lean, and the neighbour-span mutant
again in Rust. The production boundary is pinned by
`durable_and_memory_frames_splice_the_committed_fields_into_reference_bytes`,
which compares durable and memory frames against the reference frame encoder
and fails when the patch slot reads the merged plan's span.

Measured on the `--release` `worth_sqlite_parity_probe` (`single_row_update`,
1,000 rows, 0 checkpoints, `normal`, 20 warm-up + 400 measured commits,
before/after binaries alternated on one Windows host). With temporary stage
timers (3 runs each, median of steady 40-commit windows; timers inflate
absolute values): the route-reserve canonical encode fell from 69.2 to
16.3 µs, route reservation from 141.2 to 84.3 µs, `stages::publish` from
634.5 to 571.1 µs and `prepare_validated_proposal` from 819.8 to 750.6 µs.
Without timers (5 runs each): commit p50 median 3,886 to 3,830 µs (within
run-to-run spread), 3,801 to 3,797 allocations and 1,309,568 to 1,309,088
bytes per commit, identical final checksums.

## Run

```
python tools/lean/run_lean.py check specs/lean/payload_field_splice/PayloadFieldSplice.lean
python specs/proof_mirror_check.py
```
