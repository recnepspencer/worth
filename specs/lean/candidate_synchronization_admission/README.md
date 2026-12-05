# Candidate synchronization beside cold committed reads

`CandidateSynchronizationAdmission.lean` models physical effect admission
(`worth-store/src/physical_runtime/work/effect_footprint/`) for the
synchronization steps of a committed-chain publication, running beside cold
committed reads such as a background checkpoint's journal reads.

A committed-chain publication (`publish_taken_chain`) writes its live frames,
then synchronizes every artifact it wrote into. An extent arena is shared:
earlier ranges of the same file serve committed records. On master
(`0fa3c9b44a`) `lower_root` declared `SynchronizeCandidateArtifact` as a
whole-artifact `Write`. Effect admission refuses a conflict at once, without
waiting, so:

* a synchronization admitted while a cold read of the arena was in flight was
  refused with `PhysicalSchedulerDenial::EffectConflict`. The frames were
  already written, so the publication failed with `ArtifactSynchronization`
  and revoked serving (`committed_publication.rs`);
* a cold read admitted while the arena synchronized was refused the same way.
  The read surfaced as `RecordReadWorkDenial::SchedulerRejected`, and the
  checkpoint capture failed with `ColdStorageUnavailable`.

A synchronization changes no byte a reader observes. It now declares
`PhysicalEffectAccess::Synchronize`. That access overlaps non-mutating effects
and still conflicts with every writer and removal of the artifact. Relations
among keys that do not synchronize are unchanged.

Each root-publication step also carries the `RootPublication` key, which now
names an access. A candidate synchronization declares it `Synchronize`, so the
synchronizations of one publication admit beside each other and may run
concurrently (`../candidate_synchronization_fanout`). Catalog replacement and
namespace synchronization declare it `Write`, so each still excludes every
other root-publication step, the other one included. At `8858806a1c` the key
carried no access and every pair of root steps conflicted.

## Run

```
python tools/lean/run_lean.py check specs/lean/candidate_synchronization_admission/CandidateSynchronizationAdmission.lean
python specs/proof_mirror_check.py
cargo test --manifest-path workspaces/worth-store/Cargo.toml -p worth-store --lib candidate_synchronization
```

## Theorems

| Theorem | Property |
|---|---|
| `sync_never_conflicts_with_reads` | a candidate synchronization of any artifact never conflicts with any cold record read, the synchronized arena included |
| `chain_publishes_beside_cold_reads` | with only cold reads held, every synchronization step of a chain publication admits, so it publishes and does not revoke serving |
| `cold_read_admits_beside_syncs_and_reads` | a cold read admits while candidate synchronizations and other cold reads are held |
| `sync_excludes_writers_of_its_artifact`, `sync_excludes_removal` | a range write or removal of the synchronized artifact still conflicts, in both admission orders |
| `candidate_syncs_share`, `publication_syncs_admit_together` | two candidate synchronizations never conflict, so all of a publication's synchronizations admit together beside cold reads |
| `catalog_and_namespace_exclude_every_root_step` | catalog replacement and namespace synchronization conflict with every root-publication step in both orders, each other included |
| `serial_lowering_serialized_every_root_step` | under `8858806a1c`'s lowering every pair of root steps conflicted |
| `mutating_overlap_conflicts` | any overlap on one artifact with a write conflicts |
| `relation_unchanged_without_synchronize` | on keys neither of which synchronizes, the relation is exactly master's |
| `mutant_master_sync_revokes_serving` | master's lowering refuses the synchronization beside a cold read of the arena and revokes serving |
| `mutant_write_write_only_is_caught` | conflicting only on write pairs would let a read overlap a write |
| `vector_*` | the scenarios of `candidate_synchronization_tests.rs`, with the same admissions; `vector_master_refuses_both_directions` gives the refusals those tests show on master |

`conflicts_false_of`, `read_keys_never_conflict`,
`read_key_never_conflicts_with_sync`, `share_eq_master_off_sync` and
`admitEffect_some_iff` are supporting lemmas.

The Rust tests kill the same mutant: restoring `PhysicalEffectAccess::Write`
on the synchronization key in `lower_root` fails
`candidate_arena_synchronization_admits_beside_a_cold_committed_read_of_that_arena`
and `cold_committed_read_admits_while_its_arena_synchronizes` with
`Err(Conflict)`.

## Scope

Effect slot exhaustion (`SlotsExhausted`) is a separate denial and is not
modeled. Other publication effects that synchronize an artifact on the
ordinary write lane (`execute_record_effect`, used by retirement) keep the
whole-artifact `Write` declaration.
