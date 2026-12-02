# Live Native evidence proofs

`LiveNativeEvidence.lean` models how World's durable publication describes the
Relational successor it just published (`World::native_evidence`). The full
export (`export_retained_component`) reads the committed frame back from the
Store, verifies it against the journal index entry, decodes it and computes
two envelope commitments, about 2 ms per 13 KB commit. The live export
(`export_live_published_component`) takes the entry's digest directly when the
basis pins the exact envelope allocation that entry authenticated, and runs
the full export for everything else.

Soundness rests on one invariant of the envelope cell: a Journal-backed
resident position is installed only by the live cutover (`bind_performed`,
whose medium encoded that allocation into the entry), by `demand`
readmission (frame verified against the entry), or by
`bind_recovered_positioned` (entry digest recomputed). Each establishes
`entry.digest = commitment(entry.position, resident)`.

## Run

```
python tools/lean/run_lean.py check specs/lean/live_native_evidence/LiveNativeEvidence.lean
```

Expected: `Lean kernel audit PASSED`. No unfinished proofs and no axiom
outside `propext`, `Classical.choice` and `Quot.sound`.

## Theorems

| Theorem | Property |
|---|---|
| `installers_authenticate` | the three resident installers preserve `Authenticated` |
| `live_equals_full` | an accepted live answer equals the full readback-and-rehash answer |
| `combined_equals_full` | on undamaged storage the port's answer is the full export's |
| `live_digest_authenticated` | an accepted digest commits to the basis's own envelope |
| `damaged_declines`, `memory_declines`, `checkpoint_declines` | recorded damage and non-journal backing never take the live path |
| `nonresident_declines`, `other_allocation_declines`, `position_mismatch_declines` | the cell must hold the basis's exact allocation at its entry position |
| `guard_mismatch_declines` | any receipt, commit, version, discovery or root disagreement declines |
| `declined_is_full` | a declined live proof is exactly the full export, refusals included |
| `live_cost_constant`, `live_cost_size_independent` | 14 constant steps, zero Store reads, frame decodes and envelope hashes, for any payload size |
| `full_cost_grows` | the full path reads, decodes and twice hashes payload-sized bytes |

The `decide` vectors pin: the live publication accepts and equals the full
path; recorded damage, Memory backing, a decoded copy (other allocation), a
different commit and a different root decline. The Relational court
`durable_publication/live_published_component.rs` runs the same cases on a
real runtime: equal descriptions with zero journal reads, recorded damage and
foreign runtimes refused, Memory answered by the full export.

"Recorded damage" is the cell's existing sticky state: proven storage
causes such as `IntegrityMismatch` or `Damaged`. A frame whose own digest
fails is not sticky; every full readback re-detects it. The court therefore
records damage by substituting another commit's self-consistent frame.

What the live path deliberately does not do is re-read a frame the journal
just committed. Damage of those bytes that nothing has recorded yet is found
by the next readback (recovery, checkpoint capture, recorded-component
admission), which still runs the full export (the last vector).

## Drift guard

The header's `-- proof-mirror:` lines pin `live_journal_index`,
`export_live_published_component` with `live_description`, and the full
export's journal arm. `python specs/proof_mirror_check.py` reports any range
whose source changed; after reviewing the proofs against the new code, refresh
them.
