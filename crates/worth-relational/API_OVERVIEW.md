# API Overview

This is the public shape of `worth-relational` as a standalone library.

## Public center of gravity

Import through:

```rust
use worth_relational::facade::*;
```

The product center is:

- `runtime`
- `transactions`
- `query`
- `schema`
- `snapshots`
- `history`
- `inspection`
- `publication`

The implementation spans ten Cargo packages. Applications and SDK consumers
enter through this facade. See the
[Relational package graph](../../docs/relational-maintenance.md#relational-package-graph)
for the ownership and dependency rules.

## Persistent aggregate identity

`schema::AggregateIdentitySource::Orbit(kind)` binds the existing homogeneous
permutation. `Components { relations }` binds one or more homogeneous relations
as undirected coupling over live members of the declared entity kind, including
singletons. Installation normalizes the source roster and refuses empty,
missing, heterogeneous or private source kinds. Each installed definition owns
its own membership relation; several sets can share coupling kinds.

The existing Native identity owner prepares only affected prior cohorts, stages
actual physical edge and vertex changes through Execution's checked
`ComponentPartitioner`, then publishes ordinary private membership, aggregate
and lineage records atomically with the business commit. Inverse/parallel edges
are distinct physical couplings; removing one preserves connectivity while
another remains. Self links add no connectivity. Routing keys never supply
persistent identity. Request controls and accounted retention remain with the
original request; unaccounted native serial requests keep their actual posture.

A retained Native pin selects `PinnedAggregateReadScope::for_definition(id,
member)` through `read_aggregate`. A Native custom rule uses
`StructuralRelationView::aggregates().of_definition(id, member)` when its structural
read contract admits every source relation. Both expose complete canonical
membership. Component topology rules register in `InvariantGroup::RelationIntegrity`
so coupling deletion selects them as well as creation and endpoint changes.
`PinnedAggregateLineageScope::for_definition(id, identity)` selects
real stored lineage and merge-only resolution at that same exact root. Existing
relation-based selection remains orbit-only. These lower-owner reads grant no
application disclosure or write authority.

Use `PinnedAggregateReadScope::with_options` on `read_aggregate` or
`read_projected_aggregate` to retain structural witnesses under the same request.
Orbit edges start at the least member key, follow actual successors, and include
the closing edge. Derived orbit edges carry logical member keys. Touched revisions
describe the selected image, including kind-specific empty adjacency and any
retracted chain image. Open links on a retracted pin still yield
`MemberUnavailable` and identify the unavailable endpoint on its chain overlay.

The accepted scalar orbit JSON/MessagePack and canonical identity bytes are
unchanged. Component source declarations have a distinct object grammar and
canonical domain. See the
[Native component courts](src/tests/transactions/core/aggregate_identity/components.rs)
and [source/encoding controls](src/tests/transactions/core/aggregate_identity/components/registration.rs).

## Main doors

Prepared runtime integrations can inspect an unconsumed candidate with
`with_prepared_descriptive_touches(|graph| ...)`. It borrows the exact graph
already prepared for that candidate. `None` means its payload was consumed or
revoked; `Some` can contain an exact-empty or unavailable graph. The callback
must not reenter the candidate. Touches describe the candidate and confer no
source currentness or publication authority.

### Setup

- `RelationalRuntimeApi::builder()`
- grouped setup sections on the builder:
  - `runtime_setup(...)`
  - `schema_setup(...)`
  - `storage_setup(...)`
  - `durability_setup(...)`
- `build_durable(medium)` to make every commit durable in a
  `RelationalDurableMedium` before it is live; the medium moves into that one
  runtime. `build()` builds a memory-only runtime

### Write truth

- choose an explicit `RelationalBranchIdentity`
- `runtime.observe_branch(...)`
- `runtime.begin_branch_transaction(...)`
- `tx.push_batch(...)`
- `tx.commit(&runtime)` for the ordinary convenience path
- or `runtime.prepare_branch_transaction(...)` followed by
  `runtime.publication_port().compare_and_publish(...)` and owner settlement

The admitted basis, not a branch name or optional selector, opens the governed
write path. See [`BRANCH_LOCAL_MVCC.md`](./BRANCH_LOCAL_MVCC.md).

### Read truth

- `runtime.read_truth()`
- `runtime.snapshots()`
- `runtime.snapshots().snapshot_for_observation(...)` for an exact pinned basis

`read_truth()` is an explicitly current standalone-runtime view. Work that must
remain attached to a selected branch version uses the observation carried by
an owner-admitted basis.

### Branches and component retention

- `runtime.main_branch_identity()` or `runtime.branch_identity(...)`
- `runtime.observe_branch(...)` and `runtime.readmit_branch_basis(...)`
- `runtime.observe_fork_source(...)` then `runtime.fork_branch(...)`
- `runtime.retain_component_basis(...)` and
  `runtime.release_component_basis(...)`
- `runtime.archive_branch(...)` and `runtime.delete_branch(...)`

Choosing the configured main branch is explicit. No governed entry point treats
an absent branch, `None`, or the string `"main"` as authority.

### Inspect what happened

- `runtime.inspect_what_happened()`
- `runtime.publication()`

For cost diagnosis, capture `RelationalMvccCostScope` from `facade::inspection`
before the operation and call `runtime.observe_mvcc_counters(&scope)` afterwards.
`canonical_settlement_route_visits()` reports actual runtime-wide candidates
examined for unsettled-publication admission, including other branches. It is
separate from retained-root maintenance work and grants no publication authority.

### Retained owner footprints

Call `runtime.observe_retained_storage()` outside ordinary operation timing to
inspect live branch roots, actual retired-owner rows and the resident canonical
catalog. `PublicationBusy` defers an in-flight or unsettled publication;
`OwnerInventory` preserves cold-payload or physical root/catalog linkage refusal.
An error returns no partial census and never loads cold storage.

`current_root_authoritative_bytes`, `held_history_only_authoritative_bytes` and
`reclaimable_only_authoritative_bytes` are disjoint allocation unions in that
order. Shared persistent backing counts once. Held rows include reservations and
other actual custody. Queued eligibility uses the reclaimer's retired,
no-reservations, sole-Arc predicate before diagnostic clones; it promises no
specific reclamation effect. `catalog_owner_footprint_bytes` remains separate and
append-only after reader release. Its nested optional authority records use
their existing canonical encoded footprint convention.

`authoritative_owner_footprint_bytes` combines those owner categories; it is not
physical heap or peak allocation. Optional-index estimates, allocator-private
headers, diagnostics, inspector backing, unpublished candidate roots and
transaction working sets are excluded. Concurrent reader release and lazy
residency remain observations made during the owner walk, not an atomic heap
snapshot. For application certification, import
`WorthQueryCertificationCostRuntimeExt` from `worth-query-cert-replay::facade` and call
`runtime.observe_certification_retained_storage(&phase)` in a fresh advancement.

### Publish semantic aspect changes

Use `facade::publication` when another runtime needs the authoritative meaning
of a committed change. `PublishedAuthoritativeAspectChange` retains aspect
identity and revision, Relational binding, change kind, optional field path,
and exact or declared-widening precision.

Downstream callers should not derive their own aspect-change taxonomy from raw
patch fields.

#### Who consumes this

The Bridge carries Query-installed semantic correspondence. It reads this
publication through `facade::change_source`, which checks the publication
before minting a change receipt.

#### Exact source identity and receipt authority

Use `facade::change_source` to retain the actual admitted observation, select
an exact or reachable native commit, and consume that `RelationalSelectedCommit`
with `mint_change_receipt`. The runtime that selected the commit must mint the
receipt; descriptive identifiers cannot recreate that authority. Read the
[source contract](src/facade/change_source.rs) for the executable entry sequence.

`facade::identity_authority` retains the concrete authority-category and family
kind types. The former Phase 1 family, root-break and future-test catalogs have
been removed: they were planning inventories, not issuance or executed compiler
proofs. Actual selection, receipt issuance and existing compile-boundary tests
remain their authorities.

### Past truth

- `runtime.history()`
- `runtime.history_authority()`
- `runtime.replay()`

These are canonical history, maintenance, and reconstruction lanes. They are
not alternate branch-head selection or publication doors.

### Bounded record and aspect history

Native consumers import the page types from `facade::history` and use the
runtime's `retain_record_history_subject(execution, &basis, record)` to resolve
an exact entity or relation generation in a genuinely admitted root. Retained
tombstones are valid subjects; zero-generation wildcards, unavailable subjects
and foreign owners are refused. The subject retains that original observation.

Select a commit with `select_exact_commit`, then pass the sealed selection,
retained subjects and selected aspect keys to
`record_aspect_history_cursor(execution, selected, &subjects, &aspects)`.
The selected commit is independent of each subject's original observation, so a
composition owner can inspect older component commits without substituting the
subject's provenance. The native cursor establishes no World product ancestry
or application disclosure permission.

For several selected commits, call `retain_record_history_selection` once with
finite subject, aspect and owned-byte limits, then reuse its sealed selection
through `record_aspect_history_cursor_from_selection`. Validation and
canonicalization use the original request before retaining the selection; each
commit cursor still has its own source identity. Selection, subject and cursor
owners retain their serial or inherited memory charges until their last drop.

`next_page(&runtime, execution, limits)` bounds entries, canonical record-patch
visits and newly owned page backing. It can stop inside a large commit or return
an empty incomplete page. Only selected keys are exposed; structural occurrences
remain observable even when no selected aspect changed. A retained native
`Updated` record with no canonical aspect operations also remains an occurrence,
including retained equal-value writes. Its changed-aspect list is empty: the
canonical source no longer attributes it to any authored aspect, so no selected
aspect is claimed to have changed. Nonempty unrelated-aspect patches stay
filtered. The immutable canonical envelope stays shared and
retained; its existing storage is not covered by the new-page byte limit.
Cancellation, deadline, allocation and owner refusals leave the accepted position
unchanged. A composition owner can use `prepare_next_page` to stage native work,
then `accept_page` after fresh authorization/disclosure. It returns the page and
a sealed successor cursor while leaving the original unchanged. Install the
aggregate continuation only after the composition's final original-request
handoff; dropping a prepared page or uninstalled successor declines advancement.
Acceptance rejects another cursor's proof or a stale position and uses its stored
originating request at handoff. Drop the
cursor, subjects and returned entries/pages to release their
native retention leases and charged backing. The older eager branch-wide history
selectors retain their existing contract.

## Conservative managed index caches

Platform integrations can retain pure opaque index material with
`read_truth().retain_public_managed_index_cache(execution, snapshot, &payload)`.
The returned `ManagedIndexPublicCache` is issued from the actual selected Native
image and current companion registration. It grants neither principal READ nor
invariant Source membership. The installed companion must already publish that
managed image; an arbitrary root identifier cannot substitute for its custody.

Use `public_managed_index_cache_payload(execution, snapshot, &cache)` to reborrow
at that exact selected image, including a retained predecessor. A Native successor
and fork start with a cold public directory. Keep completed read terminals and
World observations outside the stored payload: retaining the owning root through
its own cache would create a cycle. Query stores only disclosed row material and
provider nodes there, with completed READ custody in its external attachment.

`cache.retire()` removes the exact disposable slot without allocation. Keep its
`ManagedIndexPublicCacheRetirement` until after leaving runtime, registry and cache
state guards, then drop it. Original entry and token reservations follow their
last retained owners. `is_at_head()` reports cache metadata only; selected reads
must still use the snapshot-bearing receiver and their own READ admission.

## Contained real lanes

These are real public capabilities, but not the default first-contact story:

- `runtime.validation()`
- `runtime.retention()`
- `runtime.index_access()`
- `runtime.index_authority()`

- `runtime.durability()` (including `recovery_plan_from_source(...)` for
  reopening from a durable medium)
- `runtime.durability_authority()`
- `runtime.merge()`
- `runtime.replay_authority()`

After settling an ordinary publication and releasing its temporary before-basis
snapshots, call
`runtime.run_index_generation_reclamation_after_publication(&committed)` with
that runtime's original `CommitResult`. It examines the publication's actual
previous bases and affected index generations, plus a bounded pass over older
generations. `Ok(None)` leaves cleanup for a later quiescent opportunity; a
foreign runtime's result is refused. Intentional readers and retained receipts
keep their exact generations, including global generations selected by another
branch. `run_index_generation_reclamation_pass()` performs an explicit cold
inventory pass when that broader maintenance work is appropriate.

## Published runtime lanes

The standalone library surface now uses the job-shaped runtime names directly:

- `read_truth()`
- `snapshots()`
- `inspect_what_happened()`
- `publication()`
- `history()`
- `history_authority()`
- `replay()`
- `validation()`
- `retention()`
- `durability()`
- `merge()`

The exact component artifacts and outcomes available to a later composite
owner are frozen in [`OWNER_COMPONENT_PORT.md`](./OWNER_COMPONENT_PORT.md).


## Complete Custom-Invariant Aggregate Census

`StructuralRelationView::aggregates().of_definition(definition, member)` retains
one actual proposed/committed cohort. `all_of_definition(definition)` validates
member/source declared access even when empty, enumerates the exact view's visible
member kind, then selects each genuine Native cohort once. It returns an
`AggregateReadCollection` in Native aggregate identity order, with original body
and collection payer custody. No routing key becomes identity and no second
partitioner or membership cache is introduced. Individual Of reads never invoke
this census. A deliberate census can grow with the complete partition/slot
inventory; original request stops refuse without a partial successful result.
Application invariants must declare member/source applicability through Query's
[typed factory binding](../../workspaces/worth-query/docs/modeling/relation-laws.md#ordinary-invariant-component-reads)
so genuine create/delete/coupling changes schedule fresh preparation.


## Managed Source authored impact candidates

`authored_managed_source_selector(execution, &program, scope)` accepts an actual
installed Source program and a full-generation scope. Supported projections use
its existing scalar-valued Struct fields and direct/Reverse endpoint routes;
this does not add scalar-aspect or deeper Source reads. The opaque selector is live roster metadata. It admits no
Source READ, principal, Query dependency proof or mutation eligibility.

`authored_managed_source_history_cursor(execution, &original_basis,
selected_target, &[selector])` uses the existing authored-history page lifecycle.
It emits complete conservative canonical impact candidates in the open interval
of a single-parent selected prefix. Actual authored lifecycle, field commands and relation incidence include no-op
fields, whole-aspect operations and transient membership. Actual canonical
publication changes and adjacency also cover owner-induced physical changes.
Field commands are limited to kinds with actual declared row/endpoint fields;
disjoint fields/aspects on those kinds can remain conservative candidates.
Membership-only programs omit entity scalar-only commands. A shared-row scope
can be included when only its neighbor's edge was authored; these candidates do
not establish exact Query relevance or performed cancellation.

Live metadata is bound to the actual frozen canonical envelope. Deep cloning,
serialization and decoded recovery cannot recreate it. Memory history retains
the envelope; journal settlement can release it while postings remain. Missing
live metadata returns `IncompleteManagedSourceHistory`, including during page
preparation, without advancing the cursor. Explicit generation rebuild may
succeed with marked gaps; managed admission still refuses those intervals.
Merge, schema and materialization transitions have no supported coverage in
this profile. Ordinary authored record/index/adjacency history keeps its own
contract. Query owns relevance, performed cancellation and paired-support comparison;
the conservative Query integration below does not establish exact relevance.

A genuine `ManagedIndexSourceObservation` can call
`authored_history_selector(runtime, execution)` to issue that same opaque selector
using its private observed Source program and scope. Issuance checks the actual
observation/runtime correspondence and original controls. This is metadata only;
Query must still admit its retained influence, require canonical performed
cancellation and compare support before correction.

## Historical Source material metadata

A genuine `ManagedIndexSourceObservation::authored_history_impact(runtime,
execution, &occurrence)` binds an actual authored canonical occurrence to its
actual runtime, frozen Source catalog, branch and cell affinity. It returns
`Unaffected`, `Conservative`, or `Retained(metadata)`. The owned metadata carries
actual program/full-generation scope and affected rows plus funded weak payload
receipts. It grants no historical READ or Query correction permission.

The canonical sidecar keeps no opaque payload alive. Both prepared sides must be
present/available; birth, retirement, cold/unsupported or missing material stays
conservative. A completed preparation roster may carry unchanged selected
material for authored no-ops. Exact dynamic outer Arc allocations remain funded
through weak expiration, including over-aligned values; recursively freed heaps
remain with strong owners. Context and history share internal custody mechanics,
with distinct public contracts.

Leave all Native/runtime/attempt gates before calling
`metadata.acquire_payloads(execution)`. Keep and release its returned strong
carrier at that outside boundary, including failure/cancellation. `None` means
expired data and requires conservative selection; it never proves empty Source.
Native acquisition itself performs no opaque upgrade. Metadata's program/rows
are immutable owner-carried cells, and callers admit the roster count before
traversal. No serialization/deep clone can recreate live issuance. Query's
historical relevance consumer remains unfinished; existing recorded managed
correction still requires every conservative candidate to cancel.


## Borrow a prepared managed Source row

`ManagedIndexSourceRows::prepare_row_from_read(&forward, &occurrence)` validates
the actual current `acquire_all()` ticket, Source program/scope, view and complete
full-generation row membership. Its opaque `PreparedManagedIndexSourceRowRead`
borrows both that loan and ticket. Call `with_field(column, callback)` for each
declared field; the actual audience, row kind and original request are still
checked and values remain callback confined. A ticket from a foreign scope or a
different committed/proposed view refuses as `ForeignObservation`.

A retained occurrence has no current membership ticket. Use
`prepare_row(&occurrence)` to acquire its actual current inverse membership once;
a removed row refuses as `RecordUnavailable`. Existing `with_field` and
`admit_occurrence` use this same inverse issuer. Neither preparation nor the
borrowed token grants principal READ or Query authorization. Query's cold Source
projection carries its actual forward ticket; warm retained coordinates acquire
current inverse membership, with no coordinate-only fallback.
