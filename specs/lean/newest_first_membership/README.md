# Newest-first membership search for incremental region publication

`NewestFirstMembership.lean` models how an incremental region publication
decides which of a commit's new allocations the predecessor region already
held (`RecordArena::resolve_extra_allocations` in
`crates/worth-relational-storage/src/storage/substrate/record_arena/arena/extra_allocations.rs`).

An allocation that is unique, or born after the predecessor was sealed, is
proven new without a search. Every other allocation is unresolved, and the
predecessor's records are searched until none remains. A created record's
struct field keys are shared with the installed layout, so they are never
unique and are older than the seal. After the first create, their only prior
holders are the most recently created records. The search used to visit
records in index order, so every create walked the whole partition before it
reached them: an ordinary registration into a 10,000-row partition took about
32 ms and 18,000 allocations, against about 6 ms and 5,000 at 1,000 rows.

The search now visits records newest first
(`SharedColumn::search_allocations_newest_first`, in
`crates/worth-relational-storage/src/storage/substrate/shared_column/allocation.rs`)
and stops at the first record after which nothing is unresolved.

## Run

```
python tools/lean/run_lean.py check specs/lean/newest_first_membership/NewestFirstMembership.lean
python specs/proof_mirror_check.py
```

Expected: `Lean kernel audit PASSED` with no `sorry` and no axiom outside
`propext`, `Classical.choice` and `Quot.sound`, and no changed range among this
model's three pins.

## Theorems

| Theorem | Property |
|---|---|
| `mem_remaining` | an id stays unresolved exactly when no searched record holds it |
| `remaining_perm`, `remaining_reverse` | every visiting order resolves the same ids, so newest-first classifies exactly as index order did |
| `steps_le_covering_prefix` | the search opens no more records than any prefix of its order that holds every unresolved id |
| `newest_holder_one_step` | when the newest record holds every unresolved id, newest-first opens only that record |
| `oldest_first_walks_every_older_record` | in that state index order opens every record: the defect |
| `vector_newest_first`, `vector_oldest_first`, `vector_same_classification` | the Rust court's shape, at every population, and the mutant's cost at 64 records |

The Rust court checks the same shape on the real owner:
`worth-relational-storage` unit test
`region_publication::full_tests::created_slot_locality::created_slot_sharing_a_retained_key_resolves_at_the_newest_prior_holder`
seals a predecessor of 64 and of 1,024 records whose newest record shares the
retained layout key, creates one slot with that key, and updates the
inventory through `PartitionState::allocation_inventory_and_introduced_since`.
It asserts that the search opens exactly one prior carrier both times, and
checks the updated inventory and introduced bytes against an independent full
set difference. It fails with index-order search (64 and then 1,024 carriers)
and with a newest-first search that does not stop once nothing is unresolved
(128 and then 2,048 carriers, the whole extra column and metadata history).

The Query court
`worth-query-court-decl-host-integration`
`host::application_home::partition_registration_scaling::registration_allocations_do_not_grow_with_partition_rows`
runs ordinary registrations into the seeded partition of a real Directory Home
and checks that allocations at 10,000 rows stay within 1.15x of 1,000 rows.
