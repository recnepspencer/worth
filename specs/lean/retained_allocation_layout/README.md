# Retained allocation layout

The model follows the shared Rust layout owner. A Vec backing is its element
size times capacity. An Arc aligns its payload offset after the two reference
counts, then rounds the full extent to the greater alignment. Arc text uses
the byte-element case, including for empty text.

The theorems establish that rounding covers the payload, gives the least
adequate aligned extent and is monotone. Optional quotes reject extents beyond
the signed addressable layout limit. Aggregate addition either fits or
saturates, with a saturated quote bounding each representable retained extent.

The executable comparison compiles the production Rust module directly and
uses cases emitted by the Lean model. It exercises aligned payloads, empty
and zero-sized allocations, and values around the signed and unsigned word
limits. The Rust allocator-backed property tests independently verify the
standard library's actual allocation requests.

```sh
python3 tools/lean/run_lean.py check specs/lean/retained_allocation_layout/RetainedAllocationLayout.lean
python3 specs/lean/retained_allocation_layout/check_conformance.py
python3 specs/proof_mirror_check.py
```
