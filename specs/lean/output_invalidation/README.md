# Output lineage invalidation

This model starts at the canonical touched keys and the addresses projected
from recorded facts. A successful exact Native delivery installs the new mark
image. An unavailable touch declaration changes the delivery epoch and requires
full verification of rows registered at an earlier epoch. A preparation refusal
leaves the prior image installed.

The paths below are relative to
[`output_lineage/invalidation`](../../../workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/output_lineage/invalidation/).
The source ranges in the proof carry SHA-256 pins.

| Lean theorems | Rust owners and meaning |
|---|---|
| `projectedOrdinal`, `exactDeliveryMarksSettlement` | `settlement/postings.rs::prepare`, `settlement/posting_bindings.rs::bind`, `delivery/affected/posting_order.rs`, `delivery/affected.rs::mark_keys`. Projecting and binding a consumed address yields the row/ordinal pair visited by delivery. |
| `exactDeliveryMarksQueryRead` | `query_coverage/registration.rs::install_query_read`, `query_coverage/marking.rs::mark_query_reads`. A touched address marks a live query read. The first matching ordinal is a witness for dirty status. A dead reader is detached, and an already dirty reader keeps its witness. |
| `readmissionPreservesPostings`, `exactDeliveryMarksReadmittedChain` | `reestablishment/readmission.rs::post_readmitted_chain`, `reestablishment.rs::establish_verified_root` and `establish_verified_consumed`, `settlement.rs::insert`. Missing nodes are registered bottom-up. Kept or re-established rows already have bindings. A refusal preserves the previously admitted prefix. |
| `visitPreservesMembership`, `visitPreservesCoverage`, `propagatePreservesCoverage`, `freshMarkSeedsPropagation`, `completedPropagationMarksConsumers` | `delivery/affected.rs::mark_keys` and `propagate`, `settlement.rs::insert` and `remove`. A newly dirty ordinal seeds the worklist. A complete walk records pending edges for live consumers it reaches, including through a readmitted chain or a prior equality link. |
| `unavailableDeliveryChangesEpoch` | `delivery.rs::mark`, `delivery/affected.rs::apply`, `source_alignment.rs::admit_row`. A delivery without usable touch keys changes the epoch. |
| `reestablishmentChecksAuthoritativeFacts`, `reestablishmentGrantsNoCutoff` | `full_verification.rs::verify_closure`, `full_verification/image_fence.rs::fence_semantic_image`, `reestablishment.rs::reestablish_verified`. The recovery path compares the visited evidence and requires a matching live image, the same retained basis, a delivery-only gap, and clean upstreams. Gap recovery clears the dirty and pending marks and drops the computation frontier. The already-clean path carries its selected read basis. |
| `retirementRequiresUnread` | `retirement.rs::retire_in_cell`, `retirable`, `unread`, `splice_equality`, `settlement.rs::remove`. The live reverse index must be empty for a superseded row to leave, including each member of a retiring equality chain. Retained source images keep their historical roots. |
| `timeMMarksExactly`, `markingWorkBound` | `delivery/affected.rs::mark_keys`, `delivery/affected/posting_order.rs`, `query_coverage/marking.rs`. Logical marking of selected buckets costs at most `keys.length * (2 + 4 * postingsPerKey)`. |
| `changedSelectionRejects`, `newFamilyPublicationMarks`, `publishedMissingSelectionIsDirtyAndRejected`, `lateFamilyPostingIsRejected` | The current-output resolver retains the family answer and its producer-scope publication evidence. Completion and verified readmission touch the source's selection postings. Registration checks only its retained selection postings when a publication may have won before it. Full verification compares the selected entities' liveness and the original indexed family frontier independently of dirty ordinals. |
| `twoPublicationsChangeMissingToAmbiguous`, `repeatedSettlementDoesNotReuseWitness` | `selection_publication.rs::record` and `derived/output_publication.rs::prepare_cues`. A distinct publication replaces the witness of that source. Readmitting the first settlement after an intervening completion installs a fresh witness. |
| `publishedWitness`, `unchangedWitnessIsNotLate`, `ownOverlaidPublicationIsNotLate`, `foreignPartitionPublicationIsLate`, `otherCommitPublicationIsLate`, `republicationAfterOverlayIsLate`, `secondOverlaidPublicationIsLate` | `selection_publication.rs::mark_late_observations` and `SelectionPublication::publishes_overlay`, `current_selection.rs::publication_late`, `family_selection.rs::resolve_current_family_overlaid`. Registration-time lateness compares witnesses of one image. A reader that replaced a partition with its wave's applied output already includes the completion its own commit publishes there, so that single publication after its witness is not late. A publication of another partition, by another commit, or behind an intervening one (including `S1 → S2 → S1`) is late. |
| `retirementMarksFamilySelection`, `retirementResolvesAmbiguity`, `retirementRemovesLastMember` | Entity-lifecycle postings cover the observed members, and full verification checks liveness. Retirement removes exactly the selected entity from the modeled family; it preserves the producer's publication witness. |

The model treats the ordered maps as keyed probes and the cursor's order as
irrelevant to dirty-set membership. The bound counts logical bucket probes and
visits, including dead query bindings encountered at selected keys. Persistent
map lookup, update and cursor costs depend on tree depth. Full delivery adds a
walk over affected downstream edges and equality links, as well as membership
selection for the affected rows. Those dimensions are independent of the number
of unrelated outputs in the measured court.

## Verification

```sh
python3 tools/lean/run_lean.py build specs/lean/output_invalidation
python3 tools/lean/run_lean.py check specs/lean/output_invalidation/OutputInvalidation.lean
python3 specs/proof_mirror_check.py
```

The allocation court keeps 162 Native entities and one field write fixed while
registering 16 or 160 unrelated outputs. It measures the real Query companion
preflight with the court binary's global allocator and checks the installed
marks after publication. It runs on live, checkpointed and freshly reopened
Native sources. For the reopened case it first checks cold residency, then
registers the source-local Query rows against the recovered authority. Opening
the source, establishing the fresh branch cell and registering those rows are
setup for the measurement.

The same court can emit six Lean examples using independently observed Rust
dirty ordinals. The proof replays the authored key and populated read bases
against those observations. The existing Native journey courts cover query
coverage, readmitted chains, full verification, and settlement retirement.

```sh
WORTH_INVALIDATION_LEAN_REPLAY=/tmp/WorthMarkingReplay.lean \
  cargo nextest run -j 4 --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-execution -E 'test(marking_allocations_stay_local)' --no-capture
(cd specs/lean/output_invalidation && lake env lean /tmp/WorthMarkingReplay.lean)
```

The Lean project and its tooling run separately from Cargo and `./loop edit`.

The same-head selection court checks both the posted marks and full verification
before and after mark installation. The executable mirror uses retained Rust
witness identities, settlement slots, selected and retired entities, posting
ordinals, and verification verdicts. The court checks that the first settlement
gets a fresh witness after a different settlement publishes, and that retiring
one member of an ambiguous selection leaves the expected surviving entity.

The Native journey courts also exercise commit rebase, non-root readmission,
the return of a stale candidate, and later Product generations whose settlement
registration did not install a publication witness. A selection with excluded
candidates needs full verification, where only the selected family frontier and
excluded evidence are inspected. Historical Native snapshots bound the
Product generations considered by verification. A positive selection can
reuse a certified equal successor or compare a replacement settlement at the
same role and entity. The stable cutoff carries the publication witnesses it
verified, so late registration can distinguish those witnesses from a
publication that won after verification.

```sh
WORTH_SELECTION_LEAN_REPLAY=1 \
  cargo nextest run -j 4 --manifest-path workspaces/worth-query/Cargo.toml \
  -p worth-query-court-execution -E 'test(native_journey_tests::current_selection)' --no-capture
```

The registration-lateness court replays its publication sequences through
the real `record()` path and prints each observed verdict as a `lateAtBirth`
example over `replayFamily`:

```sh
WORTH_SELECTION_LEAN_REPLAY=1   cargo nextest run -j 4 --manifest-path workspaces/worth-query/Cargo.toml   -p worth-query-court-execution -E 'test(registration_lateness)' --no-capture
```

Prefix the emitted Lean examples with `import OutputInvalidation` and
`open OutputInvalidation` and check the file with `lake env lean` in this
directory.
